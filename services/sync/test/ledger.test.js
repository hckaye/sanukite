import { DatabaseSync } from 'node:sqlite'
import { test } from 'node:test'
import assert from 'node:assert/strict'
import { Ledger,DAY,CAPACITY } from '../src/ledger.js'
import { Account,default as worker } from '../src/worker.js'
import { Allowance, R2Budget } from '../src/operations.js'
import lowLoad from '../tools/cost.low-load.example.json' with {type:'json'}

function storage(){
  const db=new DatabaseSync(':memory:')
  return {sql:{exec(sql,...args){
    const rows=db.prepare(sql).all(...args)
    return {toArray:()=>rows}
  }},transactionSync(fn){
    db.exec("BEGIN")
    try{const result=fn();db.exec("COMMIT");return result}
    catch(e){db.exec("ROLLBACK");throw e}
  },async getAlarm(){return this.alarm},async setAlarm(at){this.alarm=at},
  async deleteAlarm(){this.alarm=null},async deleteAll(){this.erased=true}}
}
const expiry=Date.now()+DAY
const limits={R2_WRITE_BUDGET:'50',R2_READ_BUDGET:'30',R2_RESERVED_READS:'10'}
function namespace(config={},store=storage()){
  const budget=new R2Budget({storage:store},{...limits,...config})
  return {idFromName:name=>name,get(name){
    assert.equal(name,'service-r2-budget')
    return {fetch:(url,init)=>budget.fetch(new Request(url,init))}
  }}
}
test('unused mobile holds expire after a day and grace stays occupied until the last deletion',async()=>{
  const settings={...limits,SALES:'on',COST_PLAN:JSON.stringify({...lowLoad,seats:1}),
    WRITE_BUDGET:'2',READ_BUDGET:'2',RECOVERY_READ_BUDGET:'2'}
  const data=storage()
  const now=Date.now()
  const a={action:'reserve',account:crypto.randomUUID(),source:'apple'}
  const b={...a,account:crypto.randomUUID(),source:'play'}
  let global=new R2Budget({storage:data},settings)
  assert.equal(global.seat(a,now).reservedUntil,now+DAY)
  assert.throws(()=>global.seat({...a,source:'play'},now),{status:409})
  assert.throws(()=>global.seat(b,now+DAY-1),{status:429})
  global=new R2Budget({storage:data},settings)
  assert.equal(global.seat(b,now+DAY).account,b.account)
  global.seat({...b,action:'retain'},now+DAY+1)
  assert.throws(()=>global.seat(a,now+90*DAY),{status:429})
  global.seat({action:'release',account:b.account},now+90*DAY)
  assert.equal(global.seat(a,now+90*DAY).account,a.account)
})
const receipt={source:"play",reference:"verified",expires:expiry,active:true}
const newChange=()=>({vault:1,file:"b".repeat(64),id:crypto.randomUUID(),base:0,size:100,keyid:"a".repeat(64)})
test("an in-flight put reserves quota; a concurrent stale put cannot commit",()=>{
  const db=new Ledger(storage())
  const a=newChange(),b=newChange()
  assert.throws(()=>db.reserve(a,5),{status:402})
  db.record(receipt)
  const first=db.reserve(a,5)
  const later=db.reserve(b,5)
  const seq=db.commit(a,first.blob)
  assert.equal(db.reserve(a,5).seq,seq)
  assert.throws(()=>db.commit(b,later.blob),{status:409})
  assert.throws(()=>db.reserve({...b,vault:4},5),{status:400})
  assert.throws(()=>db.changes(1,b.file,0),{status:409})
  assert.equal(db.changes(1,a.keyid,0).length,1)
  assert.equal(db.publicProfile().used,100)
  db.exec("UPDATE pending SET size=?",CAPACITY-110)
  assert.throws(()=>db.reserve({...b,base:seq},5),{status:413})
})
test("history cleanup binds the preview to old versions and preserves live files in both vaults",()=>{
  const db=new Ledger(storage())
  db.record(receipt)
  const put=(vault,base=0)=>{
    const c={...newChange(),vault,base}
    const {blob}=db.reserve(c,20)
    return {seq:db.commit(c,blob),blob,key:c.keyid}
  }
  const a=put(1),b=put(2),c=put(1,a.seq),d=put(2,b.seq)
  const preview=db.historyPreview(1,a.key)
  assert.deepEqual(preview,{count:1,bytes:100,through:c.seq})
  assert.throws(()=>db.clearHistory(1,"f".repeat(64),preview),{status:409})
  assert.throws(()=>db.clearHistory(1,a.key,preview,expiry+1),{status:402})
  const current=put(1,c.seq)
  assert.throws(()=>db.clearHistory(1,a.key,preview),{status:409})
  db.exec("UPDATE versions SET backed=1 WHERE seq=?",c.seq)
  const updated=db.historyPreview(1,a.key)
  assert.deepEqual(db.clearHistory(1,a.key,updated),{count:2,bytes:200,through:current.seq})
  assert.equal(db.publicProfile().used,300)
  assert.equal(db.changes(1,a.key,0)[0].seq,current.seq)
  assert.equal(db.changes(2,b.key,0)[0].seq,d.seq)
  assert.equal(db.historyPreview(2,b.key).count,1)
  assert.equal(db.one("SELECT backed FROM purge WHERE blob=?",a.blob).backed,0)
  assert.equal(db.one("SELECT backed FROM purge WHERE blob=?",c.blob).backed,1)
  assert.throws(()=>db.clearHistory(1,a.key,updated),{status:409})
})
test("recoverable history, operation budgets and read-only grace",()=>{
  const db=new Ledger(storage())
  db.record(receipt)
  const c=newChange()
  const first=db.commit(c,db.reserve(c,2).blob)
  const change={...newChange(),base:first}
  db.commit(change,db.reserve(change,2).blob)
  assert.equal(db.changes(1,c.keyid,0).length,1)
  assert.equal(db.publicProfile().used,200)
  const rows=db.history(1,c.keyid,c.file,0)
  assert.equal(rows.length,2)
  assert.deepEqual(db.history(1,c.keyid,c.file,rows[0].seq),[rows[1]])
  assert.deepEqual(db.history(2,c.keyid,c.file,0),[])
  assert.throws(()=>db.history(1,"f".repeat(64),c.file,0),{status:409})
  assert.deepEqual(db.history(1,c.keyid,c.file,0,rows[1].created+30*DAY),[rows[0]])
  assert.throws(()=>db.reserve({...newChange(),vault:2},2),{status:429})
  assert.ok(db.blob(1,c.keyid,first,1))
  assert.throws(()=>db.blob(1,c.keyid,first,1),{status:429})
  assert.throws(()=>db.access(true,expiry+1),{status:402})
  db.access(false,expiry+29*DAY)
  assert.throws(()=>db.access(false,expiry+30*DAY),{status:402})
  assert.throws(()=>db.blob(1,c.keyid,first,2,expiry+30*DAY-1),{status:404})
  db.queueExpired(expiry+30*DAY-1)
  assert.equal(db.publicProfile().used,100)
  db.queueExpired(expiry+30*DAY)
  // Without a confirmed end date, a billing outage must not erase a current note.
  assert.equal(db.publicProfile().used,100)
  db.record({...receipt,active:false},expiry+30*DAY)
  db.queueExpired(expiry+30*DAY)
  assert.equal(db.publicProfile().used,0)
  assert.equal(db.one("SELECT COUNT(*) AS n FROM purge").n,2)
})
test("existing ledgers migrate both byte counters and a late renewal cannot expose expired data",()=>{
  const store=storage()
  const db=new Ledger(store)
  db.record(receipt)
  const c=newChange()
  db.reserve(c,2)
  db.commit(c,db.reserve(c,2).blob)
  db.exec("DROP TABLE totals")
  const migrated=new Ledger(store)
  const totals=()=>({...migrated.one("SELECT used,reserved FROM totals")})
  assert.deepEqual(totals(),{used:100,reserved:100})
  const now=expiry+31*DAY
  migrated.record({...receipt,active:false},expiry)
  migrated.record({...receipt,expires:now+DAY},now)
  assert.deepEqual(totals(),{used:0,reserved:0})
  assert.deepEqual(migrated.changes(1,'c'.repeat(64),0,now),[])
  assert.equal(migrated.one("SELECT COUNT(*) AS n FROM purge").n,2)
})
const removeAccount=async a=>{
  const req=new Request("https://sync.example/account",{method:"DELETE",headers:{"x-confirm-deletion":a.db.profile().account}})
  assert.equal((await a.fetch(req)).status,202)
}
test("a delayed alarm erases expired data without contacting billing or uploading queued backups",async()=>{
  const store=storage(),deleted=[]
  const a=new Account({storage:store},{R2_BUDGET:namespace(),BLOBS:{async delete(keys){deleted.push(...keys)}}})
  const start=Date.now()-40*DAY
  a.db.record({...receipt,expires:start+DAY},start)
  const c=newChange(),{blob}=a.db.reserve(c,2,start)
  a.db.commit(c,blob,start)
  a.db.record({...receipt,active:false,expires:start+DAY},start+DAY)
  await a.alarm()
  assert.deepEqual(deleted,[blob])
  assert.equal(a.db.publicProfile().used,0)
  assert.equal(store.alarm,null)
})
test("deletion drains multiple pages and waits for an R2 upload already in flight",async()=>{
  const store=storage(),objects=new Set()
  const started=Promise.withResolvers(),finish=Promise.withResolvers()
  const a=new Account({storage:store},{R2_BUDGET:namespace(),WRITE_BUDGET:200,BLOBS:{
    async put(key){started.resolve();await finish.promise;objects.add(key);return {size:100}},
    async delete(keys){for(const key of keys)objects.delete(key)}
  }})
  a.db.record(receipt)
  for(let i=0;i<129;i++)objects.add(a.db.reserve(newChange(),200).blob)
  const c=newChange()
  const push=a.fetch(new Request("https://sync.example/v1/1/push",{method:"POST",body:new Uint8Array(100),
    headers:{"x-vault-key":c.keyid,"x-file-id":c.file,"x-change-id":c.id,"x-base":"0","content-length":"100"}}))
  await started.promise
  await removeAccount(a)
  assert.throws(()=>a.db.record(receipt),{status:410})
  await a.alarm()
  await a.alarm()
  assert.equal(objects.size,0)
  assert.ok(store.alarm && !store.erased)
  finish.resolve()
  assert.equal((await push).status,402)
  assert.equal(objects.size,1)
  await a.alarm()
  assert.equal(objects.size,0)
  assert.equal(store.erased,true)
  assert.equal(store.alarm,null)
})
test("a failed B2 sidecar is cleaned up even across a failed DELETE and object restart",async t=>{
  const store=storage(),backups=new Set(),deleted=[]
  const env={R2_BUDGET:namespace(),B2_ENDPOINT:"https://b2.example",B2_BUCKET:"bucket",B2_REGION:"region",B2_KEY:"key",B2_KEY_ID:"id",
    BLOBS:{async get(){return new Response(new Uint8Array(100))},async delete(keys){deleted.push(...keys)}}}
  let rejectDelete=true
  t.mock.method(globalThis,"fetch",async req=>{
    const key=new URL(req.url).pathname
    if(req.method==="PUT"){
      if(key.endsWith(".json"))return new Response(null,{status:403})
      backups.add(key)
    } else {
      assert.equal(req.method,"DELETE")
      if(!backups.has(key))return new Response(null,{status:404})
      if(rejectDelete)return new Response(null,{status:403})
      backups.delete(key)
    }
    return new Response(null)
  })
  const a=new Account({storage:store},env)
  a.db.record(receipt)
  const c=newChange(),{blob}=a.db.reserve(c,2)
  a.db.commit(c,blob)
  await assert.rejects(a.alarm(),{status:503})
  assert.equal(backups.size,1)
  await removeAccount(a)
  await assert.rejects(a.alarm(),{status:503})
  assert.deepEqual(deleted,[blob])
  assert.ok(store.alarm && !store.erased)
  rejectDelete=false
  await new Account({storage:store},env).alarm()
  assert.deepEqual(deleted,[blob])
  assert.equal(backups.size,0)
  assert.equal(store.erased,true)
})
test("a real Request streams opaque bytes through the account routes; other accounts are isolated",async()=>{
  const blobs=new Map()
  const env={R2_BUDGET:namespace(),READ_BUDGET:'30',WRITE_BUDGET:'10',BLOBS:{
    async put(key,stream){const data=await new Response(stream).arrayBuffer();blobs.set(key,data);return {size:data.byteLength}},
    async get(key){return {body:blobs.get(key)}}}}
  const a=new Account({storage:storage()},env)
  const b=new Account({storage:storage()},env)
  a.db.record(receipt)
  b.db.record(receipt)
  assert.notEqual(a.db.profile().account,b.db.profile().account)
  const url='https://sync.example/v1/1/'
  const c=newChange()
  const headers={'x-vault-key':c.keyid,'x-file-id':c.file,'x-change-id':c.id,'x-base':'0','content-length':'100'}
  const bytes=crypto.getRandomValues(new Uint8Array(100))
  const written=await a.fetch(new Request(url+'push',{method:'POST',headers,body:bytes}))
  assert.equal(written.status,200)
  const {seq}=await written.json()
  const get=()=>new Request(url+'blob/'+seq,{headers:{'x-vault-key':c.keyid}})
  assert.equal((await b.fetch(get())).status,404)
  assert.deepEqual(new Uint8Array(await (await a.fetch(get())).arrayBuffer()),bytes)
  const config={...env,OIDC_ISSUER:"https://issuer.example",OIDC_AUDIENCE:"sanukite",OIDC_JWKS:"https://issuer.example/jwks"}
  assert.equal((await worker.fetch(get(),config)).status,401)
  assert.equal((await a.fetch(new Request('https://sync.example/checkout',{method:'POST'}))).status,503)
})

