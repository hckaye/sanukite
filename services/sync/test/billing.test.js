import { test } from 'node:test'
import assert from 'node:assert/strict'
import { exportPKCS8, generateKeyPair, importPKCS8, SignJWT, jwtVerify } from 'jose'
import { X509Certificate } from 'node:crypto'
import { execFileSync } from 'node:child_process'
import { existsSync, mkdtempSync, readFileSync, readdirSync, rmdirSync, unlinkSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { checkout, manage, verifyPlayProduct, verifySubscription } from '../src/billing.js'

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
    assert.equal(u.protocol, 'https:')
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
function appleChain(t) {
  const cwd = mkdtempSync(join(tmpdir(), 'sanukite-certs-'))
  t.after(() => {
    for (const file of readdirSync(cwd)) unlinkSync(join(cwd, file))
    rmdirSync(cwd)
  })
  const run = (...args) => execFileSync(openssl, args, { cwd, stdio: 'pipe' })
  const read = path => readFileSync(join(cwd, path), 'utf8')
  const extensions = {
    root: 'basicConstraints=critical,CA:TRUE\nkeyUsage=critical,keyCertSign',
    issuer: 'basicConstraints=critical,CA:TRUE\nkeyUsage=critical,keyCertSign\n1.2.840.113635.100.6.2.1=DER:05:00',
    leaf: 'basicConstraints=critical,CA:FALSE\nkeyUsage=critical,digitalSignature\n1.2.840.113635.100.6.11.1=DER:05:00'
  }
  let parent = null
  for (const [name, text] of Object.entries(extensions)) {
    writeFileSync(join(cwd, name + '.cfg'), text)
    run('genpkey', '-algorithm', 'EC', '-pkeyopt', 'ec_paramgen_curve:P-256', '-out', name + '.key')
    run('req', '-new', '-key', name + '.key', '-subj', '/CN=Local test ' + name, '-out', name + '.csr')
    run('x509', '-req', '-in', name + '.csr', '-days', '1', '-out', name + '.crt',
      '-extfile', name + '.cfg', ...(parent
        ? ['-CA', parent + '.crt', '-CAkey', parent + '.key', '-CAcreateserial']
        : ['-signkey', name + '.key']))
    parent = name
  }
  return {
    chain: ['leaf','issuer','root'].map(name => new X509Certificate(read(name + '.crt')).raw.toString('base64')),
    secret: read('leaf.key'), root: read('root.crt')
  }
}

test('Apple status requires a trusted chain, product, account and live grace period', async t => {
  const { chain, secret, root } = appleChain(t)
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
  intercept(t, url => {
    assert.equal(url.hostname, 'api.storekit-sandbox.apple.com')
    return json({ bundleId: 'app.sanukite', environment: 'Sandbox', data: [{ lastTransactions: [item] }] })
  })
  const body = { source: 'apple', reference: '234' }
  const sub = await verifySubscription(env, account, body)
  assert.deepEqual(sub, { source: 'apple', reference: '123', active: true, expires: expiry })
  await assert.rejects(verifySubscription(env, other, sub))
  await assert.rejects(verifySubscription({ ...env, APPLE_SYNC_PRODUCTS: 'another' }, account, sub))
  item.status = 5
  assert.equal((await verifySubscription(env, account, sub)).active, false)
  item.signedTransactionInfo = signedTransactionInfo.slice(0, -10) + 'invalid'
  await assert.rejects(verifySubscription(env, account, sub))
})
