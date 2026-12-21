// Online OCSP status (RFC 6960). A certificate passes only on a fresh, signed `good` answer;
// a network failure, malformed response or any other status fails closed.
import { createHash, createPublicKey, verify } from 'node:crypto'
import { Buffer } from 'node:buffer'
import { AsnConvert, OctetString } from '@peculiar/asn1-schema'
import { AlgorithmIdentifier, AuthorityInfoAccessSyntax, Certificate, ExtendedKeyUsage, id_ad_ocsp,
  id_ce_extKeyUsage, id_kp_OCSPSigning, id_pe_authorityInfoAccess } from '@peculiar/asn1-x509'
import { BasicOCSPResponse, CertID, OCSPRequest, OCSPResponse, Request, TBSRequest,
  id_pkix_ocsp_basic } from '@peculiar/asn1-ocsp'

// Certificates name their responder. Only the origin Apple publishes in them is ever contacted;
// it is plain HTTP, so nothing but the signed response is trusted.
const responders = new Set(['http://ocsp.apple.com'])
const sha256 = '2.16.840.1.101.3.4.2.1'
const signatures = {
  '1.2.840.10045.4.3.2': ['ec', 'sha256'], '1.2.840.10045.4.3.3': ['ec', 'sha384'],
  '1.2.840.10045.4.3.4': ['ec', 'sha512'], '1.2.840.113549.1.1.11': ['rsa', 'sha256'],
  '1.2.840.113549.1.1.12': ['rsa', 'sha384'], '1.2.840.113549.1.1.13': ['rsa', 'sha512']
}
const timeout = 12000
const maxResponse = 16384
// Clock tolerance for thisUpdate, nextUpdate and a delegated signer's validity.
const skew = 60000
// A good answer is reused until its nextUpdate, an hour at most, for a handful of certificates.
const maxCached = 3600000
const cacheEntries = 8
const cache = new Map()

function check(value) {
  if (!value) throw new Error()
}

const digest = (name, data) => createHash(name).update(Buffer.from(data)).digest()
const same = (a, b) => Buffer.from(a).equals(Buffer.from(b))
const encoded = value => AsnConvert.serialize(value)

// Only a listed algorithm that fits the key type is verified.
function signed(algorithm, data, key, signature) {
  const [type, hash] = signatures[algorithm.algorithm] ?? []
  return key.asymmetricKeyType === type && verify(hash, Buffer.from(data), key, Buffer.from(signature))
}

function responder(cert) {
  const access = cert.extensions?.find(ext => ext.extnID === id_pe_authorityInfoAccess)
  const location = access && AsnConvert.parse(access.extnValue, AuthorityInfoAccessSyntax)
    .find(item => item.accessMethod === id_ad_ocsp)?.accessLocation.uniformResourceIdentifier
  check(location)
  const url = new URL(location)
  check(responders.has(url.origin) && !url.username && !url.password)
  return url.href
}

// The issuing CA signs directly, or delegates to a current certificate it issued for OCSP signing.
// The response names its signer by subject or by the SHA-1 hash of its public key.
function signer(basic, issuer, authority, now) {
  const id = basic.tbsResponseData.responderID
  const named = cert => id.byKey
    ? same(id.byKey.buffer, digest('sha1', cert.subjectPublicKeyInfo.subjectPublicKey))
    : same(encoded(id.byName), encoded(cert.subject))
  if (named(authority)) return issuer.publicKey
  const delegate = basic.certs?.find(cert => named(cert.tbsCertificate))
  check(delegate)
  const { extensions, validity, subjectPublicKeyInfo } = delegate.tbsCertificate
  const usage = extensions?.find(ext => ext.extnID === id_ce_extKeyUsage)
  check(usage && AsnConvert.parse(usage.extnValue, ExtendedKeyUsage).includes(id_kp_OCSPSigning))
  check(validity.notBefore.getTime() <= now + skew && now - skew <= validity.notAfter.getTime())
  check(signed(delegate.signatureAlgorithm, delegate.tbsCertificateRaw, issuer.publicKey, delegate.signatureValue))
  return createPublicKey({ key: Buffer.from(encoded(subjectPublicKeyInfo)), format: 'der', type: 'spki' })
}

async function body(res) {
  const chunks = []
  let size = 0
  for await (const chunk of res.body) {
    check((size += chunk.byteLength) <= maxResponse)
    chunks.push(chunk)
  }
  return Buffer.concat(chunks)
}

// Returns the time until which the `good` answer may be reused.
async function status(cert, issuer) {
  const subject = AsnConvert.parse(cert.raw, Certificate).tbsCertificate
  const authority = AsnConvert.parse(issuer.raw, Certificate).tbsCertificate
  const url = responder(subject)
  // SHA-256 CertID as in Apple's App Store Server Library, encoded the way OpenSSL sends it.
  const id = new CertID({
    hashAlgorithm: new AlgorithmIdentifier({ algorithm: sha256, parameters: null }),
    issuerNameHash: new OctetString(digest('sha256', encoded(subject.issuer))),
    issuerKeyHash: new OctetString(digest('sha256', authority.subjectPublicKeyInfo.subjectPublicKey)),
    serialNumber: subject.serialNumber
  })
  const request = new OCSPRequest({ tbsRequest: new TBSRequest({ requestList: [new Request({ reqCert: id })] }) })
  const res = await fetch(url, {
    method: 'POST', headers: { 'Content-Type': 'application/ocsp-request' }, body: encoded(request),
    redirect: 'manual', signal: AbortSignal.timeout(timeout)
  })
  check(res.ok)
  const answer = AsnConvert.parse(await body(res), OCSPResponse)
  check(answer.responseStatus === 0 && answer.responseBytes?.responseType === id_pkix_ocsp_basic)
  const basic = AsnConvert.parse(answer.responseBytes.response, BasicOCSPResponse)
  const now = Date.now()
  const key = signer(basic, issuer, authority, now)
  check(signed(basic.signatureAlgorithm, basic.tbsResponseDataRaw, key, basic.signature))
  const matching = basic.tbsResponseData.responses.filter(({ certID }) =>
    certID.hashAlgorithm.algorithm === sha256 && same(certID.issuerNameHash.buffer, id.issuerNameHash.buffer) &&
    same(certID.issuerKeyHash.buffer, id.issuerKeyHash.buffer) && same(certID.serialNumber, id.serialNumber))
  // Exactly one entry may describe the requested certificate.
  check(matching.length === 1)
  const [{ certStatus, thisUpdate, nextUpdate }] = matching
  check(certStatus.good === null && thisUpdate.getTime() <= now + skew && nextUpdate?.getTime() >= now - skew)
  return Math.min(nextUpdate.getTime(), now + maxCached)
}

// True only while the responder of the issuing CA reports the certificate as `good`.
export async function notRevoked(cert, issuer) {
  const key = createHash('sha256').update(cert.raw).update(issuer.raw).digest('base64')
  if (cache.get(key) > Date.now()) return true
  try {
    const expires = await status(cert, issuer)
    cache.delete(key)
    if (cache.size >= cacheEntries) cache.delete(cache.keys().next().value)
    cache.set(key, expires)
    return true
  } catch {
    return false
  }
}