test('prepaid credits survive global restart, expire monthly and are never shared twice',async()=>{
  const store=storage()
  const cap={R2_WRITE_BUDGET:'65'}
  const one=new Allowance(namespace(cap,store))
  const others=new Allowance(namespace(cap,store))
  // Reserve a block, then simulate eviction of the account that held it.
  await one.take('writes')
  const issued=await Promise.allSettled(Array.from({length:60},()=>others.take('writes')))
  assert.equal(issued.filter(r=>r.status==='fulfilled').length,49)
  for(const r of issued)if(r.status==='rejected')assert.equal(r.reason.status,429)
  await assert.rejects(new Allowance(namespace(cap,store)).take('writes'),{status:429})
  const tiny=new R2Budget({storage:storage()},{...limits,R2_WRITE_BUDGET:'1'})
  assert.equal(tiny.grant('writes',Date.UTC(2026,11,31)).count,1)
  assert.throws(()=>tiny.grant('writes',Date.UTC(2026,11,31,23,59)),{status:429})
  assert.equal(tiny.grant('writes',Date.UTC(2027,0,1)).count,1)
  assert.throws(()=>tiny.grant('toString'),{status:400})
  await assert.rejects(new Allowance(namespace({R2_RESERVED_READS:'31'})).take('reads'),{status:503})
})

