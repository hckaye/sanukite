// Read-only Backblaze B2 recovery. Never uploads data or opens a live Durable Object.
// Use only with a trusted account identifier and a separate, read-only application key.
import { createHash } from 'node:crypto'
import { DatabaseSync } from 'node:sqlite'
import { mkdir, writeFile } from 'node:fs/promises'
import { join, resolve } from 'node:path'
import { pathToFileURL } from 'node:url'
import { Ledger, FILE_LIMIT, CAPACITY } from '../src/ledger.js'

const uuid = /^[a-f0-9]{8}-[a-f0-9]{4}-[a-f0-9]{4}-[a-f0-9]{4}-[a-f0-9]{12}$/
const hash = /^[a-f0-9]{64}$/

function ensure(condition, message) {
  if (!condition) throw new Error(message)
}

async function source(env, account, send) {
  const bucket = env.B2_BUCKET
  const bucketId = env.B2_BUCKET_ID
  const prefix = account + '/'
  ensure(typeof bucket === 'string' && /^[a-zA-Z0-9-]{6,63}$/.test(bucket) &&
    bucketId && env.B2_RESTORE_KEY_ID && env.B2_RESTORE_KEY, 'Missing B2 restore settings')
  const key = Buffer.from(env.B2_RESTORE_KEY_ID + ':' + env.B2_RESTORE_KEY).toString('base64')
  async function request(url, auth, data) {
    const response = await send(url, {
      method: data ? 'POST' : 'GET',
      redirect: 'error',
      headers: { Authorization: auth, ...(data ? { 'Content-Type': 'application/json' } : {}) },
      body: data ? JSON.stringify(data) : undefined,
      signal: AbortSignal.timeout(120000)
    })
    ensure(response.status === 200, 'B2 request failed')
    return response
  }
  const result = await (await request('https://api.backblazeb2.com/b2api/v4/b2_authorize_account', 'Basic ' + key)).json()
  const { apiUrl, downloadUrl, allowed } = result.apiInfo.storageApi
  ensure([apiUrl, downloadUrl].every(origin => /^https:\/\/[a-z0-9-]+\.backblazeb2\.com$/.test(origin)), 'Unknown B2 origin')
  ensure(allowed.buckets?.length === 1 && allowed.buckets[0].id === bucketId &&
    (!allowed.buckets[0].name || allowed.buckets[0].name === bucket) &&
    prefix.startsWith(allowed.namePrefix ?? ''), 'Use a restore key restricted to this bucket')
  const capabilities = allowed.capabilities
  ensure(capabilities.includes('listFiles') && capabilities.includes('readFiles') &&
    capabilities.every(name => ['listFiles', 'readFiles', 'listBuckets'].includes(name)),
    'Restore requires a separate read-only key')
  const token = result.authorizationToken
  ensure(typeof token === 'string' && token, 'B2 authorization failed')
  return {
    async list() {
      const files = new Map()
      let startFileName
      do {
        const page = await (await request(apiUrl + '/b2api/v4/b2_list_file_names', token,
          { bucketId, startFileName, prefix, maxFileCount: 1000 })).json()
        for (const file of page.files) {
          ensure(file.action === 'upload' && file.fileName.startsWith(prefix) &&
            uuid.test(file.fileName.slice(prefix.length).replace(/\.json$/, '')) &&
            file.fileId && !files.has(file.fileName), 'Unexpected object in backup')
          files.set(file.fileName, file.fileId)
        }
        const next = page.nextFileName
        ensure(next === null || (next?.startsWith(prefix) && next > (startFileName ?? '')), 'Invalid B2 cursor')
        startFileName = next
      } while (startFileName)
      return files
    },
    async bytes(name, fileId, limit) {
      const response = await request(downloadUrl + '/file/' + bucket + '/' + name, token)
      const size = Number(response.headers.get('content-length'))
      ensure(response.headers.get('x-bz-file-id') === fileId && size > 0 && size <= limit, 'Object changed or exceeds limit')
      const bytes = Buffer.from(await response.arrayBuffer())
      ensure(bytes.length === size, 'Incomplete backup data')
      return bytes
    }
  }
}

