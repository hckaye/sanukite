import { test } from 'node:test'
import assert from 'node:assert/strict'
import { exportPKCS8, generateKeyPair, importPKCS8, SignJWT, jwtVerify } from 'jose'
import { X509Certificate, sign as signData } from 'node:crypto'
import { execFileSync } from 'node:child_process'
import { existsSync, mkdtempSync, readFileSync, readdirSync, rmdirSync, unlinkSync, writeFileSync } from 'node:fs'
import { createRequire } from 'node:module'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { fileURLToPath } from 'node:url'
import { AsnConvert, OctetString } from '@peculiar/asn1-schema'
import { BasicOCSPResponse, OCSPResponse } from '@peculiar/asn1-ocsp'
import { checkout, manage, verifyPlayProduct, verifySubscription } from '../src/billing.js'
import { notRevoked } from '../src/ocsp.js'

const tools = createRequire(createRequire(import.meta.url).resolve('wrangler/package.json'))
const { Miniflare, convertV4MiniflareOptions } = tools('miniflare')
const { build } = tools('esbuild')

const account = '12345678-abcd-40e1-9d7a-123456789012'
const other = '12345678-abcd-40e1-9d7a-123456789013'
const expiry = Math.floor(Date.now() / 1000) * 1000 + 3600000
const json = value => Response.json(value)
const stripe = {
  STRIPE_SECRET_KEY: 'sk_test_fixture', STRIPE_MONTH_PRICE: 'price_M', STRIPE_YEAR_PRICE: 'price_Y',
  STRIPE_RETURN_URL: 'https://sync.example/thanks'
}
const session = { id: 'cs_test_1', livemode: false, client_reference_id: account,
  metadata: { sanukite_account: account }, mode: 'subscription', status: 'complete', subscription: 'sub_X' }
const subscription = { id: 'sub_X', livemode: false, metadata: session.metadata, customer: 'cus_1', status: 'active',
  latest_invoice: { id: 'in_1', status: 'paid', amount_paid: 390 },
  items: { data: [{ current_period_end: expiry / 1000, quantity: 1, price: { id: 'price_M' } }] } }

function intercept(t, mock) {
  const calls = []
  t.mock.method(globalThis, 'fetch', async (url, init) => {
    const u = new URL(url)
    calls.push(u)
    assert.equal(init.redirect, 'manual')
    // Apple's certificates publish the OCSP responder as plain HTTP. Everything else stays on HTTPS.
    assert.equal(u.protocol, u.host === 'ocsp.apple.com' ? 'http:' : 'https:')
    return mock(u, init)
  })
  return calls
}

test('missing credentials, unsupported period and invalid receipt rejected before network', async t => {
  const calls = intercept(t, () => assert.fail('no request expected'))
  await assert.rejects(checkout(stripe, account, 'weekly'))
  await assert.rejects(verifySubscription({}, account, { source: 'apple', reference: '123' }))
  await assert.rejects(verifySubscription(stripe, account, { source: 'stripe', reference: 'sub_X?override' }))
  await assert.rejects(verifyPlayProduct({}, { package: 'other', token: 't', product: 'sanukite_remove_ads' }))
  assert.equal(calls.length, 0)
})

test('hosted checkout sends only the selected catalog price and server account binding', async t => {
  const calls = intercept(t, (url, init) => {
    assert.equal(url.href, 'https://api.stripe.com/v1/checkout/sessions')
    assert.equal(init.body.get('line_items[0][price]'), 'price_Y')
    assert.equal(init.body.get('client_reference_id'), account)
    assert.equal(init.body.get('subscription_data[metadata][sanukite_account]'), account)
    assert.ok(init.headers['Idempotency-Key'])
    return json({ ...session, url: 'https://checkout.stripe.com/c/pay/cs_test_1' })
  })
  assert.deepEqual(await checkout(stripe, account, 'year'), {
    reference: session.id, url: 'https://checkout.stripe.com/c/pay/cs_test_1'
  })
  assert.equal(calls.length, 1)
})

