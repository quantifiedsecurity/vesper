//! Manual, loopback-only interop of Vesper's encrypted channel, SASL
//! and Kafka codecs against Apache Kafka.
//! The Java classpath comes from the Apache binary release used by
//! tests/kafka.rs. The broker, credentials and certificate live for one test.
extern crate vesper_crypto_sys;
extern crate vesper_flux; // links the existing Flux port and its hash objects

#[rustfmt::skip]
#[path = "binding.rs"]
mod wire;

use rcgen::{CertificateParams, KeyPair};
use std::net::{TcpListener, TcpStream};
use std::os::fd::AsRawFd;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

const USER: &str = "alice";
const PASSWORD: &str = "alice-secret";
const HOST: &str = "localhost";
const LOOPBACK: &str = "127.0.0.1";
const CLIENT_ID: &[u8] = b"flux-native";
const PLAIN: &str = "PLAIN";
const SHA256: &str = "SCRAM-SHA-256";
const SHA512: &str = "SCRAM-SHA-512";
const CREATE_VERSION: i64 = 4;
const API_VERSIONS_VERSION: i64 = 0;
const ROUNDS_LIMIT: u64 = 65536;
const TIMEOUT_MS: i32 = 15000;
const START_TIMEOUT: Duration = Duration::from_secs(90);
const PROBE_DELAY: Duration = Duration::from_millis(250);
const MAX_FRAME: usize = 1 << 20;
const PRODUCE_VERSION: i64 = 8;
const FETCH_VERSION: i64 = 11;
const PARTITION: i64 = 0;
const GZIP: i64 = 1;
const SNAPPY: i64 = 2;
const LZ4: i64 = 3;
const ZSTD: i64 = 4;
const BATCH_HEADER_BYTES: usize = 61;
const FETCH_DATA: usize = 4;
const FETCH_LEN: usize = 5;
const BATCH_CRC: usize = 4;
const COMPUTED_CRC: usize = 11;
const CURSOR_WORDS: usize = 3;
const RECORD_WORDS: usize = 7;
const VALUE_AT: usize = 4;
const VALUE_LENGTH: usize = 5;
const RECORD_OVERHEAD: usize = 64;

struct Broker {
    child: Child,
    port: u16,
    cert: Vec<u8>,
    public_key: Vec<u8>,
    _dir: tempfile::TempDir,
}

