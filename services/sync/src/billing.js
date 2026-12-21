// The client supplies an opaque store reference, never an expiry, price or entitlement.
// Provider errors are intentionally generic: URLs and upstream responses contain secrets.
import { X509Certificate } from 'node:crypto'
import { Buffer } from 'node:buffer'
import { AsnParser } from '@peculiar/asn1-schema'
import { Certificate } from '@peculiar/asn1-x509'
import { SignJWT, compactVerify, decodeProtectedHeader, importPKCS8, importX509 } from 'jose'
import { notRevoked } from './ocsp.js'

const packageId = 'app.sanukite'
const removeAds = 'sanukite_remove_ads'
const playBase = 'https://androidpublisher.googleapis.com/androidpublisher/v3/applications/' + packageId + '/purchases/'
const googleOAuth = 'https://oauth2.googleapis.com/token'
const stripeBase = 'https://api.stripe.com/v1/'
const stripeVersion = '2026-12-16.endive'
const accountPattern = /^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/i

function requireValid(value) {
  if (!value) throw new Error('Billing verification failed')
}

function setting(env, name) {
  const value = env[name]
  if (typeof value !== 'string' || !value.trim()) throw new Error('Billing is not configured')
  return value.trim()
}

function allowedProducts(env, name) {
  const ids = setting(env, name).split(',').map(id => id.trim())
  requireValid(ids.every(id => /^[a-zA-Z0-9._-]+$/.test(id) && id !== removeAds))
  return new Set(ids)
}

function validReference(value) {
  requireValid(typeof value === 'string' && value.length > 0 && value.length <= 4096 &&
    !/[\x00-\x20\x7f]/.test(value) && value !== '.' && value !== '..')
  return encodeURIComponent(value)
}

function positiveTime(milliseconds) {
  requireValid(Number.isSafeInteger(milliseconds) && milliseconds > 0)
  return milliseconds
}

function entitlement(source, reference, expires, paid) {
  return { source, reference, expires, active: Boolean(paid && expires > Date.now()) }
}

async function request(url, init, empty = false) {
  try {
    const res = await fetch(url, { ...init, redirect: 'manual', signal: AbortSignal.timeout(12000) })
    if (!res.ok) throw new Error()
    if (empty || res.status === 204) return {}
    return await res.json()
  } catch {
    throw new Error('Billing provider unavailable or purchase not found')
  }
}

async function googleAssertion(env) {
  let service
  try { service = JSON.parse(setting(env, 'PLAY_SERVICE_ACCOUNT_JSON')) }
  catch { throw new Error('Google Play is not configured') }
  requireValid(service.type === 'service_account' && service.client_email && service.private_key)
  const key = await importPKCS8(service.private_key, 'RS256')
  return new SignJWT({ scope: 'https://www.googleapis.com/auth/androidpublisher' })
    .setProtectedHeader({ alg: 'RS256', typ: 'JWT', kid: service.private_key_id })
    .setIssuer(service.client_email).setAudience(googleOAuth).setIssuedAt().setExpirationTime('5m').sign(key)
}

async function googleToken(env) {
  const assertion = await googleAssertion(env)
  const token = await request(googleOAuth, {
    method: 'POST',
    body: new URLSearchParams({ grant_type: 'urn:ietf:params:oauth:grant-type:jwt-bearer', assertion })
  })
  requireValid(typeof token.access_token === 'string' && token.access_token.length > 0)
  return { Authorization: 'Bearer ' + token.access_token }
}

export async function verifyPlayProduct(env, body) {
  requireValid(body?.package === packageId && body.product === removeAds)
  const token = validReference(body.token)
  const value = await request(playBase + 'productsv2/tokens/' + token, { headers: await googleToken(env) })
  const item = value.productLineItem?.find(item => item.productId === removeAds)
  const offer = item?.productOfferDetails
  // Android acknowledges this non-consumable after receiving a successful verification.
  const purchased = value.purchaseStateContext?.purchaseState === 'PURCHASED' &&
    (!value.testPurchaseContext || env.PLAY_ALLOW_TEST === 'true') &&
    !!item && offer?.refundableQuantity !== 0 && offer?.consumptionState !== 'CONSUMPTION_STATE_CONSUMED'
  return { purchased, product: removeAds }
}

