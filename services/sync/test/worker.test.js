// Runs the actual Worker, SQLite Durable Objects and R2 locally. No external traffic.
import { test } from 'node:test'
import assert from 'node:assert/strict'
import { createRequire } from 'node:module'
import { fileURLToPath } from 'node:url'
import { SignJWT, exportJWK, exportPKCS8, generateKeyPair } from 'jose'
import lowLoad from '../tools/cost.low-load.example.json' with {type:'json'}
const require = createRequire(import.meta.url)
const tools = createRequire(require.resolve('wrangler/package.json'))
const { Miniflare, convertV4MiniflareOptions } = tools('miniflare')
const { build } = tools('esbuild')
const base = 'https://sync.example'
const issuer = 'https://issuer.example'
const audience = 'test-client'
const expires = Math.floor(Date.now() / 1000) + 3600

async function fixture(t,overrides={}) {
  const { privateKey, publicKey } = await generateKeyPair('ES256')
  const play = await generateKeyPair('RS256',{extractable:true})
  const jwk = { ...await exportJWK(publicKey), kid: 'fixture', alg: 'ES256' }
  const token = (name, options = {}) => new SignJWT(options.claims ?? {})
    .setIssuer(options.issuer ?? issuer).setSubject(name)
    .setAudience(options.audience ?? audience).setIssuedAt().setExpirationTime(options.expires ?? '10m')
    .setProtectedHeader({ alg: 'ES256', kid: jwk.kid }).sign(privateKey)
  const [alice, bob] = await Promise.all([token('alice'), token('bob')])
  const receipts = new Map()
  const backups = new Map()
  const subscriptions = new Map()
  const refundedInvoices = new Set()
  const outbound = async request => {
    const url = new URL(request.url)
    if (url.href === issuer + '/jwks') return Response.json({ keys: [jwk] })
    if (url.origin === 'https://b2.example') {
      assert.match(request.headers.get('authorization'), /^AWS4-HMAC-SHA256 /)
      if (request.method === 'PUT') backups.set(url.pathname, Buffer.from(await request.arrayBuffer()))
      else if (request.method === 'DELETE') backups.delete(url.pathname)
      else assert.fail('unrecognized backup operation')
      return new Response(null, { status: 200 })
    }
    if (url.origin !== 'https://api.stripe.com') assert.fail('unexpected service')
    assert.equal(request.headers.get('authorization'), 'Bearer sk_test_fixture')
    if (url.pathname === '/v1/checkout/sessions') {
      const fields = new URLSearchParams(await request.text())
      const account = fields.get('client_reference_id')
      const metadata = { sanukite_account: fields.get('subscription_data[metadata][sanukite_account]') }
      assert.equal(account, metadata.sanukite_account)
      const suffix = String(receipts.size + 1)
      const sessionId = 'cs_test_' + suffix
      const id = 'sub_' + suffix
      const price = { id: fields.get('line_items[0][price]') }
      const session = { id: sessionId, status: 'complete', mode: 'subscription', metadata,
        client_reference_id: account, subscription: id, livemode: false, url: 'https://checkout.stripe.com/pay/' + suffix }
      subscriptions.set(id, { id, livemode: false, metadata, status: 'active',
        latest_invoice: { id: 'in_' + suffix, amount_paid: 390, status: 'paid' },
        items: { data: [{ quantity: 1, current_period_end: expires, price }] } })
      receipts.set(sessionId, session)
      return Response.json(session)
    }
    const id = url.pathname.split('/').at(-1)
    if (receipts.has(id)) return Response.json(receipts.get(id))
    if (subscriptions.has(id)) return Response.json(subscriptions.get(id))
    if (url.pathname === '/v1/invoice_payments') {
      const charge = { paid:true, refunded:refundedInvoices.has(url.searchParams.get('invoice')), disputed:false, livemode:false }
      return Response.json({ data: [{ invoice: url.searchParams.get('invoice'), status: 'paid',
        payment: { payment_intent: { latest_charge: charge } } }] })
    }
    assert.fail('unrecognized Stripe request')
  }
  // Expose alarm only to this local harness, so the test need not wait hours.
  const bundle = await build({
    stdin: { resolveDir: fileURLToPath(new URL('../src/', import.meta.url)),
      contents: [
        "import worker, {Account as ProductionAccount} from './worker.js'",
        "export { R2Budget } from './worker.js'",
        "export default worker",
        "export class Account extends ProductionAccount {",
        "  async fetch(req) {",
        "    if (new URL(req.url).pathname !== '/test-alarm') return super.fetch(req)",
        "    await this.alarm()",
        "    return new Response(null, {status:204})",
        "  }",
        "}"
      ].join('\n')
    }, bundle: true, platform: 'browser', format: 'esm', external: ['node:*'], write: false
  })
  const worker = new Miniflare(convertV4MiniflareOptions({
    name: 'test-sync', modules: true, script: bundle.outputFiles[0].text,
    compatibilityDate: '2026-10-01', compatibilityFlags: ['nodejs_compat'],
    durableObjects: { ACCOUNTS: { className: 'Account', useSQLite: true },
      R2_BUDGET: { className: 'R2Budget', useSQLite: true } },
    r2Buckets: { BLOBS: 'test-private' },
    bindings: {
      OIDC_JWKS: issuer + '/jwks', OIDC_ISSUER: issuer, OIDC_AUDIENCE: audience,
      PLAY_SYNC_PRODUCTS: 'sync_month', PLAY_SERVICE_ACCOUNT_JSON: JSON.stringify({
        type:'service_account',client_email:'fixture@example.invalid',private_key:await exportPKCS8(play.privateKey)
      }),
      STRIPE_SECRET_KEY: 'sk_test_fixture', STRIPE_MONTH_PRICE: 'price_M',
      STRIPE_YEAR_PRICE: 'price_Y', STRIPE_RETURN_URL: base + '/thankyou',
      B2_ENDPOINT: 'https://b2.example', B2_KEY_ID: 'fixture', B2_KEY: 'fixture',
      B2_REGION: 'test', B2_BUCKET: 'backup', SALES: 'on', COST_PLAN: JSON.stringify({...lowLoad,seats:1}),
      WRITE_BUDGET: '1', READ_BUDGET: '1', RECOVERY_READ_BUDGET: '1',
      R2_WRITE_BUDGET: '2', R2_READ_BUDGET: '3', R2_RESERVED_READS: '1', ...overrides
    },
    outboundService: outbound
  }))
  t.after(() => worker.dispose())
  const fingerprint = 'a'.repeat(64)
  const send = (auth, path, data, headers = {}, method = data ? 'POST' : 'GET') => {
    const body = data instanceof Uint8Array || !data ? data : JSON.stringify(data)
    return worker.dispatchFetch(base + path, { method, body,
      headers: { Authorization: 'Bearer ' + auth, 'x-vault-key': fingerprint, ...headers } })
  }
  const expect = async (response, status = 200) => {
    const result = await response
    const text = await result.text()
    assert.equal(result.status, status, text)
    return text ? JSON.parse(text) : null
  }
  return {send,expect,token,receipts,subscriptions,backups,alice,bob,refundedInvoices}
}

