use rcgen::{CertificateParams, KeyPair, SignatureAlgorithm};
use rustls::{ServerConfig, ServerConnection, pki_types::PrivatePkcs8KeyDer};

pub(crate) const HOST: &str = "broker.example";

fn authority(
    name: &str,
    parent: Option<&rcgen::Issuer<'_, rcgen::KeyPair>>,
) -> (rcgen::Issuer<'static, rcgen::KeyPair>, rcgen::Certificate) {
    let mut params = rcgen::CertificateParams::default();
    params.is_ca = rcgen::IsCa::Ca(rcgen::BasicConstraints::Unconstrained);
    params
        .distinguished_name
        .push(rcgen::DnType::CommonName, name);
    let key = rcgen::KeyPair::generate_for(&rcgen::PKCS_ECDSA_P256_SHA256).unwrap();
    let cert = match parent {
        Some(issuer) => params.signed_by(&key, issuer),
        None => params.self_signed(&key),
    }
    .unwrap();
    (rcgen::Issuer::new(params, key), cert)
}

pub(crate) const VALID_TIME: u64 = 1_800_000_000;
pub(crate) fn chain(
    algorithm: &'static SignatureAlgorithm,
) -> (ServerConnection, rcgen::Certificate) {
    let (root, anchor) = authority("root", None);
    let (issuer, intermediate) = authority("issuer", Some(&root));
    let key = rcgen::KeyPair::generate_for(algorithm).unwrap();
    let mut params = rcgen::CertificateParams::new(vec![HOST.into(), "127.0.0.1".into()]).unwrap();
    params.not_before = rcgen::date_time_ymd(2025, 1, 1);
    params.not_after = rcgen::date_time_ymd(2030, 1, 1);
    let leaf = params.signed_by(&key, &issuer).unwrap();
    let provider = rustls::crypto::aws_lc_rs::default_provider();
    let config = rustls::ServerConfig::builder_with_provider(provider.into())
        .with_protocol_versions(&[&rustls::version::TLS13])
        .unwrap()
        .with_no_client_auth()
        .with_single_cert(
            vec![leaf.der().clone(), intermediate.der().clone()],
            PrivatePkcs8KeyDer::from(key.serialize_der()).into(),
        )
        .unwrap();
    (ServerConnection::new(config.into()).unwrap(), anchor)
}
const MAX_FRAGMENT: usize = 512;

pub(crate) struct Peer {
    pub(crate) der: Vec<u8>,
    pub(crate) public: Vec<u8>,
    pub(crate) server: ServerConnection,
}

pub(crate) fn peer(algorithm: &'static SignatureAlgorithm, alpn: &[u8]) -> Peer {
    let key = KeyPair::generate_for(algorithm).unwrap();
    let cert = CertificateParams::new(vec![HOST.to_owned()])
        .unwrap()
        .self_signed(&key)
        .unwrap();
    let der = cert.der().to_vec();
    let provider = rustls::crypto::aws_lc_rs::default_provider();
    let mut config = ServerConfig::builder_with_provider(provider.into())
        .with_protocol_versions(&[&rustls::version::TLS13])
        .unwrap()
        .with_no_client_auth()
        .with_single_cert(
            vec![cert.der().clone()],
            PrivatePkcs8KeyDer::from(key.serialize_der()).into(),
        )
        .unwrap();
    if !alpn.is_empty() {
        config.alpn_protocols = vec![alpn.to_vec()];
    }
    config.max_fragment_size = Some(MAX_FRAGMENT);
    let server = ServerConnection::new(config.into()).unwrap();
    Peer {
        der,
        public: key.public_key_raw().to_vec(),
        server,
    }
}