test('Stripe resolves reusable references, denies refunds and other accounts, restricts portal customer', async t => {
  let refunded = false
  intercept(t, (url, init) => {
    assert.equal(url.host, 'api.stripe.com')
    switch (url.pathname) {
      case '/v1/checkout/sessions/cs_test_1': return json(session)
      case '/v1/subscriptions/sub_X': return json(subscription)
      case '/v1/invoice_payments':
        assert.equal(url.searchParams.get('invoice'), 'in_1')
        return json({ data: [{ invoice: 'in_1', status: 'paid',
          payment: { payment_intent: { latest_charge: { paid: true, livemode: false, refunded, disputed: false } } }
        }] })
      case '/v1/billing_portal/sessions':
        assert.equal(init.body.get('customer'), 'cus_1')
        return json({ url: 'https://billing.stripe.com/p/session/unique' })
      default: assert.fail('unknown provider endpoint')
    }
  })
  const sub = await verifySubscription(stripe, account, { source: 'stripe', reference: session.id })
  assert.deepEqual(sub, { source: 'stripe', reference: 'sub_X', active: true, expires: expiry })
  assert.equal((await verifySubscription(stripe, account, sub)).active, true)
  await assert.rejects(verifySubscription(stripe, other, sub))
  await assert.rejects(manage(stripe, other, sub.reference))
  assert.equal((await manage(stripe, account, sub.reference)).url, 'https://billing.stripe.com/p/session/unique')
  refunded = true
  assert.equal((await verifySubscription(stripe, account, sub)).active, false)
})