impl Drop for Broker {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn start() -> Broker {
    let home = std::env::var("VESPER_KAFKA_HOME")
        .expect("set VESPER_KAFKA_HOME to the Apache Kafka distribution");
    let dir = tempfile::tempdir().unwrap();
    let key = KeyPair::generate().unwrap();
    let cert = CertificateParams::new(vec![HOST.into()])
        .unwrap()
        .self_signed(&key)
        .unwrap();
    let pem = dir.path().join("server.pem");
    std::fs::write(&pem, format!("{}{}", key.serialize_pem(), cert.pem())).unwrap();
    let listeners = [(); 3].map(|_| TcpListener::bind((LOOPBACK, 0)).unwrap());
    let [plain, controller, port] = listeners.each_ref().map(|s| s.local_addr().unwrap().port());
    let props = dir.path().join("server.properties");
    let logs = dir.path().join("logs");
    std::fs::write(&props, format!("process.roles=broker,controller
node.id=1
controller.quorum.voters=1@{LOOPBACK}:{controller}
listeners=PLAINTEXT://{LOOPBACK}:{plain},SASL_SSL://{LOOPBACK}:{port},CONTROLLER://{LOOPBACK}:{controller}
advertised.listeners=PLAINTEXT://{LOOPBACK}:{plain},SASL_SSL://{LOOPBACK}:{port}
controller.listener.names=CONTROLLER
inter.broker.listener.name=PLAINTEXT
listener.security.protocol.map=CONTROLLER:PLAINTEXT,PLAINTEXT:PLAINTEXT,SASL_SSL:SASL_SSL
ssl.keystore.type=PEM
ssl.keystore.location={}
sasl.enabled.mechanisms={PLAIN},{SHA256},{SHA512}
listener.name.sasl_ssl.plain.sasl.jaas.config=org.apache.kafka.common.security.plain.PlainLoginModule required user_{USER}=\"{PASSWORD}\";
listener.name.sasl_ssl.scram-sha-256.sasl.jaas.config=org.apache.kafka.common.security.scram.ScramLoginModule required;
listener.name.sasl_ssl.scram-sha-512.sasl.jaas.config=org.apache.kafka.common.security.scram.ScramLoginModule required;
log.dirs={}
num.partitions=1
auto.create.topics.enable=false
", pem.display(), logs.display())).unwrap();
    let java = || {
        let mut cmd = Command::new("java");
        cmd.current_dir(dir.path())
            .args(["-Xmx512m", "-cp", &format!("{home}/libs/*")]);
        cmd
    };
    let status = java()
        .args([
            "kafka.tools.StorageTool",
            "format",
            "-t",
            "q1Sh-9_ISia_zwGINzRvyQ",
            "-c",
        ])
        .arg(&props)
        .args([
            "--add-scram",
            &format!("{SHA256}=[name={USER},password={PASSWORD}]"),
            "--add-scram",
            &format!("{SHA512}=[name={USER},password={PASSWORD}]"),
        ])
        .stdout(Stdio::null())
        .status()
        .unwrap();
    assert!(status.success());
    drop(listeners);
    let child = java()
        .arg("kafka.Kafka")
        .arg(props)
        .stdout(Stdio::null())
        .spawn()
        .unwrap();
    let mut broker = Broker {
        child,
        port,
        cert: cert.der().to_vec(),
        public_key: key.public_key_raw().to_vec(),
        _dir: dir,
    };
    let deadline = Instant::now() + START_TIMEOUT;
    while TcpStream::connect((LOOPBACK, port)).is_err() {
        assert!(
            broker.child.try_wait().unwrap().is_none(),
            "Kafka exited early"
        );
        assert!(Instant::now() < deadline, "waiting for Kafka");
        std::thread::sleep(PROBE_DELAY);
    }
    broker
}

struct Connection {
    _tcp: TcpStream,
    channel: channel::Channel,
    corr: i64,
}

impl Drop for Connection {
    fn drop(&mut self) {
        channel::channel_close(&mut self.channel);
    }
}

impl Connection {
    fn open(broker: &Broker) -> Self {
        let tcp = TcpStream::connect((LOOPBACK, broker.port)).unwrap();
        let channel = channel::channel_open(
            tcp.as_raw_fd(),
            TIMEOUT_MS,
            HOST.as_bytes(),
            &broker.cert,
            &broker.public_key,
        )
        .unwrap();
        Self {
            _tcp: tcp,
            channel,
            corr: 0,
        }
    }

    fn call(&mut self, request: impl FnOnce(i64) -> Result<Vec<u8>, wire::KwErr>) -> Vec<u8> {
        self.corr += 1;
        let bytes = request(self.corr).unwrap();
        let reply = channel::channel_call(&mut self.channel, &bytes, MAX_FRAME as u64).unwrap();
        let header = wire::kw_resp_header(&reply, self.corr, false).unwrap();
        reply[header as usize..].to_vec()
    }

    fn authenticate(&mut self, mechanism: auth::Mechanism) {
        let mut request = Vec::new();
        let mut exchange = auth::auth_start(
            mechanism,
            self.corr + 1,
            CLIENT_ID,
            USER.as_bytes(),
            ROUNDS_LIMIT,
            &mut request,
        )
        .unwrap();
        assert!(!request.is_empty());
        while !request.is_empty() {
            let reply =
                channel::channel_call(&mut self.channel, &request, MAX_FRAME as u64).unwrap();
            request = auth::auth_next(&mut exchange, &reply, PASSWORD.as_bytes()).unwrap();
        }
        self.corr = exchange.as_ref().correlation();
    }

    fn round_trip(&mut self, topic: &[u8], codec: i64, offset: i64) {
        let value = topic.repeat(10000);
        let ts = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_millis() as i64;
        let meta = [ts, -1, value.len() as i64, 0];
        let mut raw = vec![0; value.len() + RECORD_OVERHEAD];
        let n = wire::kw_encode_records(&value, &meta, &[], 1, ts, &mut raw);
        raw.truncate(n as usize);
        let packed = match codec {
            GZIP => wire::kw_gzip_encode(&raw),
            SNAPPY => wire::kw_snappy_encode(&raw),
            LZ4 => wire::kw_lz4_encode(&raw),
            ZSTD => wire::kw_zstd_encode(&raw).unwrap(),
            _ => unreachable!(),
        };
        let batch = wire::kw_batch_frame(&packed, codec, 1, ts, ts, -1, -1, -1).unwrap();
        let body = self.call(|corr| {
            wire::kw_req_produce(
                PRODUCE_VERSION,
                corr,
                CLIENT_ID,
                false,
                &[],
                topic,
                PARTITION,
                &batch,
            )
        });
        let result = wire::kw_resp_produce(&body, PARTITION).unwrap();
        // Present, no error, expected base offset.
        assert_eq!(&result[..3], &[1, 0, offset]);
        let body = self.call(|corr| {
            wire::kw_req_fetch(
                FETCH_VERSION,
                corr,
                CLIENT_ID,
                topic,
                PARTITION,
                offset,
                MAX_FRAME as i64,
                false,
            )
        });
        let fetch = wire::kw_resp_fetch(&body, PARTITION);
        let start = fetch[FETCH_DATA] as usize;
        let batch = &body[start..start + fetch[FETCH_LEN] as usize];
        let header = wire::kw_batch_head(batch, 0);
        assert_eq!(header[BATCH_CRC], header[COMPUTED_CRC]);
        let payload = &batch[BATCH_HEADER_BYTES..];
        let decoded = match codec {
            GZIP => wire::kw_gzip_decode(payload, n),
            SNAPPY => wire::kw_snappy_decode(payload, n),
            LZ4 => wire::kw_lz4_decode(payload, n),
            ZSTD => wire::kw_zstd_decode(payload, n),
            _ => unreachable!(),
        }
        .unwrap();
        assert_eq!(decoded, raw);
        let mut record = [0; RECORD_WORDS];
        let status = wire::kw_decode_records(
            &decoded,
            1,
            offset,
            ts,
            0,
            &mut [0; CURSOR_WORDS],
            &mut record,
            &mut [],
            &mut [-1],
        );
        assert_eq!(status, 0);
        let start = record[VALUE_AT] as usize;
        assert_eq!(
            &decoded[start..start + record[VALUE_LENGTH] as usize],
            value
        );
    }
}

#[test]
fn native_sasl_ssl_against_apache_kafka() {
    let broker = start();
    for (mechanism, mode) in [
        (PLAIN, auth::Mechanism::Plain),
        (SHA256, auth::Mechanism::Scram256),
        (SHA512, auth::Mechanism::Scram512),
    ] {
        let mut conn = Connection::open(&broker);
        let versions =
            conn.call(|corr| wire::kw_req_api_versions(API_VERSIONS_VERSION, corr, CLIENT_ID));
        assert!(!wire::kw_resp_api_versions(&versions).unwrap().is_empty());
        conn.authenticate(mode);
        let created = conn.call(|corr| {
            wire::kw_req_create_topic(CREATE_VERSION, corr, CLIENT_ID, mechanism.as_bytes(), 1)
        });
        wire::kw_resp_create_topic(&created).unwrap();
        for (offset, codec) in [GZIP, SNAPPY, LZ4, ZSTD].into_iter().enumerate() {
            conn.round_trip(mechanism.as_bytes(), codec, offset as i64);
        }
        eprintln!(
            "Apache Kafka accepted native {mechanism}, CreateTopics, and four compressed Produce/Fetch pairs"
        );
    }
}