test('browser and device grants for the same OIDC subject share an account and subscription', async t => {
  const {send, expect, token, alice} = await fixture(t)
  const browser = await expect(send(alice, '/account'))
  const order = await expect(send(alice, '/checkout', {period:'month'}))
  await expect(send(alice, '/subscription', {source:'stripe', reference:order.reference}))
  const claims = {azp:'mobile', email:'alias@example.invalid'}
  const device = await token('alice', {claims, audience:[audience, issuer + '/userinfo']})
  const account = await expect(send(device, '/account'))
  assert.equal(account.account, browser.account)
  assert.equal(account.active, true)
  const other = await expect(send(await token('other', {claims}), '/account'))
  assert.notEqual(other.account, account.account)
  assert.equal(other.active, false)
  for (const options of [{issuer:'https://other.example'}, {audience:'another-api'}, {expires:1}]) {
    await expect(send(await token('alice', options), '/account'), 401)
  }
})

test('sales pause blocks new orders but not a paid receipt or its subsequent cancellation',async t=>{
  const {send,expect,subscriptions,receipts,alice,refundedInvoices}=await fixture(t,{SALES:'off',COST_PLAN:''})
  const {account}=await expect(send(alice,'/account'))
  await expect(send(alice,'/preflight',{source:'play'}),503)
  await expect(send(alice,'/checkout',{period:'month'}),503)
  assert.equal(receipts.size,0)
  const order={id:'sub_existing',livemode:false,metadata:{sanukite_account:account},status:'active',
    latest_invoice:{id:'in_old',amount_paid:390,status:'paid'},
    items:{data:[{quantity:1,current_period_end:expires,price:{id:'price_M'}}]}}
  subscriptions.set(order.id,order)
  const receipt={source:'stripe',reference:order.id}
  assert.equal((await expect(send(alice,'/subscription',receipt))).active,true)
  refundedInvoices.add(order.latest_invoice.id)
  const ended=await expect(send(alice,'/subscription',receipt))
  assert.equal(ended.active,false)
  assert.ok(ended.readUntil>Date.now())
})

