use anyhow::Result;
use axum_server::tls_rustls::RustlsConfig;
use rcgen::{
    BasicConstraints, CertificateParams, DnType, ExtendedKeyUsagePurpose, IsCa, Issuer, KeyPair,
    KeyUsagePurpose,
};
use std::net::Ipv4Addr;
use time::{Duration, OffsetDateTime};

fn ca_params() -> CertificateParams {
    let mut params = CertificateParams::default();
    params.is_ca = IsCa::Ca(BasicConstraints::Constrained(0));
    params
        .distinguished_name
        .push(DnType::CommonName, "Sanukite LAN root");
    params.key_usages = vec![KeyUsagePurpose::KeyCertSign, KeyUsagePurpose::CrlSign];
    params
}

pub fn authority() -> Result<(Vec<u8>, String)> {
    let key = KeyPair::generate()?;
    Ok((
        ca_params().self_signed(&key)?.der().to_vec(),
        key.serialize_pem(),
    ))
}

/// Use a fresh leaf at each launch. The root is trusted only by paired clients.
pub async fn local(ip: Ipv4Addr, ca: &str) -> Result<RustlsConfig> {
    let issuer = Issuer::new(ca_params(), KeyPair::from_pem(ca)?);
    let mut params = CertificateParams::new(vec![ip.to_string()])?;
    params
        .distinguished_name
        .push(DnType::CommonName, "Sanukite Server");
    params.key_usages = vec![KeyUsagePurpose::DigitalSignature];
    params.extended_key_usages = vec![ExtendedKeyUsagePurpose::ServerAuth];
    let now = OffsetDateTime::now_utc();
    params.not_before = now - Duration::hours(1);
    params.not_after = now + Duration::days(365);
    let key = KeyPair::generate()?;
    let certificate = params.signed_by(&key, &issuer)?;
    Ok(RustlsConfig::from_der(vec![certificate.der().to_vec()], key.serialize_der()).await?)
}
