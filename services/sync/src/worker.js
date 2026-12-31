import { createRemoteJWKSet,jwtVerify } from "jose"
import { AwsClient } from "aws4fetch"
import { Ledger,DAY,HttpError,requireThat } from "./ledger.js"
import { Allowance } from "./operations.js"
import { salesPlan } from "./cost.js"
export { R2Budget } from "./operations.js"
import { verifyPlayProduct,verifySubscription,checkout,checkoutStatus,manage,mobileReady } from "./billing.js"

const respond=(value,status=200)=>Response.json(value,{status,headers:{"Cache-Control":"no-store"}})
const failure=e=>respond({error:e instanceof HttpError ? "request_rejected" : "temporarily_unavailable"},e instanceof HttpError ? e.status : 503)
async function readJson(req){
  const length=Number(req.headers.get("content-length"))
  requireThat(length>0 && length<=16384,413)
  try {return await req.json()} catch {throw new HttpError(400)}
}
let keys
async function subject(req,env){
  const header=req.headers.get("authorization")
  requireThat(env.OIDC_ISSUER?.startsWith("https://") && env.OIDC_JWKS?.startsWith("https://") && env.OIDC_AUDIENCE,503)
  requireThat(header?.startsWith("Bearer ") && header.length<=16384,401)
  keys ??=createRemoteJWKSet(new URL(env.OIDC_JWKS))
  try{
    const {payload}=await jwtVerify(header.slice(7),keys,{
      algorithms:["RS256","ES256"],issuer:env.OIDC_ISSUER,audience:env.OIDC_AUDIENCE,
      requiredClaims:["sub","exp","iat"]
    })
    requireThat(typeof payload.sub==="string" && payload.sub.length>0,401)
    return JSON.stringify([payload.iss,payload.sub])
  }catch{throw new HttpError(401)}
}

export default {
  async fetch(request,env){
    try {
      const url=new URL(request.url)
      requireThat(url.protocol==="https:",403)
      if(url.pathname==="/play/verify" && request.method==="POST"){
        requireThat(env.PLAY_PRODUCTS_ENABLED==="yes",503)
        return respond(await verifyPlayProduct(env,await readJson(request)))
      }
      const sub=await subject(request,env)
      const account=env.ACCOUNTS.get(env.ACCOUNTS.idFromName(sub))
      return await account.fetch(request)
    }catch(e){return failure(e)}
  }
}

function b2(env){
  requireThat(env.B2_ENDPOINT?.startsWith("https://") && env.B2_KEY_ID && env.B2_KEY && env.B2_REGION && env.B2_BUCKET,503)
  const client=new AwsClient({accessKeyId:env.B2_KEY_ID,secretAccessKey:env.B2_KEY,service:"s3",region:env.B2_REGION,retries:1})
  return async(method,key,body)=>{
    const url=env.B2_ENDPOINT+"/"+env.B2_BUCKET+"/"+key
    const res=await client.fetch(url,{method,body})
    requireThat(res.ok || method==="DELETE" && res.status===404,503)
  }
}