test('workerd admits just one concurrent buyer, protects pending orders, and reconciles closed-browser payments',async t=>{
  const {send,expect,receipts,subscriptions,alice,bob,refundedInvoices}=await fixture(t)
  const start=auth=>send(auth,'/checkout',{period:'month'})
  const contenders=[alice,bob]
  const attempts=await Promise.all(contenders.map(start))
  assert.deepEqual(attempts.map(r=>r.status).sort(),[200,429])
  assert.equal(receipts.size,1)
  const winner=attempts.findIndex(r=>r.status===200)
  const paid=contenders[winner], waiting=contenders[1-winner]
  const order=await attempts[winner].json()
  const checkout=receipts.get(order.reference)
  checkout.status='open'
  assert.deepEqual(await expect(start(paid)),order)
  await expect(send(paid,'/checkout',{period:'year'}),409)
  await expect(send(paid,'/preflight',{source:'play'}),409)
  assert.equal(receipts.size,1)
  await expect(send(paid,'/test-alarm'),204)
  await expect(send(waiting,'/preflight',{source:'play'}),429)
  checkout.status='complete'
  await expect(send(paid,'/test-alarm'),204)
  const profile=await expect(send(paid,'/account'))
  assert.equal(profile.active,true)
  subscriptions.get(checkout.subscription).status='canceled'
  const ended=await expect(send(paid,'/subscription',{source:'stripe',reference:checkout.subscription}))
  assert.equal(ended.active,false)
  await expect(start(waiting),429)
  await expect(send(paid,'/account',null,{'x-confirm-deletion':profile.account},'DELETE'),202)
  await expect(start(waiting),429)
  await expect(send(paid,'/test-alarm'),204)
  const abandoned=await expect(start(waiting))
  receipts.get(abandoned.reference).status='expired'
  await expect(send(waiting,'/test-alarm'),204)
  // A payment refunded before the first app callback cannot leave a permanent hold.
  const refunded=await expect(start(waiting))
  refundedInvoices.add(subscriptions.get(receipts.get(refunded.reference).subscription).latest_invoice.id)
  await expect(send(waiting,'/test-alarm'),204)
  await expect(send(paid,'/preflight',{source:'apple'}),503)
  const mobile=await expect(send(paid,'/preflight',{source:'play'}))
  assert.equal(mobile.account,(await expect(send(paid,'/account'))).account)
  assert.equal(mobile.source,'play')
  assert.ok(mobile.reservedUntil>Date.now())
  assert.deepEqual(await expect(send(paid,'/preflight',{source:'play'})),mobile)
  await expect(start(waiting),429)
})

test('history cleanup requires a matching vault, confirmation and current preview', async t => {
  const {send,expect,alice,bob}=await fixture(t,{WRITE_BUDGET:'3',R2_WRITE_BUDGET:'3',R2_READ_BUDGET:'5'})
  const order=await expect(send(alice,'/checkout',{period:'month'}))
  await expect(send(alice,'/subscription',{source:'stripe',reference:order.reference}))
  const payload=crypto.getRandomValues(new Uint8Array(140))
  const push=async base=>expect(send(alice,'/v1/1/push',payload,{
    'x-file-id':'b'.repeat(64),'x-change-id':crypto.randomUUID(),'x-base':String(base)
  }))
  const first=await push(0)
  const next=await push(first.seq)
  const path='/v1/1/history-cleanup'
  const headers={'x-confirm-history':'1'}
  const preview=await expect(send(alice,path))
  assert.deepEqual(preview,{count:1,bytes:payload.length,through:next.seq})
  await expect(send(bob,path),402)
  await expect(send(alice,path,preview),405)
  await expect(send(alice,path,preview,{'x-confirm-history':'2'}),405)
  const latest=await push(next.seq)
  await expect(send(alice,path,preview,headers),409)
  const final=await expect(send(alice,path))
  assert.deepEqual(await expect(send(alice,path,final,headers)),final)
  assert.equal((await expect(send(alice,'/account'))).used,payload.length)
  assert.equal((await expect(send(alice,'/v1/1/changes')))[0].seq,latest.seq)
  await expect(send(alice,'/v1/1/blob/'+first.seq),404)
})