test('failed R2 writes spend credits, rejected authorizations release only the local reservation',async()=>{
  let attempts=0
  const env={R2_BUDGET:namespace({R2_WRITE_BUDGET:'1'}),WRITE_BUDGET:'2',BLOBS:{
    async put(){attempts++;throw Error('uncertain result')}
  }}
  const a=new Account({storage:storage()},env)
  a.db.record(receipt)
  const push=()=>{
    const c=newChange()
    return a.fetch(new Request('https://sync.example/v1/1/push',{method:'POST',body:new Uint8Array(100),
      headers:{'x-vault-key':c.keyid,'x-file-id':c.file,'x-change-id':c.id,'x-base':'0','content-length':'100'}}))
  }
  assert.equal((await push()).status,503)
  assert.equal((await push()).status,429)
  assert.equal(attempts,1)
  assert.equal(a.db.one('SELECT writes FROM budget').writes,1)
  assert.equal(a.db.one('SELECT reserved FROM totals').reserved,100)
  delete env.R2_BUDGET
  const orphan=new Account({storage:storage()},env)
  orphan.db.record(receipt)
  const c=newChange(),{blob,ticket}=orphan.db.reserve(c,1)
  await assert.rejects(orphan.authorizeR2('writes',ticket,blob))
  assert.equal(orphan.db.one('SELECT reserved FROM totals').reserved,0)
})

test('only server-identified old revisions or grace downloads use protected credits',async()=>{
  let reads=0
  const env={R2_BUDGET:namespace({R2_READ_BUDGET:'3',R2_RESERVED_READS:'2'}),READ_BUDGET:'1',RECOVERY_READ_BUDGET:'2',
    BLOBS:{async get(){reads++;return {body:'ciphertext'}}}}
  const a=new Account({storage:storage()},env)
  a.db.record(receipt)
  const first=newChange()
  const old=a.db.commit(first,a.db.reserve(first,2).blob)
  const change={...newChange(),base:old}
  const current=a.db.commit(change,a.db.reserve(change,2).blob)
  const get=async seq=>(await a.fetch(new Request('https://sync.example/v1/1/blob/'+seq,
    {headers:{'x-vault-key':change.keyid,'x-recovery':'true'}}))).status
  assert.equal(await get(current),200)
  assert.equal(await get(current),429)
  assert.equal(await get(old),200)
  a.db.record({...receipt,active:false})
  assert.equal(await get(current),200)
  assert.equal(await get(old),429)
  assert.equal(reads,3)
})