async function play(env, account, reference) {
  const products = allowedProducts(env, 'PLAY_SYNC_PRODUCTS')
  const token = validReference(reference)
  const headers = await googleToken(env)
  const value = await request(playBase + 'subscriptionsv2/tokens/' + token, { headers })
  requireValid(value.externalAccountIdentifiers?.obfuscatedExternalAccountId === account)
  requireValid(!value.testPurchase || env.PLAY_ALLOW_TEST === 'true')
  const matching = value.lineItems?.filter(item => products.has(item.productId))
  requireValid(matching?.length)
  const latest = matching.reduce((a, b) => Date.parse(a.expiryTime) > Date.parse(b.expiryTime) ? a : b)
  const expires = positiveTime(Date.parse(latest.expiryTime))
  const paid = ['SUBSCRIPTION_STATE_ACTIVE', 'SUBSCRIPTION_STATE_IN_GRACE_PERIOD',
    'SUBSCRIPTION_STATE_CANCELED'].includes(value.subscriptionState)
  const result = entitlement('play', reference, expires, paid)
  if (result.active && value.acknowledgementState === 'ACKNOWLEDGEMENT_STATE_PENDING') {
    const id = encodeURIComponent(latest.productId)
    await request(playBase + 'subscriptions/' + id + '/tokens/' + token + ':acknowledge', {
      method: 'POST', headers: { ...headers, 'Content-Type': 'application/json' }, body: '{}'
    }, true)
  }
  return result
}

async function appleToken(env, bundle) {
  const key = await importPKCS8(setting(env, 'APPLE_PRIVATE_KEY').replace(/\\n/g, '\n'), 'ES256')
  return new SignJWT({ bid: bundle })
    .setProtectedHeader({ alg: 'ES256', kid: setting(env, 'APPLE_KEY_ID'), typ: 'JWT' })
    .setIssuer(setting(env, 'APPLE_ISSUER_ID')).setAudience('appstoreconnect-v1')
    .setIssuedAt().setExpirationTime('5m').sign(key)
}

function hasExtension(cert, id) {
  const parsed = AsnParser.parse(cert.raw, Certificate)
  return parsed.tbsCertificate.extensions?.some(ext => ext.extnID === id)
}

async function appleSignedData(root, jws) {
  const { alg, x5c } = decodeProtectedHeader(jws)
  requireValid(alg === 'ES256' && Array.isArray(x5c) && x5c.length === 3)
  const [leaf, issuer, suppliedRoot] = x5c.map(value => new X509Certificate(Buffer.from(value, 'base64')))
  requireValid(root.raw.equals(suppliedRoot.raw) && root.ca && issuer.ca && !leaf.ca)
  requireValid(issuer.issuer === root.subject && issuer.verify(root.publicKey))
  requireValid(leaf.issuer === issuer.subject && leaf.verify(issuer.publicKey))
  requireValid(hasExtension(leaf, '1.2.840.113635.100.6.11.1') && hasExtension(issuer, '1.2.840.113635.100.6.2.1'))
  const key = await importX509(leaf.toString(), 'ES256')
  const { payload } = await compactVerify(jws, key, { algorithms: ['ES256'] })
  const verified = JSON.parse(new TextDecoder().decode(payload))
  const signed = positiveTime(verified.signedDate)
  requireValid(signed <= Date.now() + 300000)
  for (const cert of [leaf, issuer, root]) {
    requireValid(Date.parse(cert.validFrom) <= signed && signed <= Date.parse(cert.validTo))
  }
  // Asked last, so only a chain that passed every local check reaches the responder.
  requireValid((await Promise.all([notRevoked(leaf, issuer), notRevoked(issuer, root)])).every(Boolean))
  return verified
}

async function appleContext(env) {
  const products = allowedProducts(env, 'APPLE_SYNC_PRODUCTS')
  const environment = setting(env, 'APPLE_ENVIRONMENT')
  requireValid(environment === 'Production' || environment === 'Sandbox')
  if (environment === 'Production') setting(env, 'APPLE_APP_ID')
  const bundle = setting(env, 'APPLE_BUNDLE_ID')
  const root = new X509Certificate(setting(env, 'APPLE_ROOT_PEM').replace(/\\n/g, '\n'))
  requireValid(root.ca && Date.parse(root.validFrom) <= Date.now() && Date.now() < Date.parse(root.validTo))
  const host = environment === 'Production' ? 'api.storekit.apple.com' : 'api.storekit-sandbox.apple.com'
  const token = await appleToken(env, bundle)
  return {products, environment, bundle, root, host, token}
}

