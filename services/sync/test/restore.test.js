import { test } from 'node:test'
import assert from 'node:assert/strict'
import { createHash } from 'node:crypto'
import { DatabaseSync } from 'node:sqlite'
import { mkdtempDisposable, readFile, stat } from 'node:fs/promises'
import { join } from 'node:path'
import { tmpdir } from 'node:os'
import { stageBackup } from '../tools/restore.mjs'

const settings = { B2_RESTORE_KEY_ID:'fixture', B2_RESTORE_KEY:'fixture', B2_BUCKET:'private-test', B2_BUCKET_ID:'restricted' }

test('read-only staging rejects incomplete pairs, validates hashes, restores newest versions with access disabled', async t => {
  const tmp = await mkdtempDisposable(join(tmpdir(), 'sanukite-restore-'))
  t.after(() => tmp.remove())
  const account = crypto.randomUUID()
  const objects = new Map()
  const add = (seq, vault) => {
    const blob = account + '/' + crypto.randomUUID()
    const data = Buffer.alloc(80, seq)
    const sha256 = createHash('sha256').update(data).digest('hex')
    const row = { blob, seq, vault, file: 'd'.repeat(64), change: crypto.randomUUID(), base: seq - 1,
      size: data.length, keyid: 'a'.repeat(64), created: Date.now(), newest: 1, sha256 }
    objects.set(blob, data)
    objects.set(blob + '.json', Buffer.from(JSON.stringify(row)))
    return blob
  }
  const newest = add(2, 1)
  const old = add(1, 1)
  const mock = async (address, init) => {
    const url = new URL(address)
    if (url.pathname === '/b2api/v4/b2_authorize_account') {
      return Response.json({ authorizationToken: 'fixture', apiInfo: { storageApi: {
        apiUrl: 'https://api001.backblazeb2.com', downloadUrl: 'https://f001.backblazeb2.com',
        allowed: { capabilities: ['listFiles','readFiles'], buckets: [{ id:'restricted', name:'private-test' }] }
      } } })
    }
    assert.equal(init.headers.Authorization, 'fixture')
    if (url.pathname === '/b2api/v4/b2_list_file_names') {
      assert.equal(init.method, 'POST')
      const body = JSON.parse(init.body)
      assert.equal(body.prefix, account + '/')
      const keys = [...objects.keys()].sort()
      const start = body.startFileName ? keys.indexOf(body.startFileName) : 0
      const files = keys.slice(start, start + 2).map(fileName => ({ action:'upload', fileName, fileId:'v1-' + fileName }))
      return Response.json({ files, nextFileName: keys[start + 2] ?? null })
    }
    assert.equal(init.method, 'GET')
    const key = url.pathname.slice('/file/private-test/'.length)
    const data = objects.get(key)
    return new Response(data, { headers: { 'Content-Length': data.length.toString(), 'X-Bz-File-Id': 'v1-' + key } })
  }
  const target = join(tmp.path, 'staging')
  assert.deepEqual(await stageBackup(settings, account, target, mock), { versions: 2, bytes: 160, active: false })
  assert.deepEqual(await readFile(join(target,newest)), objects.get(newest))
  const db = new DatabaseSync(join(target,'ledger.sqlite3'), { readOnly: true })
  try {
    assert.equal(db.prepare('SELECT seq FROM versions WHERE newest=1').get().seq, 2)
    const profile = db.prepare('SELECT * FROM profile').get()
    assert.equal(profile.account, account)
    assert.equal(profile.reference, null)
    assert.equal(profile.active, 0)
  } finally { db.close() }
  await assert.rejects(stageBackup(settings, account, target, mock), { code: 'EEXIST' })
  const broken = join(tmp.path, 'broken')
  objects.get(old)[0] ^= 1
  await assert.rejects(stageBackup(settings, account, broken, mock), /digest/)
  await assert.rejects(stat(join(broken,'STAGED.json')), { code:'ENOENT' })
  objects.delete(newest)
  await assert.rejects(stageBackup(settings, account, join(tmp.path,'partial'), mock), /Incomplete/)
})
