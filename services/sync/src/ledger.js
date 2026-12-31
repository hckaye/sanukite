// Each instance is owned by one authenticated account. No filenames or unencrypted notes.
export const DAY = 86400000
export const CAPACITY = 5_000_000_000
export const FILE_LIMIT = 50_000_000
export const utcMonth = (now=Date.now()) => new Date(now).toISOString().slice(0,7)
export const requireThat = (condition, status = 400) => {
  if (!condition) throw new HttpError(status)
}
export class HttpError extends Error {
  constructor(status) { super(String(status)); this.status = status }
}
const hash = /^[a-f0-9]{64}$/
const changeId = /^[a-f0-9-]{36}$/
const readUntil=({ended,expires})=>ended || expires ? (ended || expires)+30*DAY : 0

export class Ledger {
  constructor(storage) {
    this.storage = storage
    this.exec = (sql,...args) => storage.sql.exec(sql,...args)
    this.one = (sql,...args) => this.exec(sql,...args).toArray()[0]
    this.exec("CREATE TABLE IF NOT EXISTS profile (id INTEGER PRIMARY KEY, account TEXT NOT NULL, source TEXT, reference TEXT, expires INTEGER DEFAULT 0, active INTEGER DEFAULT 0, ended INTEGER DEFAULT 0, checked INTEGER DEFAULT 0)")
    this.exec("CREATE TABLE IF NOT EXISTS versions (seq INTEGER PRIMARY KEY AUTOINCREMENT, vault INTEGER, file TEXT, change TEXT UNIQUE, base INTEGER, size INTEGER, blob TEXT UNIQUE, created INTEGER, newest INTEGER DEFAULT 1, backed INTEGER DEFAULT 0)")
    this.exec("CREATE INDEX IF NOT EXISTS changes ON versions(vault,newest,seq)")
    this.exec("CREATE INDEX IF NOT EXISTS unbacked ON versions(seq) WHERE backed<>1")
    this.exec("CREATE INDEX IF NOT EXISTS history ON versions(created) WHERE newest=0")
    this.exec("CREATE INDEX IF NOT EXISTS fileHistory ON versions(vault,file,seq)")
    this.exec("CREATE UNIQUE INDEX IF NOT EXISTS current ON versions(vault,file) WHERE newest=1")
    this.exec("CREATE TABLE IF NOT EXISTS vaults (slot INTEGER PRIMARY KEY, keyid TEXT)")
    this.exec("CREATE TABLE IF NOT EXISTS budget (month TEXT PRIMARY KEY, reads INTEGER, writes INTEGER)")
    this.exec("CREATE TABLE IF NOT EXISTS checkout (id INTEGER PRIMARY KEY CHECK(id=1), ticket TEXT NOT NULL, period TEXT NOT NULL, reference TEXT, url TEXT)")
    this.exec("CREATE TABLE IF NOT EXISTS pending (blob TEXT PRIMARY KEY, created INTEGER, size INTEGER)")
    this.exec("CREATE TABLE IF NOT EXISTS purge (blob TEXT PRIMARY KEY, backed INTEGER, primaryGone INTEGER DEFAULT 0)")
    this.exec("CREATE INDEX IF NOT EXISTS purgeStage ON purge(primaryGone)")
    this.exec("CREATE TABLE IF NOT EXISTS totals (id INTEGER PRIMARY KEY, used INTEGER NOT NULL, reserved INTEGER NOT NULL)")
    this.exec(`INSERT INTO totals SELECT 1,
      (SELECT COALESCE(SUM(size),0) FROM versions), (SELECT COALESCE(SUM(size),0) FROM pending)
      WHERE NOT EXISTS (SELECT 1 FROM totals WHERE id=1)`)
    for(const [table,field] of [["versions","used"],["pending","reserved"]]){
      for(const [event,delta] of [["INSERT","+NEW.size"],["UPDATE OF size","+NEW.size-OLD.size"],["DELETE","-OLD.size"]]){
        this.exec(`CREATE TRIGGER IF NOT EXISTS ${table}_${event.split(" ")[0]} AFTER ${event} ON ${table}
          BEGIN UPDATE totals SET ${field}=${field}${delta} WHERE id=1; END`)
      }
    }
    this.exec("INSERT OR IGNORE INTO profile(id,account) VALUES (1,?)",crypto.randomUUID())
  }
  profile() { return this.one("SELECT * FROM profile WHERE id=1") }
  publicProfile(now=Date.now()) {
    const profile=this.profile()
    const {account,source,expires,active}=profile
    const {used}=this.one("SELECT used FROM totals WHERE id=1")
    return {account,source,expires,active:Boolean(active && expires>now),used,
      capacity:CAPACITY,readUntil:readUntil(profile)}
  }
  pastGrace(now=Date.now()) {
    // A stale receipt blocks writes, but a provider outage cannot establish cancellation.
    const profile=this.profile()
    return Boolean(profile.ended) && readUntil(profile)<=now
  }
  record(receipt,now=Date.now()) {
    const prior=this.profile()
    requireThat(prior.reference || !prior.ended,410)
    requireThat(receipt && Number.isSafeInteger(receipt.expires) && receipt.reference && receipt.source)
    if (prior.active && prior.expires>now) requireThat(prior.source===receipt.source && prior.reference===receipt.reference,409)
    const active=Boolean(receipt.active && receipt.expires>now)
    if (!active && !prior.reference) throw new HttpError(402)
    if (!active) requireThat(prior.source===receipt.source && prior.reference===receipt.reference,409)
    const ended=active ? 0 : prior.ended || Math.min(now,prior.expires || now,receipt.expires)
    // A late renewal must not expose files whose retention window already closed.
    if(active && this.pastGrace(now))this.queueExpired(now)
    this.exec("UPDATE profile SET source=?,reference=?,expires=?,active=?,ended=?,checked=? WHERE id=1",receipt.source,receipt.reference,receipt.expires,+active,ended,now)
    return this.publicProfile(now)
  }
  access(write,now=Date.now()) {
    const p=this.publicProfile(now)
    requireThat(p.active || !write && now<p.readUntil,402)
    return p
  }
  key(vault,fingerprint) {
    requireThat(Number.isInteger(vault) && vault>=1 && vault<=3 && hash.test(fingerprint))
    const current=this.one("SELECT keyid FROM vaults WHERE slot=?",vault)
    requireThat(!current || current.keyid===fingerprint,409)
  }
  spend(write,limit,now=Date.now(),recovery=false) {
    // Keep recovery distinct without altering existing account counters.
    const month=utcMonth(now)+(recovery ? "/recovery" : "")
    const field=write ? "writes" : "reads"
    const row=this.one("SELECT * FROM budget WHERE month=?",month)
    requireThat(Number.isSafeInteger(limit) && (row?.[field] || 0)<limit,429)
    this.exec("INSERT INTO budget VALUES(?,?,?) ON CONFLICT(month) DO UPDATE SET "+field+"="+field+"+1", month,+!write,+write)
    return {month,write}
  }
  releaseUnsent({month,write},blob) {
    // Local reservations only. Never refund a global grant or a started R2 call.
    this.storage.transactionSync(()=>{
      if(write)this.exec("DELETE FROM pending WHERE blob=?",blob)
      this.exec("UPDATE budget SET reads=reads-?,writes=writes-? WHERE month=?",+!write,+write,month)
    })
  }
  check(change) {
    const {vault,keyid,file,id,base,size}=change
    this.key(vault,keyid)
    requireThat(hash.test(file) && changeId.test(id) && Number.isSafeInteger(base) && base>=0)
    requireThat(Number.isSafeInteger(size) && size>=40 && size<=FILE_LIMIT+8192,413)
    const old=this.one("SELECT * FROM versions WHERE change=?",id)
    if (old) {
      requireThat(old.file===file && old.vault===vault && old.base===base,409)
      return old.seq
    }
    const current=this.one("SELECT seq FROM versions WHERE vault=? AND file=? AND newest=1",vault,file)
    requireThat((current?.seq || 0)===base,409)
    return 0
  }
  reserve(change,limit,now=Date.now()) {
    return this.storage.transactionSync(()=>{
      this.access(true,now)
      const seq=this.check(change)
      if (seq) return {seq}
      const {used,reserved}=this.one("SELECT used,reserved FROM totals WHERE id=1")
      requireThat(used+reserved+change.size<=CAPACITY,413)
      const ticket=this.spend(true,limit,now)
      const blob=this.profile().account+"/"+crypto.randomUUID()
      this.exec("INSERT INTO pending VALUES(?,?,?)",blob,now,change.size)
      return {blob,ticket}
    })
  }
  commit(change,blob,now=Date.now()) {
    return this.storage.transactionSync(()=>{
      this.access(true,now)
      const {vault,file,id,base,size,keyid}=change
      const pending=this.one("SELECT size FROM pending WHERE blob=?",blob)
      requireThat(pending && pending.size===size,409)
      // A concurrent put may have completed while R2 received the stream.
      requireThat(!this.check(change),409)
      this.exec("INSERT OR IGNORE INTO vaults VALUES(?,?)",vault,keyid)
      this.exec("UPDATE versions SET newest=0 WHERE vault=? AND file=? AND newest=1",vault,file)
      this.exec("INSERT INTO versions(vault,file,change,base,size,blob,created) VALUES(?,?,?,?,?,?,?)",vault,file,id,base,size,blob,now)
      this.exec("DELETE FROM pending WHERE blob=?",blob)
      return this.one("SELECT seq FROM versions WHERE change=?",id).seq
    })
  }
  changes(vault,keyid,after,now=Date.now()) {
    this.access(false,now)
    this.key(vault,keyid)
    requireThat(Number.isSafeInteger(after) && after>=0)
    return this.exec("SELECT seq,file,change AS id,base,size FROM versions WHERE newest=1 AND vault=? AND seq>? ORDER BY seq LIMIT 64",vault,after).toArray()
  }
  history(vault,keyid,file,before,now=Date.now()) {
    this.access(false,now)
    this.key(vault,keyid)
    requireThat(hash.test(file) && Number.isSafeInteger(before) && before>=0)
    return this.exec(`SELECT seq,file,change AS id,base,size,created FROM versions
      WHERE vault=? AND file=? AND seq<? AND (newest=1 OR created>?)
      ORDER BY seq DESC LIMIT 64`,vault,file,before || Number.MAX_SAFE_INTEGER,now-30*DAY).toArray()
  }
  historyPreview(vault,keyid,now=Date.now()) {
    this.access(true,now)
    this.key(vault,keyid)
    const {count,bytes}=this.one("SELECT count(*) AS count,coalesce(sum(size),0) AS bytes FROM versions WHERE vault=? AND newest=0",vault)
    const {through}=this.one("SELECT coalesce(max(seq),0) AS through FROM versions WHERE vault=?",vault)
    return {count,bytes,through}
  }
  clearHistory(vault,keyid,expected,now=Date.now()) {
    return this.storage.transactionSync(()=>{
      // Re-read the exact set before detaching any objects. Newly superseded
      // versions and an intervening expiry both invalidate the confirmation.
      const current=this.historyPreview(vault,keyid,now)
      requireThat(current.count>0 && current.count===expected?.count &&
        current.bytes===expected.bytes && current.through===expected.through,409)
      const where=" WHERE vault=? AND newest=0 AND seq<=?"
      this.exec("INSERT INTO purge(blob,backed) SELECT blob,backed FROM versions"+where,vault,current.through)
      this.exec("DELETE FROM versions"+where,vault,current.through)
      return current
    })
  }
  blob(vault,keyid,seq,limit,now=Date.now(),recoveryLimit=limit) {
    const profile=this.access(false,now)
    this.key(vault,keyid)
    const row=this.one("SELECT blob,newest FROM versions WHERE vault=? AND seq=? AND (newest=1 OR created>?)",vault,seq,now-30*DAY)
    requireThat(row,404)
    const recovery=!profile.active || !row.newest
    const ticket=this.spend(false,recovery ? recoveryLimit : limit,now,recovery)
    return {blob:row.blob,kind:recovery ? "recovery" : "reads",ticket}
  }
  queueExpired(now=Date.now()) {
    // Detach expired rows atomically before remote I/O. A later subscription can
    // start with a different key while old, immutable blob IDs are being erased.
    this.storage.transactionSync(()=>{
      const all=this.pastGrace(now)
      for(const [table,backed,expired,cutoff] of [
        ["versions","backed"," WHERE newest=0 AND created<=?",now-30*DAY],
        ["pending","0"," WHERE created<=?",now-DAY]
      ]){
        const where=all ? "" : expired
        const params=all ? [] : [cutoff]
        this.exec(`INSERT INTO purge(blob,backed) SELECT blob,${backed} FROM ${table}${where}`,...params)
        this.exec(`DELETE FROM ${table}${where}`,...params)
      }
      if(all)this.exec("DELETE FROM vaults")
    })
  }
}
