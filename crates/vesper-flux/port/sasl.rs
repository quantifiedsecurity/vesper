//! Compare the native Kafka SASL client with the current rsasl exchange.
//! Reuse the reference client's fresh nonce so both sign the same transcript.
extern crate vesper_crypto_sys;

use port::{self, SaslError};
use rsasl::prelude::{Mechname, SASLClient, SASLConfig};

const PLAIN: &[u8] = b"PLAIN";
const SCRAM256: &[u8] = b"SCRAM-SHA-256";
const SCRAM512: &[u8] = b"SCRAM-SHA-512";
const NONCE_FIELD: &str = ",r=";
const ROUNDS: u64 = 4096;
const USER: &str = "user";
const PASSWORD: &str = "pencil";

#[test]
fn plain_matches_rsasl() {
    for (user, password) in [
        (USER, PASSWORD),
        ("=,user", "päss🔑"),
        ("", "pw"),
        ("x", ""),
        ("a\0b", "pw"),
        ("x", "a\0b"),
    ] {
        let config = SASLConfig::with_credentials(None, user.into(), password.into()).unwrap();
        let mut session = SASLClient::new(config)
            .start_suggested(&[Mechname::parse(PLAIN).unwrap()])
            .unwrap();
        let mut bytes = Vec::new();
        let reference = session.step(None, &mut bytes);
        let candidate = port::plain(user.as_bytes(), password.as_bytes());
        assert_eq!(reference.is_ok(), candidate.is_ok());
        if let Ok(state) = reference {
            assert!(state.is_finished());
            assert_eq!(bytes, candidate.unwrap());
        }
    }
}

#[test]
fn scram_matches_rsasl_and_its_server_verifier() {
    for mech in [SCRAM256, SCRAM512] {
        for (user, password) in [(USER, PASSWORD), ("a=b,☃", "p,ä"), ("x", "")] {
            for (salt, rounds) in [
                ("YQ==", 1),
                ("YWI=", 2),
                ("YWJj", 32),
                ("W22ZaJ0SNY7soEsUEjb6gQ==", ROUNDS),
            ] {
                let config =
                    SASLConfig::with_credentials(None, user.into(), password.into()).unwrap();
                let mut session = SASLClient::new(config)
                    .start_suggested(&[Mechname::parse(mech).unwrap()])
                    .unwrap();
                let mut first = Vec::new();
                session.step(None, &mut first).unwrap();
                let (_, nonce) = std::str::from_utf8(&first)
                    .unwrap()
                    .rsplit_once(NONCE_FIELD)
                    .unwrap();
                assert_eq!(
                    port::scram_first(user.as_bytes(), nonce.as_bytes()).unwrap(),
                    first
                );
                let challenge = format!("r={nonce}server123,s={salt},i={rounds}");
                let proof = port::scram_respond(
                    mech == SCRAM512,
                    user.as_bytes(),
                    password.as_bytes(),
                    nonce.as_bytes(),
                    challenge.as_bytes(),
                    ROUNDS,
                )
                .unwrap();
                let mut expected = Vec::new();
                session
                    .step(Some(challenge.as_bytes()), &mut expected)
                    .unwrap();
                assert_eq!(expected, proof.as_ref().client_final().to_vec());
                let mut server_final = b"v=".to_vec();
                server_final.extend(proof.as_ref().expected_verifier().to_vec());
                let state = session.step(Some(&server_final), &mut Vec::new()).unwrap();
                assert!(state.is_finished());
                port::scram_verify(&proof, &server_final).unwrap();
                *server_final.last_mut().unwrap() ^= 1;
                assert_eq!(
                    port::scram_verify(&proof, &server_final),
                    Err(SaslError::InvalidSignature)
                );
                assert_eq!(
                    port::scram_verify(&proof, b"e=invalid-proof"),
                    Err(SaslError::InvalidSignature)
                );
            }
        }
    }
}

#[test]
fn scram_rejects_invalid_transcripts_before_key_derivation() {
    let nonce = port::scram_nonce().unwrap();
    assert_ne!(nonce, port::scram_nonce().unwrap());
    port::scram_first(USER.as_bytes(), &nonce).unwrap();
    for invalid in ["", "no,comma", "space here", "\0"] {
        assert_eq!(
            port::scram_first(USER.as_bytes(), invalid.as_bytes()),
            Err(SaslError::InvalidNonce)
        );
    }
    for (message, expected) in [
        ("r=xyz,s=YQ==,i=1", SaslError::InvalidNonce),
        ("r=abc,s=YQ==,i=1", SaslError::InvalidNonce),
        ("r=abcd,s=ab==,i=1", SaslError::InvalidSalt),
        ("r=abcd,s=YQ!=,i=1", SaslError::InvalidSalt),
        ("r=abcd,s=YQ==,i=0", SaslError::InvalidIterations),
        ("r=abcd,s=YQ==,i=4097", SaslError::InvalidIterations),
        ("r=abcd,s=YQ==,i=1e3", SaslError::InvalidIterations),
        ("r=abcd,x=YQ==,i=1", SaslError::InvalidChallenge),
        ("m=required,r=abcd,s=YQ==,i=1", SaslError::InvalidChallenge),
    ] {
        assert_eq!(
            port::scram_respond(
                false,
                USER.as_bytes(),
                PASSWORD.as_bytes(),
                b"abc",
                message.as_bytes(),
                ROUNDS
            )
            .err(),
            Some(expected)
        );
    }
}
