//! Drive both Warp servers with the same independent h3 client on loopback UDP.
#[cfg(target_os = "linux")]
extern crate vesper_crypto_sys;
// Cargo compares this generated module byte for byte with the Vesper ABI.
#[cfg(target_os = "linux")]
#[rustfmt::skip]
mod port;

use std::net::{SocketAddr, UdpSocket};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use bytes::Buf;
use http::{Method, StatusCode};
use oracle_prism_h3::warp::{PeerStreams, WarpTransport};
use vesper_prism::connection::Response as PrismResponse;
use vesper_prism::router::{RouteMatch, Router, RouterLimits};
use vesper_prism::service::{ParsedRequest, Service};
use vesper_prism::target::TargetLimits;
use vesper_prism_h3::connection::{H3Config, ServerConnection};
use vesper_prism_h3::prism::serve;
use vesper_warp::endpoint::{Discard, EndpointConfig, RxOutcome, TxTap, WarpEndpoint};
use vesper_warp::handshake::tls::rustls::pki_types::{
    CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer,
};
use vesper_warp::handshake::{ConnectionEvent, Listener, ServerSetup};
use vesper_warp::stream::{Role, StreamConfig};
use vesper_warp_shard::SlotHandle;
use vesper_warp_umem::{SoftNic, SoftNicMode, UmemConfig};

const FIX: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../tests/fixtures");

#[derive(Default)]
struct Wire(Vec<Vec<u8>>);
impl TxTap for Wire {
    fn on_transmit(&mut self, _: SlotHandle, _: u64, _: u64, d: &[u8]) {
        self.0.push(d.to_vec());
    }
}

fn handler(_req: &ParsedRequest, route: RouteMatch<'_, &'static str>) -> PrismResponse {
    match *route.value {
        "user" => {
            let id = route.param("id").and_then(|s| s.as_str()).unwrap_or("?");
            PrismResponse::new(200, format!("{{\"user\":\"{id}\"}}").into_bytes())
                .header("Content-Type", b"application/json")
        }
        _ => PrismResponse::new(200, b"prism index".to_vec()),
    }
}

fn server(sock: UdpSocket, deadline: Instant, stop: &AtomicBool) {
    let mut router = Router::new(RouterLimits::default()).unwrap();
    router.insert("GET", "/", "index").unwrap();
    router.insert("GET", "/users/:id", "user").unwrap();
    let service = Service::new(router, 0);
    let cfg = EndpointConfig {
        role: Role::Server,
        streams: StreamConfig {
            max_streams_bidi: 100,
            max_streams_uni: 4,
            ..StreamConfig::default()
        },
        ..EndpointConfig::default()
    };
    let xsk = SoftNic::xsk(UmemConfig::with_frames(2048), SoftNicMode::Scripted).unwrap();
    let mut ep: WarpEndpoint<SoftNic, Discard, Wire> =
        WarpEndpoint::new(cfg, xsk, Discard::default(), Wire::default()).unwrap();
    let setup = ServerSetup::new(
        vec![CertificateDer::from(
            std::fs::read(format!("{FIX}/server.der")).unwrap(),
        )],
        PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(
            std::fs::read(format!("{FIX}/server.key.der")).unwrap(),
        )),
        vec![b"h3".to_vec()],
    )
    .unwrap();
    ep.listen(Listener::new(setup)).unwrap();
    sock.set_nonblocking(true).unwrap();
    let start = Instant::now();
    let mut peer: Option<SocketAddr> = None;
    let mut conn: Option<SlotHandle> = None;
    let mut peers = PeerStreams::default();
    let mut h3 = ServerConnection::new(H3Config::default());
    let mut buf = [0u8; 2048];
    while !stop.load(Ordering::Relaxed) && Instant::now() < deadline {
        let now = start.elapsed().as_nanos() as u64;
        while let Ok((n, from)) = sock.recv_from(&mut buf) {
            peer = Some(from);
            eprintln!("server rx {n} bytes, first {:02x}", buf[0]);
            ep.xsk_mut().backend_mut().deliver(&buf[..n]);
        }
        for _ in 0..1024 {
            match ep.poll_and_step_quic_rx_one(now) {
                Ok(RxOutcome::Idle) => break,
                Ok(o) => eprintln!("server rx outcome {o:?}"),
                Err(e) => {
                    eprintln!("server rx error {e:?}");
                    break;
                }
            }
        }
        ep.xsk_mut().backend_mut().step();
        if let Err(e) = ep.poll(now) {
            eprintln!("server poll error {e:?}");
        }
        while let Some(e) = ep.poll_connection_event() {
            eprintln!("server event {e:?}");
            if let ConnectionEvent::Accepted(h) = e {
                conn = Some(h);
            }
        }
        if let Some(c) = conn {
            if let Some(err) = ep.connection_error(c) {
                eprintln!("connection error {err:?}");
            }
            let mut t = WarpTransport {
                endpoint: &mut ep,
                conn: c,
                peers: &mut peers,
                role: Role::Server,
                now_ns: now,
            };
            let r = serve(&mut h3, &mut t, &service, &handler, TargetLimits::default());
            if r.answered > 0 || r.failed_requests > 0 {
                eprintln!("server report {r:?}");
            }
            if let Some(e) = h3.error() {
                eprintln!("h3 error {e:?}");
            }
        }
        for d in std::mem::take(&mut ep.tap_mut().0) {
            if let Some(p) = peer {
                let _ = sock.send_to(&d, p);
            }
        }
        std::thread::sleep(Duration::from_micros(500));
    }
    eprintln!("server stats {:?}", ep.stats());
}