test('Play validates signed service assertion, app product, pending status, account, cancellation and acknowledgement', async t => {
  const key = await generateKeyPair('RS256', { extractable: true })
  const env = {
    PLAY_SERVICE_ACCOUNT_JSON: JSON.stringify({ type: 'service_account', client_email: 'test@example.invalid',
      private_key: await exportPKCS8(key.privateKey) }), PLAY_SYNC_PRODUCTS: 'sync_year,sync_month'
  }
  let state = 'PENDING'
  let subscriptionState = 'SUBSCRIPTION_STATE_CANCELED'
  let acknowledged = 0
  intercept(t, async (url, init) => {
    if (url.hostname === 'oauth2.googleapis.com') {
      const result = await jwtVerify(init.body.get('assertion'), key.publicKey, {
        issuer: 'test@example.invalid', audience: 'https://oauth2.googleapis.com/token'
      })
      assert.equal(result.payload.scope, 'https://www.googleapis.com/auth/androidpublisher')
      return json({ access_token: 'test' })
    }
    assert.equal(url.hostname, 'androidpublisher.googleapis.com')
    assert.equal(init.headers.Authorization, 'Bearer test')
    assert.match(url.pathname, /applications\/app\.sanukite\/purchases\//)
    if (url.pathname.endsWith('/productsv2/tokens/test')) {
      return json({ purchaseStateContext: { purchaseState: state }, productLineItem: [{ productId: 'sanukite_remove_ads' }] })
    }
    if (url.pathname.endsWith('/subscriptionsv2/tokens/test')) {
      return json({
        externalAccountIdentifiers: { obfuscatedExternalAccountId: account }, subscriptionState,
        acknowledgementState: 'ACKNOWLEDGEMENT_STATE_PENDING',
        lineItems: [{ productId: 'sync_month', expiryTime: new Date(expiry).toISOString() }]
      })
    }
    assert.ok(url.pathname.endsWith('/subscriptions/sync_month/tokens/test:acknowledge'))
    acknowledged++
    return new Response(null, { status: 204 })
  })
  const product = { package: 'app.sanukite', token: 'test', product: 'sanukite_remove_ads' }
  assert.equal((await verifyPlayProduct(env, product)).purchased, false)
  state = 'PURCHASED'
  assert.equal((await verifyPlayProduct(env, product)).purchased, true)
  const body = { source: 'play', reference: 'test' }
  await assert.rejects(verifySubscription(env, other, body))
  assert.deepEqual(await verifySubscription(env, account, body), { ...body, expires: expiry, active: true })
  subscriptionState = 'SUBSCRIPTION_STATE_ON_HOLD'
  assert.equal((await verifySubscription(env, account, body)).active, false)
  assert.equal(acknowledged, 1)
})

// Short-lived local fixture certificates. No external root, receipt or private key is stored.
const gitOpenSSL = 'C:/Program Files/Git/usr/bin/openssl.exe'
const openssl = existsSync(gitOpenSSL) ? gitOpenSSL : 'openssl'
const authority = 'basicConstraints=critical,CA:TRUE\nkeyUsage=critical,keyCertSign'
const signing = 'basicConstraints=critical,CA:FALSE\nkeyUsage=critical,digitalSignature'
const delegated = signing + '\nextendedKeyUsage=OCSPSigning'
const access = location => '\nauthorityInfoAccess=' + location
function appleChain(t) {
  const cwd = mkdtempSync(join(tmpdir(), 'sanukite-certs-'))
  t.after(() => {
    for (const file of readdirSync(cwd)) unlinkSync(join(cwd, file))
    rmdirSync(cwd)
  })
  const run = (...args) => execFileSync(openssl, args, { cwd, stdio: 'pipe' })
  const read = path => readFileSync(join(cwd, path), 'utf8')
  const cert = name => new X509Certificate(read(name + '.crt'))
  const issued = {}
  // A certificate issued from another one's request shares its subject and key.
  const issue = (name, parent, extensions, { request = name, type = 'P-256' } = {}) => {
    writeFileSync(join(cwd, name + '.cfg'), extensions)
    if (request === name) {
      run('genpkey', ...(type === 'RSA' ? ['-algorithm', 'RSA', '-pkeyopt', 'rsa_keygen_bits:2048']
        : ['-algorithm', 'EC', '-pkeyopt', 'ec_paramgen_curve:' + type]), '-out', name + '.key')
      run('req', '-new', '-key', name + '.key', '-subj', '/CN=Local test ' + name, '-out', name + '.csr')
    }
    run('x509', '-req', '-in', request + '.csr', '-days', '1', '-out', name + '.crt',
      '-extfile', name + '.cfg', ...(parent
        ? ['-CA', parent + '.crt', '-CAkey', parent + '.key', '-CAcreateserial']
        : ['-signkey', name + '.key']))
    issued[name] = { parent, key: request + '.key' }
  }
  // Key sizes and responder locations follow Apple's chain. The path names the certificate asked about.
  issue('root', null, authority, { type: 'P-384' })
  issue('issuer', 'root', authority + '\n1.2.840.113635.100.6.2.1=DER:05:00' +
    access('OCSP;URI:http://ocsp.apple.com/issuer'), { type: 'P-384' })
  issue('leaf', 'issuer', signing + '\n1.2.840.113635.100.6.11.1=DER:05:00' +
    access('caIssuers;URI:http://certs.apple.com/issuer.der,OCSP;URI:http://ocsp.apple.com/leaf'))
  for (const ca of ['root', 'issuer']) issue(ca + '-ocsp', ca, delegated)
  const revoked = new Set()
  const unknown = new Set()
  const index = ca => Object.keys(issued).filter(name => issued[name].parent === ca && !unknown.has(name))
    .map(name => [revoked.has(name) ? 'R' : 'V', '99991231235959Z', revoked.has(name) ? '250101000000Z' : '',
      cert(name).serialNumber, 'unknown', '/CN=' + name].join('\t') + '\n').join('')
  const request = (...names) => {
    run('ocsp', '-issuer', issued[names[0]].parent + '.crt', '-sha256',
      ...names.flatMap(name => ['-cert', name + '.crt']), '-no_nonce', '-reqout', 'request.der')
    return readFileSync(join(cwd, 'request.der'))
  }
  // OpenSSL answers as the responder of the certificates' CA, by default the way Apple's does:
  // signed by a delegated certificate that is identified by its key hash.
  const answer = (names, { signer, args = ['-resp_key_id', '-ndays', '1'] } = {}) => {
    names = [names].flat()
    const ca = issued[names[0]].parent
    signer ??= ca + '-ocsp'
    request(...names)
    writeFileSync(join(cwd, 'index.txt'), index(ca))
    run('ocsp', '-index', 'index.txt', '-CA', ca + '.crt', '-rsigner', signer + '.crt', '-rkey', issued[signer].key,
      '-reqin', 'request.der', '-respout', 'response.der', ...args)
    return readFileSync(join(cwd, 'response.der'))
  }
  return {
    chain: ['leaf','issuer','root'].map(name => cert(name).raw.toString('base64')),
    secret: read('leaf.key'), root: read('root.crt'), cert, issue, revoked, unknown, request, answer,
    key: name => read(issued[name].key),
    answers: () => ({ '/leaf': answer('leaf'), '/issuer': answer('issuer') })
  }
}

async function appleStatus({ chain, secret, root }) {
  const env = {
    APPLE_BUNDLE_ID: 'app.sanukite', APPLE_ROOT_PEM: root, APPLE_KEY_ID: 'test',
    APPLE_PRIVATE_KEY: secret, APPLE_ISSUER_ID: 'local', APPLE_SYNC_PRODUCTS: 'sync_year',
    APPLE_ENVIRONMENT: 'Sandbox'
  }
  const key = await importPKCS8(secret, 'ES256')
  const sign = body => new SignJWT({ ...body, environment: 'Sandbox', originalTransactionId: '123', signedDate: Date.now() })
    .setProtectedHeader({ alg: 'ES256', x5c: chain }).sign(key)
  const signedTransactionInfo = await sign({ transactionId: '234', bundleId: 'app.sanukite',
    productId: 'sync_year', appAccountToken: account, expiresDate: Date.now() - 5000 })
  const signedRenewalInfo = await sign({ gracePeriodExpiresDate: expiry })
  const item = { originalTransactionId: '123', status: 4, signedTransactionInfo, signedRenewalInfo }
  const statuses = { bundleId: 'app.sanukite', environment: 'Sandbox', data: [{ lastTransactions: [item] }] }
  return { env, item, statuses }
}
const responder = url => url.origin === 'http://ocsp.apple.com'

test('Apple status requires a trusted chain, product, account and live grace period', async t => {
  const chain = appleChain(t)
  const { env, item, statuses } = await appleStatus(chain)
  const answers = chain.answers()
  const calls = intercept(t, url => {
    if (responder(url)) return new Response(answers[url.pathname])
    assert.equal(url.hostname, 'api.storekit-sandbox.apple.com')
    return json(statuses)
  })
  const body = { source: 'apple', reference: '234' }
  const sub = await verifySubscription(env, account, body)
  assert.deepEqual(sub, { source: 'apple', reference: '123', active: true, expires: expiry })
  await assert.rejects(verifySubscription(env, other, sub))
  await assert.rejects(verifySubscription({ ...env, APPLE_SYNC_PRODUCTS: 'another' }, account, sub))
  item.status = 5
  assert.equal((await verifySubscription(env, account, sub)).active, false)
  item.signedTransactionInfo = item.signedTransactionInfo.slice(0, -10) + 'invalid'
  await assert.rejects(verifySubscription(env, account, sub))
  // Both certificates were asked about once; every later verification reused the answers.
  assert.deepEqual(calls.filter(responder).map(url => url.pathname).sort(), ['/issuer', '/leaf'])
})

test('Apple status is refused while the responder is unreachable or a chain certificate is revoked', async t => {
  let answers, statuses
  intercept(t, url => {
    if (!responder(url)) return json(statuses)
    if (!answers) throw new TypeError('fetch failed')
    return new Response(answers[url.pathname])
  })
  const body = { source: 'apple', reference: '234' }
  for (const name of ['leaf', 'issuer']) {
    const chain = appleChain(t)
    const { env, statuses: served } = await appleStatus(chain)
    statuses = served
    answers = null
    await assert.rejects(verifySubscription(env, account, body), { message: 'Billing verification failed' })
    chain.revoked.add(name)
    answers = chain.answers()
    await assert.rejects(verifySubscription(env, account, body), { message: 'Billing verification failed' })
    chain.revoked.delete(name)
    answers = chain.answers()
    assert.equal((await verifySubscription(env, account, body)).active, true)
  }
})

test('OCSP accepts only a fresh, correctly signed good answer about the requested certificate', async t => {
  const chain = appleChain(t)
  for (const name of ['spare', 'twin']) {
    chain.issue(name, 'issuer', signing + access('OCSP;URI:http://ocsp.apple.com/' + name), { request: 'leaf' })
  }
  chain.issue('plain', 'issuer', signing, { request: 'issuer-ocsp' })
  const [leaf, issuer, root, spare, twin] = ['leaf', 'issuer', 'root', 'spare', 'twin'].map(chain.cert)
  const now = Date.now
  let ahead = 0
  t.mock.method(Date, 'now', () => now() + ahead)
  let reply, sent
  const calls = intercept(t, (url, init) => {
    sent = { url, ...init }
    return reply()
  })
  const ask = (respond, cert = leaf, ca = issuer) => {
    reply = respond
    return notRevoked(cert, ca)
  }
  const serve = der => () => new Response(der)
  const direct = { signer: 'issuer', args: ['-resp_no_certs', '-ndays', '1'] }
  const good = chain.answer('leaf')

  // No answer, or none that can be read. Reading stops soon after the size limit.
  let pulled = 0
  const oversized = new ReadableStream({
    pull(controller) {
      if ((pulled += 4096) > 262144) return controller.close()
      controller.enqueue(new Uint8Array(4096))
    }
  })
  for (const respond of [
    () => { throw new TypeError('fetch failed') },
    () => { throw new DOMException('The operation timed out', 'TimeoutError') },
    () => new Response(good, { status: 500 }),
    () => new Response(good, { status: 302, headers: { Location: 'http://ocsp.apple.com/leaf' } }),
    () => new Response(oversized),
    serve(good.subarray(0, -1)),
    serve(Buffer.from('30030a0103', 'hex'))
  ]) assert.equal(await ask(respond), false)
  assert.ok(pulled < 65536)

  // A signed answer that is not `good`, or is about another certificate.
  chain.revoked.add('leaf')
  assert.equal(await ask(serve(chain.answer('leaf'))), false)
  chain.revoked.delete('leaf')
  chain.unknown.add('leaf')
  assert.equal(await ask(serve(chain.answer('leaf'))), false)
  chain.unknown.delete('leaf')
  assert.equal(await ask(serve(chain.answer('spare'))), false)

  // Signers the issuing CA did not authorize: no OCSP signing purpose, another CA's responder,
  // and a delegate whose certificate is missing from the response.
  assert.equal(await ask(serve(chain.answer('leaf', { signer: 'plain' }))), false)
  assert.equal(await ask(serve(chain.answer('leaf', { signer: 'root-ocsp' }))), false)
  const bare = ['-resp_key_id', '-resp_no_certs', '-ndays', '1']
  assert.equal(await ask(serve(chain.answer('leaf', { args: bare }))), false)

  // One fault placed in an otherwise valid answer, which is then signed again.
  const edited = (edit, { base = chain.answer('twin', direct), signer = 'issuer', hash = 'sha256' } = {}) => {
    const outer = AsnConvert.parse(base, OCSPResponse)
    const basic = AsnConvert.parse(outer.responseBytes.response, BasicOCSPResponse)
    edit(basic.tbsResponseData.responses[0], basic, outer)
    const data = Buffer.from(AsnConvert.serialize(basic.tbsResponseData))
    basic.signature = new Uint8Array(signData(hash, data, chain.key(signer))).buffer
    outer.responseBytes.response = new OctetString(AsnConvert.serialize(basic))
    return Buffer.from(AsnConvert.serialize(outer))
  }
  const flip = buffer => { new Uint8Array(buffer)[buffer.byteLength - 1] ^= 1 }
  const algorithm = id => (single, basic) => { basic.signatureAlgorithm.algorithm = id }
  for (const edit of [
    ({ certID }) => flip(certID.issuerNameHash.buffer),
    ({ certID }) => flip(certID.issuerKeyHash.buffer),
    ({ certID }) => flip(certID.serialNumber),
    ({ certID }) => { certID.hashAlgorithm.algorithm = '1.3.14.3.2.26' },
    (single, basic) => basic.tbsResponseData.responses.push(single),
    (single, basic, outer) => { outer.responseStatus = 2 },
    (single, basic, outer) => { outer.responseBytes.responseType = '1.3.6.1.5.5.7.48.1.4' },
    algorithm('1.2.840.113549.1.1.11')
  ]) assert.equal(await ask(serve(edited(edit)), twin), false)
  assert.equal(await ask(serve(edited(algorithm('1.2.840.10045.4.1'), { hash: 'sha1' })), twin), false)

  // Every other supported signature: an ECDSA or RSA delegate with SHA-256, SHA-384 or SHA-512,
  // this time identified by its name.
  chain.issue('issuer-p384', 'issuer', delegated, { type: 'P-384' })
  chain.issue('issuer-rsa', 'issuer', delegated, { type: 'RSA' })
  const variants = [['issuer-p384', 'sha384'], ['issuer-p384', 'sha512'], ['issuer-rsa', 'sha256'],
    ['issuer-rsa', 'sha384'], ['issuer-rsa', 'sha512']]
  for (const [number, [signer, digest]] of variants.entries()) {
    const name = 'variant' + number
    chain.issue(name, 'issuer', signing + access('OCSP;URI:http://ocsp.apple.com/' + name), { request: 'leaf' })
    const der = chain.answer(name, { signer, args: ['-rmd', digest, '-ndays', '1'] })
    assert.equal(await ask(serve(der), chain.cert(name)), true)
  }

  // Outside its validity: no nextUpdate, thisUpdate still ahead, nextUpdate passed.
  assert.equal(await ask(serve(chain.answer('leaf', { args: ['-resp_key_id'] }))), false)
  ahead = -120000
  assert.equal(await ask(serve(chain.answer('leaf', direct))), false)
  const brief = chain.answer('leaf', { args: ['-resp_key_id', '-nmin', '5'] })
  ahead = 370000
  assert.equal(await ask(serve(brief)), false)

  // Half an hour back the delegate is not valid yet, while an answer the CA signed itself is accepted.
  const early = single => { single.thisUpdate = new Date(now() - 3600000) }
  ahead = -1800000
  assert.equal(await ask(serve(edited(early, { base: good, signer: 'issuer-ocsp' }))), false)
  assert.equal(await ask(serve(edited(early)), twin), true)

  // Two days on the delegate has expired. The CA's own signature still counts, unless altered.
  ahead = 2 * 86400000
  assert.equal(await ask(serve(chain.answer('spare', { args: ['-resp_key_id', '-ndays', '3'] })), spare), false)
  const lasting = chain.answer('spare', { signer: 'issuer', args: ['-resp_key_id', '-resp_no_certs', '-ndays', '3'] })
  const altered = Buffer.from(lasting)
  altered[altered.length - 1] ^= 1
  assert.equal(await ask(serve(altered), spare), false)
  assert.equal(await ask(serve(lasting), spare), true)

  // A good answer is reused until its nextUpdate.
  ahead = 0
  const short = chain.answer('issuer', { signer: 'root', args: ['-nmin', '5'] })
  assert.equal(await ask(serve(short), issuer, root), true)
  let asked = calls.length
  ahead = 240000
  assert.equal(await ask(serve(short), issuer, root), true)
  assert.equal(calls.length, asked)
  ahead = 305000
  assert.equal(await ask(serve(short), issuer, root), true)
  assert.equal(calls.length, asked + 1)

  // The request is the one OpenSSL builds, sent the way RFC 6960 describes.
  ahead = 0
  assert.equal(await ask(serve(good)), true)
  assert.equal(sent.url.href, 'http://ocsp.apple.com/leaf')
  assert.equal(sent.method, 'POST')
  assert.deepEqual(sent.headers, { 'Content-Type': 'application/ocsp-request' })
  assert.ok(sent.signal instanceof AbortSignal)
  assert.deepEqual(Buffer.from(sent.body), chain.request('leaf'))

  // And for an hour at most, after which a revocation is noticed.
  chain.revoked.add('leaf')
  const revoked = chain.answer('leaf')
  asked = calls.length
  ahead = 3540000
  assert.equal(await ask(serve(revoked)), true)
  assert.equal(calls.length, asked)
  ahead = 3660000
  assert.equal(await ask(serve(revoked)), false)
  assert.equal(calls.length, asked + 1)
})

test('OCSP contacts only the responder origin Apple publishes and keeps few answers', async t => {
  const chain = appleChain(t)
  const issuer = chain.cert('issuer')
  const others = [...Array(8).keys()].map(number => 'other' + number)
  for (const name of others) {
    chain.issue(name, 'issuer', signing + access('OCSP;URI:http://ocsp.apple.com/' + name), { request: 'leaf' })
  }
  const good = chain.answer(['leaf', ...others])
  const calls = intercept(t, () => new Response(good))
  const locations = [
    'OCSP;URI:http://ocsp.apple.com.example/leaf', 'OCSP;URI:http://ocsp.apple.com@internal.example/leaf',
    'OCSP;URI:http://user@ocsp.apple.com/leaf', 'OCSP;URI:http://ocsp.apple.com:8080/leaf',
    'OCSP;URI:https://ocsp.apple.com/leaf', 'OCSP;URI:http://169.254.169.254/leaf',
    'caIssuers;URI:http://ocsp.apple.com/leaf'
  ]
  for (const [number, extensions] of [signing, ...locations.map(location => signing + access(location))].entries()) {
    chain.issue('stray' + number, 'issuer', extensions, { request: 'leaf' })
    assert.equal(await notRevoked(chain.cert('stray' + number), issuer), false)
  }
  assert.equal(calls.length, 0)
  // Eight later answers push the first one out, so only that certificate is asked about again.
  for (const name of ['leaf', ...others, 'other7', 'leaf']) {
    assert.equal(await notRevoked(chain.cert(name), issuer), true)
  }
  assert.deepEqual(calls.map(url => url.pathname.slice(1)), ['leaf', ...others, 'leaf'])
})

// The Worker runtime brings its own node:crypto, so the same verification also runs inside workerd.
test('workerd verifies an Apple chain and the OCSP status of its certificates', async t => {
  const chain = appleChain(t)
  const { env, statuses } = await appleStatus(chain)
  // The leaf's answer is signed like Apple's (P-384 key, SHA-384) and the intermediate's with RSA.
  // The delegates' own certificates carry ECDSA SHA-256 signatures.
  chain.issue('issuer-p384', 'issuer', delegated, { type: 'P-384' })
  chain.issue('root-rsa', 'root', delegated, { type: 'RSA' })
  const signedAnswers = () => ({
    '/leaf': chain.answer('leaf', { signer: 'issuer-p384', args: ['-resp_key_id', '-rmd', 'sha384', '-ndays', '1'] }),
    '/issuer': chain.answer('issuer', { signer: 'root-rsa' })
  })
  let answers
  const bundle = await build({
    stdin: { resolveDir: fileURLToPath(new URL('../src/', import.meta.url)),
      contents: [
        "import { verifySubscription } from './billing.js'",
        "export default {",
        "  async fetch(request, env) {",
        "    try { return Response.json(await verifySubscription(env, env.ACCOUNT, await request.json())) }",
        "    catch (error) { return Response.json({ error: error.message }, { status: 422 }) }",
        "  }",
        "}"
      ].join('\n')
    }, bundle: true, platform: 'browser', format: 'esm', external: ['node:*'], write: false
  })
  const worker = new Miniflare(convertV4MiniflareOptions({
    name: 'test-billing', modules: true, script: bundle.outputFiles[0].text,
    compatibilityDate: '2026-10-01', compatibilityFlags: ['nodejs_compat'], bindings: { ...env, ACCOUNT: account },
    outboundService: async request => {
      const url = new URL(request.url)
      if (!responder(url)) return json(statuses)
      assert.equal(request.headers.get('content-type'), 'application/ocsp-request')
      assert.deepEqual(Buffer.from(await request.arrayBuffer()), chain.request(url.pathname.slice(1)))
      return new Response(answers[url.pathname])
    }
  }))
  t.after(() => worker.dispose())
  const verify = async () => {
    const response = await worker.dispatchFetch('https://sync.example/', {
      method: 'POST', body: JSON.stringify({ source: 'apple', reference: '234' })
    })
    return response.json()
  }
  chain.revoked.add('leaf')
  answers = signedAnswers()
  assert.deepEqual(await verify(), { error: 'Billing verification failed' })
  chain.revoked.delete('leaf')
  answers = signedAnswers()
  assert.deepEqual(await verify(), { source: 'apple', reference: '123', active: true, expires: expiry })
})