// Fail before launching the store if local verification settings are absent.
export async function mobileReady(env,source) {
  if (source === 'play') {
    allowedProducts(env,'PLAY_SYNC_PRODUCTS')
    await googleAssertion(env)
  } else {
    requireValid(source === 'apple')
    await appleContext(env)
  }
}

async function apple(env, account, reference) {
  requireValid(typeof reference === 'string' && /^[0-9]{1,64}$/.test(reference))
  const {products, environment, bundle, root, host, token} = await appleContext(env)
  const result = await request('https://' + host + '/inApps/v1/subscriptions/' + reference, {
    headers: { Authorization: 'Bearer ' + token }
  })
  requireValid(result.bundleId === bundle && result.environment === environment)
  if (environment === 'Production') requireValid(String(result.appAppleId) === setting(env, 'APPLE_APP_ID'))
  for (const group of result.data ?? []) {
    for (const item of group.lastTransactions ?? []) {
      const tx = await appleSignedData(root, item.signedTransactionInfo)
      if (tx.originalTransactionId !== reference && tx.transactionId !== reference) continue
      requireValid(tx.environment === environment && tx.bundleId === bundle &&
        item.originalTransactionId === tx.originalTransactionId && /^[0-9]{1,64}$/.test(tx.originalTransactionId))
      requireValid(products.has(tx.productId) && tx.appAccountToken?.toLowerCase() === account.toLowerCase())
      let expires = positiveTime(tx.expiresDate)
      if (item.status === 4) {
        const renewal = await appleSignedData(root, item.signedRenewalInfo)
        requireValid(renewal.originalTransactionId === tx.originalTransactionId && renewal.environment === environment)
        expires = positiveTime(renewal.gracePeriodExpiresDate)
      }
      return entitlement('apple', tx.originalTransactionId, expires,
        [1, 4].includes(item.status) && tx.revocationDate == null && !tx.isUpgraded)
    }
  }
  throw new Error('No matching subscription')
}

function stripeConfig(env) {
  const key = setting(env, 'STRIPE_SECRET_KEY')
  requireValid(/^(?:sk|rk)_(?:live|test)_/.test(key))
  const month = setting(env, 'STRIPE_MONTH_PRICE')
  const year = setting(env, 'STRIPE_YEAR_PRICE')
  requireValid(month !== year && [month, year].every(price => /^price_[A-Za-z0-9]+$/.test(price)))
  return { key, month, year, live: key.includes('_live_') }
}

function returnUrl(env) {
  const url = new URL(setting(env, 'STRIPE_RETURN_URL'))
  requireValid(url.protocol === 'https:' && !url.username && !url.password && !url.hash && !url.search)
  return url.href
}

function hosted(url, origin) {
  const value = new URL(url)
  requireValid(value.origin === origin && !value.username && !value.password)
  return value.href
}

function stripe(config, path, fields, idempotency) {
  const headers = { Authorization: 'Bearer ' + config.key, 'Stripe-Version': stripeVersion }
  if (idempotency) headers['Idempotency-Key'] = idempotency
  return request(stripeBase + path, {
    method: fields ? 'POST' : 'GET', headers, body: fields ? new URLSearchParams(fields) : undefined
  })
}

export async function checkout(env, account, period, ticket=crypto.randomUUID()) {
  requireValid(accountPattern.test(account) && ['month', 'year'].includes(period))
  requireValid(accountPattern.test(ticket))
  const config = stripeConfig(env)
  const back = returnUrl(env)
  const fields = {
    mode: 'subscription', client_reference_id: account,
    'line_items[0][price]': config[period], 'line_items[0][quantity]': '1',
    'payment_method_types[0]': 'card',
    'metadata[sanukite_account]': account, 'subscription_data[metadata][sanukite_account]': account,
    success_url: back + '?checkout={CHECKOUT_SESSION_ID}', cancel_url: back
  }
  const key = ['sync', account, period, ticket].join(':')
  const value = await stripe(config, 'checkout/sessions', fields, key)
  requireValid(value.livemode === config.live && /^cs_(?:test|live)_[a-zA-Z0-9]+$/.test(value.id))
  return { url: hosted(value.url, 'https://checkout.stripe.com'), reference: value.id }
}

