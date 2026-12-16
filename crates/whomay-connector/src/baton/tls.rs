//! Mutual-TLS material for one connector session, shaped the way the Baton
//! SDK expects it (`pkg/utls` in `baton-sdk`): an Ed25519 CA, one leaf for
//! each side, both leaves carrying the loopback IPs as subject alternative
//! names, client and server auth as extended key usages. The server leaf and
//! the CA go to the child as DER inside its `ServerConfig`; the client leaf
//! and the CA configure our rustls client.

use std::net::{Ipv4Addr, Ipv6Addr};

use rcgen::{
    BasicConstraints, CertificateParams, CertifiedIssuer, DistinguishedName, DnType,
    ExtendedKeyUsagePurpose, IsCa, Issuer, KeyPair, KeyUsagePurpose, PKCS_ED25519, SanType,
};
use time::{Duration, OffsetDateTime};

use crate::Error;

/// One side's leaf certificate and key.
#[derive(Clone)]
pub struct Leaf {
    pub cert_der: Vec<u8>,
    pub cert_pem: String,
    pub key_pem: String,
    /// The private key as Go's `ed25519.PrivateKey` lays it out: 32-byte
    /// seed followed by the 32-byte public key.
    pub key_go: Vec<u8>,
}

#[derive(Clone)]
pub struct SessionCredentials {
    pub ca_cert_der: Vec<u8>,
    pub ca_cert_pem: String,
    pub client: Leaf,
    pub server: Leaf,
}

impl std::fmt::Debug for SessionCredentials {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SessionCredentials")
            .field("ca_cert_der_len", &self.ca_cert_der.len())
            .finish_non_exhaustive()
    }
}

/// Generates a fresh CA and both leaves. Valid for one day: a session never
/// outlives the process that created it.
pub fn generate() -> Result<SessionCredentials, Error> {
    let now = OffsetDateTime::now_utc();
    let not_before = now - Duration::minutes(5);
    let not_after = now + Duration::days(1);

    let ca_key = KeyPair::generate_for(&PKCS_ED25519).map_err(tls_error)?;
    let mut ca_params = CertificateParams::default();
    ca_params.distinguished_name = name("whomay-baton-ca");
    ca_params.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
    ca_params.key_usages = vec![
        KeyUsagePurpose::DigitalSignature,
        KeyUsagePurpose::KeyCertSign,
    ];
    ca_params.extended_key_usages = vec![
        ExtendedKeyUsagePurpose::ClientAuth,
        ExtendedKeyUsagePurpose::ServerAuth,
    ];
    ca_params.not_before = not_before;
    ca_params.not_after = not_after;
    let ca = CertifiedIssuer::self_signed(ca_params, ca_key).map_err(tls_error)?;

    let client = leaf("whomay-baton-client", &ca, not_before, not_after)?;
    let server = leaf("whomay-baton-server", &ca, not_before, not_after)?;

    Ok(SessionCredentials {
        ca_cert_der: ca.der().to_vec(),
        ca_cert_pem: ca.pem(),
        client,
        server,
    })
}

fn leaf(
    common_name: &str,
    issuer: &Issuer<'_, KeyPair>,
    not_before: OffsetDateTime,
    not_after: OffsetDateTime,
) -> Result<Leaf, Error> {
    let key = KeyPair::generate_for(&PKCS_ED25519).map_err(tls_error)?;
    let mut params = CertificateParams::default();
    params.distinguished_name = name(common_name);
    params.subject_alt_names = vec![
        SanType::IpAddress(Ipv4Addr::LOCALHOST.into()),
        SanType::IpAddress(Ipv6Addr::LOCALHOST.into()),
    ];
    params.key_usages = vec![KeyUsagePurpose::DigitalSignature];
    params.extended_key_usages = vec![
        ExtendedKeyUsagePurpose::ClientAuth,
        ExtendedKeyUsagePurpose::ServerAuth,
    ];
    params.not_before = not_before;
    params.not_after = not_after;
    let cert = params.signed_by(&key, issuer).map_err(tls_error)?;
    Ok(Leaf {
        cert_der: cert.der().to_vec(),
        cert_pem: cert.pem(),
        key_pem: key.serialize_pem(),
        key_go: go_private_key(&key)?,
    })
}

fn name(common_name: &str) -> DistinguishedName {
    let mut dn = DistinguishedName::new();
    dn.push(DnType::OrganizationName, "whomay");
    dn.push(DnType::CommonName, common_name);
    dn
}

fn tls_error(error: rcgen::Error) -> Error {
    Error::Process(format!("tls material: {error}"))
}

/// Go's `ed25519.PrivateKey` is the 32-byte seed followed by the 32-byte
/// public key. rcgen hands out the key as PKCS#8, where the seed is the
/// `CurvePrivateKey` octet string: the 32 bytes after the `04 22 04 20`
/// tag-length prefix (RFC 8410 section 7).
fn go_private_key(key: &KeyPair) -> Result<Vec<u8>, Error> {
    let der = key.serialize_der();
    let seed = ed25519_seed(&der)
        .ok_or_else(|| Error::Process("ed25519 seed not found in PKCS#8 key".into()))?;
    let public = key.public_key_raw();
    if public.len() != 32 {
        return Err(Error::Process(format!(
            "unexpected ed25519 public key length {}",
            public.len()
        )));
    }
    let mut out = Vec::with_capacity(64);
    out.extend_from_slice(seed);
    out.extend_from_slice(public);
    Ok(out)
}

fn ed25519_seed(pkcs8: &[u8]) -> Option<&[u8]> {
    const PREFIX: [u8; 4] = [0x04, 0x22, 0x04, 0x20];
    let at = pkcs8.windows(PREFIX.len()).position(|w| w == PREFIX)?;
    pkcs8.get(at + PREFIX.len()..at + PREFIX.len() + 32)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Rebuilds a PKCS#8 v2 document from the seed and public key we
    /// extracted, loads it, and checks it is the same key.
    #[test]
    fn go_private_key_is_seed_then_public_key() {
        let key = KeyPair::generate_for(&PKCS_ED25519).unwrap();
        let go = go_private_key(&key).unwrap();
        assert_eq!(go.len(), 64);
        assert_eq!(&go[32..], key.public_key_raw());

        let mut der = vec![
            0x30, 0x53, 0x02, 0x01, 0x01, 0x30, 0x05, 0x06, 0x03, 0x2b, 0x65, 0x70, 0x04, 0x22,
            0x04, 0x20,
        ];
        der.extend_from_slice(&go[..32]);
        der.extend_from_slice(&[0xa1, 0x23, 0x03, 0x21, 0x00]);
        der.extend_from_slice(&go[32..]);
        let reloaded = KeyPair::from_pkcs8_der_and_sign_algo(&der.into(), &PKCS_ED25519).unwrap();
        assert_eq!(reloaded.public_key_raw(), key.public_key_raw());
    }

    #[test]
    fn generates_a_chain_for_both_sides() {
        let creds = generate().unwrap();
        assert!(creds.ca_cert_pem.starts_with("-----BEGIN CERTIFICATE-----"));
        assert!(
            creds
                .client
                .key_pem
                .starts_with("-----BEGIN PRIVATE KEY-----")
        );
        assert_eq!(creds.server.key_go.len(), 64);
        assert_ne!(creds.client.cert_der, creds.server.cert_der);
    }
}