test('workerd isolates paid Vaults and backups through renewal, expiry and deletion', async t => {
  const {send,expect,token,subscriptions,backups,alice,bob}=await fixture(t)
  const pay = async auth => {
    const result = await expect(send(auth, '/checkout', { period: 'month' }))
    const receipt = { source: 'stripe', reference: result.reference }
    assert.equal((await expect(send(auth, '/subscription', receipt))).active, true)
    return receipt
  }
  await expect(send('bad', '/account'), 401)
  const a = await expect(send(alice, '/account'))
  const b = await expect(send(bob, '/account'))
  assert.notEqual(a.account, b.account)
  await expect(send(alice, '/v1/1/changes'), 402)
  const receipt = await pay(alice)
  await expect(send(bob, '/subscription', receipt), 503)
  assert.equal((await expect(send(bob, '/account'))).active, false)
  // Two pre-existing, independently verified purchases predate this one-seat
  // configuration. They still reconcile, but cannot create new checkout links.
  const restore = async (auth,id)=>{
    const {account}=await expect(send(auth,'/account'))
    subscriptions.set(id,{...subscriptions.get('sub_1'),id,metadata:{sanukite_account:account}})
    assert.equal((await expect(send(auth,'/subscription',{source:'stripe',reference:id}))).active,true)
  }
  await restore(bob,'sub_B')
  const carol=await token('carol')
  await restore(carol,'sub_C')
  await expect(send(alice, '/checkout', { period: 'month' }), 409)
  const payload = crypto.getRandomValues(new Uint8Array(140))
  const change = { 'x-file-id': 'b'.repeat(64), 'x-change-id': crypto.randomUUID(), 'x-base': '0' }
  const push = () => send(alice, '/v1/1/push', payload, change)
  const { seq } = await expect(push())
  assert.equal((await expect(push())).seq, seq)
  await expect(send(alice, '/v1/1/push', payload, { ...change, 'x-change-id': crypto.randomUUID() }), 409)
  assert.equal((await expect(send(alice, '/v1/1/changes')))[0].seq, seq)
  assert.deepEqual(await expect(send(bob, '/v1/1/changes')), [])
  const history = '/v1/1/history?file=' + change['x-file-id']
  const [version] = await expect(send(alice, history))
  assert.equal(version.seq, seq)
  assert.ok(version.created > 0)
  assert.deepEqual(await expect(send(alice, history + '&before=' + seq)), [])
  assert.deepEqual(await expect(send(bob, history)), [])
  await expect(send(alice, '/v1/1/history?file=bad'), 400)
  await expect(send(bob, '/v1/1/blob/' + seq), 404)
  await expect(send(alice, '/v1/2/blob/' + seq), 404)
  const download = () => send(alice, '/v1/1/blob/' + seq)
  assert.deepEqual(new Uint8Array(await (await download()).arrayBuffer()), payload)
  await expect(send(alice, '/test-alarm'), 204)
  assert.equal(backups.size, 2)
  const metadata = [...backups].find(([key]) => key.endsWith('.json'))
  const row = JSON.parse(metadata[1])
  assert.equal(row.seq, seq)
  assert.ok(row.blob.startsWith(a.account + '/'))
  assert.deepEqual(backups.get('/backup/' + row.blob), Buffer.from(payload))
  assert.equal(row.sha256, Buffer.from(await crypto.subtle.digest('SHA-256', payload)).toString('hex'))
  // The first download plus its backup used both ordinary B credits. The second
  // account can use the last A credit, but neither account can cross the cap.
  const next = { ...change, 'x-change-id': crypto.randomUUID(), 'x-file-id': 'c'.repeat(64) }
  const { seq: other } = await expect(send(bob, '/v1/1/push', payload, next))
  // Carol has spent no personal credits.
  await expect(send(carol, '/v1/1/push', payload, next), 429)
  assert.equal((await expect(push())).seq, seq)
  await expect(send(bob, '/v1/1/blob/' + other, null, { 'x-recovery': 'yes' }), 429)
  await expect(send(bob, '/test-alarm'), 204)
  assert.equal(backups.size, 2)
  await expect(download(), 429)
  await expect(send(alice, '/writes', {}), 404)
  await expect(send(await token('visitor'), '/checkout', { period: 'month' }), 429)
  subscriptions.get('sub_1').status = 'canceled'
  const inactive = await expect(send(alice, '/subscription', { source: 'stripe', reference: 'sub_1' }))
  assert.equal(inactive.active, false)
  await expect(push(), 402)
  assert.deepEqual(new Uint8Array(await (await download()).arrayBuffer()), payload)
  await expect(download(), 429)
  await expect(send(alice, '/account', null, { 'x-confirm-deletion': b.account }, 'DELETE'), 409)
  await expect(send(alice, '/account', null, { 'x-confirm-deletion': a.account }, 'DELETE'), 202)
  await expect(download(), 410)
  await expect(send(alice, '/test-alarm'), 204)
  assert.equal(backups.size, 0)
  assert.equal((await expect(send(bob, '/account'))).active, true)
})