async function sessionDetails(config, account, reference, expire=false) {
  requireValid(/^cs_(?:test|live)_[a-zA-Z0-9]+$/.test(reference))
  const route = 'checkout/sessions/' + reference
  const session = expire ? await stripe(config, route + '/expire', {}, 'expire:' + reference)
    : await stripe(config, route)
  requireValid(session.id === reference && session.livemode === config.live && session.mode === 'subscription' &&
    session.client_reference_id === account && session.metadata?.sanukite_account === account &&
    ['open', 'expired', 'complete'].includes(session.status))
  return session
}

export async function checkoutStatus(env, account, reference, cancel=false) {
  const config = stripeConfig(env)
  let session = await sessionDetails(config, account, reference)
  if (cancel && session.status === 'open') {
    session = await sessionDetails(config, account, reference, true)
    requireValid(session.status === 'expired')
  }
  if (session.status === 'complete' && !cancel) {
    return {status:'complete', ...await stripeEntitlement(config, account, session.subscription)}
  }
  return {status:session.status}
}

async function stripeSubscription(config, account, reference) {
  requireValid(typeof reference === 'string')
  if (/^cs_(?:test|live)_[a-zA-Z0-9]+$/.test(reference)) {
    const session = await sessionDetails(config, account, reference)
    requireValid(session.status === 'complete')
    reference = session.subscription
  }
  requireValid(typeof reference === 'string' && /^sub_[a-zA-Z0-9]+$/.test(reference))
  const sub = await stripe(config, 'subscriptions/' + reference + '?expand[]=latest_invoice')
  requireValid(sub.id === reference && sub.livemode === config.live && sub.metadata?.sanukite_account === account)
  requireValid(sub.items?.data?.length === 1 && !sub.items.has_more)
  const line = sub.items.data[0]
  requireValid(line.quantity === 1 && [config.month, config.year].includes(line.price?.id))
  return sub
}

async function invoiceStatus(config, invoice) {
  if (invoice?.status !== 'paid' || !/^in_[A-Za-z0-9]+$/.test(invoice.id) || invoice.amount_paid <= 0) return {}
  const query = new URLSearchParams({ invoice: invoice.id, status: 'paid',
    'expand[]': 'data.payment.payment_intent.latest_charge' })
  const payments = await stripe(config, 'invoice_payments?' + query)
  const charges = (payments.data ?? []).filter(item => item.invoice === invoice.id && item.status === 'paid')
    .map(item => item.payment?.payment_intent?.latest_charge)
    .filter(charge => charge?.paid === true && charge.livemode === config.live)
  return {paid: charges.some(charge => charge.refunded === false && charge.disputed === false),
    refunded: charges.length > 0 && !payments.has_more && charges.every(charge => charge.refunded === true)}
}

async function stripeEntitlement(config,account,reference) {
  const sub = await stripeSubscription(config,account,reference)
  const expires = positiveTime(sub.items.data[0].current_period_end * 1000)
  const payable = sub.status === 'active' && !sub.pause_collection && expires > Date.now()
  const invoice = payable ? await invoiceStatus(config, sub.latest_invoice) : {}
  return {receipt: entitlement('stripe',sub.id,expires,Boolean(payable && invoice.paid)),
    closed: ['canceled','incomplete_expired'].includes(sub.status) || invoice.refunded === true}
}

export async function verifySubscription(env, account, body) {
  requireValid(typeof account === 'string' && accountPattern.test(account))
  switch (body?.source) {
    case 'apple': return apple(env, account, body.reference)
    case 'play': return play(env, account, body.reference)
    case 'stripe': {
      const config = stripeConfig(env)
      return (await stripeEntitlement(config,account,body.reference)).receipt
    }
    default: throw new Error('Unknown billing provider')
  }
}

export async function manage(env, account, reference) {
  requireValid(accountPattern.test(account))
  const config = stripeConfig(env)
  const sub = await stripeSubscription(config, account, reference)
  requireValid(typeof sub.customer === 'string' && /^cus_[A-Za-z0-9]+$/.test(sub.customer))
  const portal = await stripe(config, 'billing_portal/sessions', {
    customer: sub.customer, return_url: returnUrl(env)
  })
  return { url: hosted(portal.url, 'https://billing.stripe.com') }
}