const CLIENT_TIMEOUT: Duration = Duration::from_secs(12);
const SERVER_TIMEOUT: Duration = Duration::from_secs(15);
// More requests than the Vesper server's initial bidirectional stream
// credit. This also exercises retirement and MAX_STREAMS replenishment.
const REQUESTS: &[(Method, &str, StatusCode)] = &[
    (Method::GET, "/users/7", StatusCode::OK),
    (Method::GET, "/", StatusCode::OK),
    (Method::GET, "/users/ada%20lovelace", StatusCode::OK),
    (Method::GET, "/users/8?q=one%20two", StatusCode::OK),
    (Method::GET, "/missing", StatusCode::NOT_FOUND),
    (Method::POST, "/users/9", StatusCode::METHOD_NOT_ALLOWED),
    (Method::GET, "/users/%GG", StatusCode::BAD_REQUEST),
];
type Reply = (&'static str, http::StatusCode, http::HeaderMap, String);

async fn client(addr: SocketAddr) -> Result<Vec<Reply>, String> {
    let mut roots = rustls::RootCertStore::empty();
    roots
        .add(CertificateDer::from(
            std::fs::read(format!("{FIX}/test-ca.der")).unwrap(),
        ))
        .unwrap();
    let mut tls = rustls::ClientConfig::builder_with_provider(Arc::new(
        rustls::crypto::aws_lc_rs::default_provider(),
    ))
    .with_protocol_versions(&[&rustls::version::TLS13])
    .unwrap()
    .with_root_certificates(roots)
    .with_no_client_auth();
    tls.alpn_protocols = vec![b"h3".to_vec()];
    let qc = quinn::crypto::rustls::QuicClientConfig::try_from(tls).unwrap();
    let mut cc = quinn::ClientConfig::new(Arc::new(qc));
    let mut tc = quinn::TransportConfig::default();
    tc.mtu_discovery_config(None);
    cc.transport_config(Arc::new(tc));
    let mut endpoint = quinn::Endpoint::client("127.0.0.1:0".parse().unwrap()).unwrap();
    endpoint.set_default_client_config(cc);
    tokio::time::timeout(CLIENT_TIMEOUT, async {
        let conn = endpoint
            .connect(addr, "warp.test")
            .unwrap()
            .await
            .map_err(|e| format!("connect: {e}"))?;
        println!("QUIC established with Warp: {:?}", conn.remote_address());
        let (mut driver, mut send) = h3::client::new(h3_quinn::Connection::new(conn))
            .await
            .map_err(|e| format!("h3 client: {e}"))?;
        tokio::spawn(async move {
            let e = std::future::poll_fn(|cx| driver.poll_close(cx)).await;
            eprintln!("client driver closed: {e}");
        });
        let mut out = Vec::new();
        for (method, path, status) in REQUESTS {
            let req = http::Request::builder()
                .method(method.clone())
                .uri(format!("https://warp.test{path}"))
                .body(())
                .unwrap();
            let mut stream = send
                .send_request(req)
                .await
                .map_err(|e| format!("send: {e}"))?;
            stream.finish().await.map_err(|e| format!("finish: {e}"))?;
            let resp = stream
                .recv_response()
                .await
                .map_err(|e| format!("recv: {e}"))?;
            let mut body = Vec::new();
            while let Some(mut chunk) =
                stream.recv_data().await.map_err(|e| format!("data: {e}"))?
            {
                while chunk.has_remaining() {
                    let c = chunk.chunk().to_vec();
                    chunk.advance(c.len());
                    body.extend(c);
                }
            }
            assert_eq!(resp.status(), *status, "{method} {path}");
            out.push((
                *path,
                resp.status(),
                resp.headers().clone(),
                String::from_utf8(body).map_err(|e| e.to_string())?,
            ));
        }
        Ok::<_, String>(out)
    })
    .await
    .map_err(|_| "client timed out".to_string())?
}

#[cfg(target_os = "linux")]
async fn vesper_peer() -> Vec<Reply> {
    use std::net::Ipv4Addr;

    let socket = port::bind().unwrap();
    let addr = SocketAddr::from((Ipv4Addr::LOCALHOST, port::port(&socket).unwrap()));
    let server = std::thread::spawn(move || {
        let served = port::serve(
            &socket,
            include_bytes!("../../tests/fixtures/server.der"),
            include_bytes!("../../tests/fixtures/server.key.der"),
            SERVER_TIMEOUT.as_nanos().try_into().unwrap(),
            REQUESTS.len() as u64,
        );
        port::close(socket);
        served
    });
    let replies = client(addr).await;
    assert_eq!(server.join().unwrap().unwrap(), REQUESTS.len() as u64);
    replies.expect("Vesper UDP peer")
}

#[tokio::main(flavor = "current_thread")]
async fn main() {
    let socket = UdpSocket::bind("127.0.0.1:0").unwrap();
    let addr = socket.local_addr().unwrap();
    let deadline = Instant::now() + SERVER_TIMEOUT;
    let stop = Arc::new(AtomicBool::new(false));
    let flag = stop.clone();
    let reference = std::thread::spawn(move || server(socket, deadline, &flag));
    let replies = client(addr).await;
    stop.store(true, Ordering::Relaxed);
    reference.join().unwrap();
    let replies = replies.expect("reference UDP peer");
    #[cfg(target_os = "linux")]
    assert_eq!(vesper_peer().await, replies);
    for reply in replies {
        println!("INTEROP OK {reply:?}");
    }
}