function validate(row, key) {
  ensure(row.blob === key && uuid.test(row.change) && hash.test(row.keyid) && hash.test(row.file) &&
    hash.test(row.sha256) && [1,2,3].includes(row.vault) &&
    Number.isSafeInteger(row.created) && row.created > 0 &&
    Number.isSafeInteger(row.seq) && Number.isSafeInteger(row.base) && row.base >= 0 && row.seq > row.base &&
    Number.isSafeInteger(row.size) && row.size >= 40 && row.size <= FILE_LIMIT + 8192, 'Invalid version metadata')
}

export async function stageBackup(env, account, directory, send = fetch) {
  ensure(uuid.test(account) && typeof directory === 'string' && directory.length > 0,
    'Usage: node tools/restore.mjs ACCOUNT_UUID NEW_PRIVATE_DIRECTORY')
  const remote = await source(env, account, send)
  const files = await remote.list()
  ensure(files.size > 0, 'No current backup objects for this account')
  for (const key of files.keys()) {
    const pair = key.endsWith('.json') ? key.slice(0,-5) : key + '.json'
    ensure(files.has(pair), 'Incomplete backup pair')
  }
  const stage = resolve(directory)
  // mkdir without recursive:true fails on a pre-existing destination, including symlinks.
  await mkdir(stage, { mode: 0o700 })
  await mkdir(join(stage, account), { mode: 0o700 })
  const db = new DatabaseSync(join(stage, 'ledger.sqlite3'))
  let bytes = 0
  try {
    const ledger = new Ledger({ sql: { exec(sql, ...params) {
      const rows = db.prepare(sql).all(...params)
      return { toArray: () => rows }
    } } })
    db.exec('BEGIN')
    ledger.exec('UPDATE profile SET account=? WHERE id=1', account)
    for (const [key, fileId] of files) {
      if (key.endsWith('.json')) continue
      const metadata = key + '.json'
      const row = JSON.parse(await remote.bytes(metadata, files.get(metadata), 16384))
      validate(row, key)
      bytes += row.size
      ensure(bytes <= CAPACITY, 'Backup exceeds the account storage budget')
      ledger.key(row.vault, row.keyid)
      ledger.exec('INSERT OR IGNORE INTO vaults VALUES(?,?)', row.vault, row.keyid)
      const data = await remote.bytes(key, fileId, row.size)
      ensure(data.length === row.size && createHash('sha256').update(data).digest('hex') === row.sha256,
        'Ciphertext does not match the stored digest')
      await writeFile(join(stage, key), data, { flag: 'wx', mode: 0o600 })
      ledger.exec('INSERT INTO versions(seq,vault,file,change,base,size,blob,created,newest,backed) VALUES(?,?,?,?,?,?,?,?,0,1)',
        row.seq, row.vault, row.file, row.change, row.base, row.size, row.blob, row.created)
    }
    // Earlier sidecars were written before later changes. Never trust their "newest" flag.
    ledger.exec('UPDATE versions SET newest=1 WHERE seq IN (SELECT MAX(seq) FROM versions GROUP BY vault,file)')
    const again = await remote.list()
    ensure(again.size === files.size && [...again].every(([key,id]) => files.get(key) === id),
      'Backup changed during restore; retry in a new directory')
    db.exec('COMMIT')
    ensure(ledger.one('PRAGMA quick_check').quick_check === 'ok', 'SQLite validation failed')
  } finally {
    db.close()
  }
  const summary = { versions: files.size / 2, bytes, active: false }
  await writeFile(join(stage, 'STAGED.json'), JSON.stringify(summary), { flag: 'wx', mode: 0o600 })
  return summary
}

if (process.argv[1] && import.meta.url === pathToFileURL(resolve(process.argv[1])).href) {
  try {
    const summary = await stageBackup(process.env, process.argv[2], process.argv[3])
    console.log('Staged for offline review', summary)
  } catch (error) {
    console.error('Restore incomplete.', error.message)
    process.exitCode = 1
  }
}