export class Account {
  constructor(ctx,env){
    this.ctx=ctx
    this.env=env
    this.uploading=new Set()
    this.allowance=new Allowance(env.R2_BUDGET)
  }
  get db(){
    return this.ledger ??= new Ledger(this.ctx.storage)
  }
  async fetch(req){
    try{
      const route=req.method+" "+new URL(req.url).pathname
      if(["POST /subscription","POST /preflight","POST /checkout","DELETE /account"].includes(route)){
        return await this.billing(async()=>this.handle(req))
      }
      return await this.handle(req)
    }catch(e){return failure(e)}
  }
  // Keep payment mutations for one account exclusive across external awaits.
  // The shared budget object serializes reservations across different accounts.
  async billing(fn){
    requireThat(!this.billingBusy,409)
    this.billingBusy=true
    try{return await fn()}finally{this.billingBusy=false}
  }
  async schedule(delay=15*60000){
    const at=await this.ctx.storage.getAlarm()
    const time=Date.now()+delay
    if(!at || at>time)await this.ctx.storage.setAlarm(time)
  }
  async authorizeR2(kind,ticket,blob){
    const db=this.db
    try{
      if(ticket.write)await this.schedule()
      await this.allowance.take(kind)
      // Account deletion or expiry can happen during the grant request.
      requireThat(this.ledger===db,410)
      db.access(ticket.write)
    }catch(error){
      if(this.ledger===db)db.releaseUnsent(ticket,blob)
      throw error
    }
  }
  order(){
    return this.db.one("SELECT * FROM checkout WHERE id=1")
  }
  async discardOrder(order){
    await this.allowance.seat("cancel",this.db.profile().account,"stripe",order.ticket)
    this.db.exec("DELETE FROM checkout WHERE ticket=?",order.ticket)
  }
  async beginCheckout(account,period){
    if(this.order()?.reference){
      await this.checkOrder()
      requireThat(!this.db.publicProfile().active,409)
    }
    const prior=this.order()
    requireThat(!prior || prior.period===period,409)
    if(prior?.reference)return {reference:prior.reference,url:prior.url}
    await this.schedule()
    // Write intent before reserving. A restart before the URL was persisted
    // leaves no payable link in the user's hands; the alarm can undo the hold.
    const ticket=prior?.ticket ?? crypto.randomUUID()
    if(!prior)this.db.exec("INSERT INTO checkout(id,ticket,period) VALUES(1,?,?)",ticket,period)
    try{
      await this.allowance.seat("reserve",account,"stripe",ticket)
      const result=await checkout(this.env,account,period,ticket)
      this.db.exec("UPDATE checkout SET reference=?,url=? WHERE ticket=?",result.reference,result.url,ticket)
      return result
    }catch(e){
      await this.discardOrder({ticket})
      throw e
    }
  }
  async checkOrder(deleting=false){
    const order=this.order()
    if(!order)return
    if(!order.reference)return this.discardOrder(order)
    const previous=this.db.profile()
    const state=await checkoutStatus(this.env,previous.account,order.reference,deleting)
    if(state.status==="expired" || deleting || state.closed && previous.reference!==state.receipt.reference){
      return this.discardOrder(order)
    }
    if(state.status==="complete" && (state.receipt.active || state.closed)){
      await this.recordReceipt(previous,state.receipt,order)
    }
  }
  async reconcile(data){
    const previous=this.db.profile()
    const checked=await verifySubscription(this.env,previous.account,data)
    const order=this.order()
    const matched=checked.source==="stripe" && order?.reference===data.reference ? order : null
    return this.recordReceipt(previous,checked,matched)
  }
  async recordReceipt(previous,checked,matched){
    // A slower verification must never overwrite a newer receipt or resurrect a deleted account.
    const current=this.db.profile()
    requireThat(current.account===previous.account && current.checked===previous.checked,409)
    await this.schedule()
    // Always honor a verified purchase, including a delayed store approval or a
    // paid checkout restored during a sales pause. Refunds keep their grace seat.
    const retain=()=>this.allowance.seat("retain",current.account,checked.source,matched?.ticket)
    if(checked.active)await retain()
    const profile=this.db.record(checked)
    if(!checked.active)await retain()
    if(matched)this.db.exec("DELETE FROM checkout WHERE ticket=?",matched.ticket)
    return profile
  }
  async handle(req){
    const env=this.env, db=this.db
    const {pathname,searchParams}=new URL(req.url)
    const route=req.method+" "+pathname
    const profile=db.profile()
    requireThat(profile.reference || !profile.ended,410)
    if(route==="GET /account")return respond(db.publicProfile())
    if(route==="POST /subscription"){
      return respond(await this.reconcile(await readJson(req)))
    }
    if(route==="POST /preflight"){
      requireThat(salesPlan(env),503)
      requireThat(!db.publicProfile().active,409)
      const {source}=await readJson(req)
      requireThat(["apple","play"].includes(source))
      await mobileReady(env,source)
      return respond(await this.allowance.seat("reserve",profile.account,source))
    }
    if(route==="POST /checkout"){
      requireThat(salesPlan(env),503)
      requireThat(!db.publicProfile().active,409)
      const {period}=await readJson(req)
      requireThat(["month","year"].includes(period))
      return respond(await this.beginCheckout(profile.account,period))
    }
    if(route==="POST /manage"){
      requireThat(profile.source==="stripe",409)
      return respond(await manage(env,profile.account,profile.reference))
    }
    if(route==="DELETE /account"){
      requireThat(req.headers.get("x-confirm-deletion")===profile.account,409)
      await this.checkOrder(true)
      // Keep the scheduled cleanup durable. Disable read/write authorization immediately.
      this.ctx.storage.transactionSync(()=>{
        db.exec("UPDATE profile SET active=0,ended=?,expires=1,reference=NULL,source=NULL WHERE id=1",Date.now()-31*DAY)
        db.exec("DELETE FROM vaults")
      })
      await this.schedule(1000)
      return respond({deleting:true},202)
    }
    const match=/^\/v1\/([123])\/(changes|history|history-cleanup|push|blob\/(\d+))$/.exec(pathname)
    requireThat(match,404)
    const vault=Number(match[1]),keyid=req.headers.get("x-vault-key")
    if(match[2]==="history-cleanup"){
      if(req.method==="GET")return respond(db.historyPreview(vault,keyid))
      requireThat(req.method==="POST" && req.headers.get("x-confirm-history")===String(vault),405)
      const preview=await readJson(req)
      await this.schedule(1000)
      requireThat(this.ledger===db,410)
      return respond(db.clearHistory(vault,keyid,preview))
    }
    if(match[2]==="history" && req.method==="GET"){
      return respond(db.history(vault,keyid,searchParams.get("file"),Number(searchParams.get("before"))))
    }
    if(match[2]==="changes" && req.method==="GET"){
      return respond(db.changes(vault,keyid,Number(searchParams.get("after"))))
    }
    if(match[3] && req.method==="GET"){
      const {blob,kind,ticket}=db.blob(vault,keyid,Number(match[3]),Number(env.READ_BUDGET),Date.now(),Number(env.RECOVERY_READ_BUDGET))
      await this.authorizeR2(kind,ticket,blob)
      const obj=await env.BLOBS.get(blob)
      requireThat(obj,503)
      return new Response(obj.body,{headers:{"Cache-Control":"no-store","Content-Type":"application/octet-stream"}})
    }
    requireThat(match[2]==="push" && req.method==="POST",405)
    const change={vault,keyid,file:req.headers.get("x-file-id"),id:req.headers.get("x-change-id"),
      base:Number(req.headers.get("x-base")),size:Number(req.headers.get("content-length"))}
    const {seq,blob,ticket}=db.reserve(change,Number(env.WRITE_BUDGET))
    if(seq)return respond({seq})
    this.uploading.add(blob)
    try {
      await this.authorizeR2("writes",ticket,blob)
      const obj=await env.BLOBS.put(blob,req.body)
      requireThat(obj?.size===change.size,503)
      return respond({seq:db.commit(change,blob)})
    } finally {
      this.uploading.delete(blob)
    }
  }
  async purge(){
    const {db,env}=this
    // A pending PUT can finish after account deletion. Keep its key queued until
    // it settles so a late R2 write cannot outlive its deletion record.
    const primary=db.exec("SELECT blob FROM purge WHERE primaryGone=0 LIMIT 128").toArray()
      .map(row=>row.blob).filter(blob=>!this.uploading.has(blob))
    if(primary.length){
      await env.BLOBS.delete(primary)
      db.storage.transactionSync(()=>{
        for(const blob of primary)db.exec("UPDATE purge SET primaryGone=1 WHERE blob=?",blob)
        db.exec("DELETE FROM purge WHERE primaryGone=1 AND backed=0")
      })
    }
    const backups=db.exec("SELECT blob FROM purge WHERE primaryGone=1 LIMIT 8").toArray()
    if(backups.length){
      const send=b2(env)
      for(const {blob} of backups){
        await send("DELETE",blob+".json")
        await send("DELETE",blob)
        db.exec("DELETE FROM purge WHERE blob=?",blob)
      }
    }
    return Boolean(db.one("SELECT 1 FROM purge LIMIT 1"))
  }
  async alarm(){
    const {db,env}=this
    // Schedule first so a temporary backend failure cannot abandon cleanup.
    await this.schedule(6*3600000)
    if(this.billingBusy)return this.schedule(60000)
    await this.billing(async()=>{
      await this.checkOrder()
      const p=db.profile()
      if(p.reference && Date.now()-p.checked>12*3600000 && !db.pastGrace()){
        await this.reconcile(p)
      }
    })
    db.queueExpired()
    if(await this.purge()){
      await this.schedule(1000)
      return
    }
    if(db.pastGrace()){
      // Deletion or expiry may have happened while storage calls were in flight.
      if(db.one("SELECT 1 FROM versions UNION ALL SELECT 1 FROM pending LIMIT 1")){
        await this.schedule(1000)
        return
      }
      return this.billing(async()=>{
        const profile=db.profile()
        const deleting=!profile.reference
        await this.allowance.seat(deleting ? "delete" : "release",profile.account)
        if(deleting){
          await this.ctx.storage.deleteAll()
          this.ledger=null
        }else if(this.order())return
        await this.ctx.storage.deleteAlarm()
      })
    }
    if(!db.profile().reference && !this.order())return this.ctx.storage.deleteAlarm()
    // Separate object credentials, no access to the user's recovery key.
    const rows=db.exec("SELECT v.*, k.keyid FROM versions v JOIN vaults k ON v.vault=k.slot WHERE backed<>1 ORDER BY seq LIMIT 8").toArray()
    if(rows.length){
      const send=b2(env)
      for(const row of rows){
        if(db.pastGrace())return
        try{
          await this.allowance.take("reads")
        }catch(error){
          // Already scheduled for a later pass. Avoid an immediate retry storm.
          if(error instanceof HttpError && error.status===429)return
          throw error
        }
        if(db.pastGrace())return
        const object=await env.BLOBS.get(row.blob)
        requireThat(object,503)
        const data=await object.arrayBuffer()
        const digest=await crypto.subtle.digest("SHA-256",data)
        const sha256=Array.from(new Uint8Array(digest),b=>b.toString(16).padStart(2,"0")).join("")
        // Persist an uncertain result before the first request. A crash or a
        // rejected sidecar leaves both keys eligible for retry and deletion.
        if(db.pastGrace() || !db.one("UPDATE versions SET backed=-1 WHERE blob=? RETURNING blob",row.blob))return
        await send("PUT",row.blob,data)
        if(db.pastGrace())return
        await send("PUT",row.blob+".json",JSON.stringify({...row,sha256}))
        db.exec("UPDATE versions SET backed=1 WHERE blob=?",row.blob)
      }
      if(rows.length===8)await this.schedule(30000)
    }
  }
}
