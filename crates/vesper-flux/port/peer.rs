use rcgen::{CertificateParams, KeyPair, SignatureAlgorithm};
use rustls::{ServerConfig, ServerConnection, pki_types::PrivatePkcs8KeyDer};

pub(crate) const HOST: &str = "broker.example";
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
