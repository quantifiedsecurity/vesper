//! End to end: a Prism router served over HTTP/3 on a Warp endpoint, with
//! a TLS 1.3 handshake (ALPN "h3") over the software NIC, answering the
//! same handler that answers HTTP/1.1 through `vesper_prism::connection`.

use std::sync::Arc;
use std::time::Duration;

use vesper_prism::connection::{
    Connection, ConnectionLimits, RequestEvent, Response as PrismResponse,
};
use vesper_prism::router::{RouteMatch, Router, RouterLimits};
use vesper_prism::service::{Flow, Middleware, ParsedRequest, Service};
use vesper_prism::target::TargetLimits;
use vesper_prism_h3::client::{ClientConnection, ClientEvent, ClientRequest, ClientResponse};
use vesper_prism_h3::connection::{H3Config, ServerConnection};
use vesper_prism_h3::error::Code;
use vesper_prism_h3::frame::{self, Settings};
use vesper_prism_h3::prism::{self, answer, serve};
use vesper_prism_h3::qpack::Field;
use vesper_prism_h3::transport::Transport;
use vesper_prism_h3::warp::{PeerStreams, WarpTransport};
use vesper_warp::endpoint::{
    ConnectionError, Discard, EndpointConfig, RxOutcome, TxTap, WarpEndpoint,
};
use vesper_warp::handshake::tls::FixedTime;
use vesper_warp::handshake::tls::rustls::RootCertStore;
use vesper_warp::handshake::tls::rustls::pki_types::{
    CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer, UnixTime,
};
use vesper_warp::handshake::{
    CidSource, ClientSetup, ConnectionEvent, HandshakePhase, Listener, ServerSetup,
};
use vesper_warp::stream::{Role, StreamConfig};
use vesper_warp_shard::SlotHandle;
use vesper_warp_umem::{SoftNic, SoftNicMode, UmemConfig};

const MS: u64 = 1_000_000;
#[cfg(feature = "vesper-endpoint")]
const SETTLE_STEPS: u64 = 50;
#[cfg(feature = "vesper-endpoint")]
const CREDIT_WINDOW: usize = endpoint::wire::WINDOW as usize;
const ALPN: &[u8] = b"h3";
const TEST_CA: &[u8] = include_bytes!("fixtures/test-ca.der");
const SERVER_CERT: &[u8] = include_bytes!("fixtures/server.der");
const SERVER_KEY: &[u8] = include_bytes!("fixtures/server.key.der");
/// 2030-01-01, inside the fixtures' validity.
const NOW_SECS: u64 = 1_893_456_000;

#[derive(Default)]
struct Wire(Vec<Vec<u8>>);

impl TxTap for Wire {
    fn on_transmit(&mut self, _: SlotHandle, _: u64, _: u64, datagram: &[u8]) {
        self.0.push(datagram.to_vec());
    }
}

type Ep = WarpEndpoint<SoftNic, Discard, Wire>;

struct Cids(u8);
impl CidSource for Cids {
    fn next_cid(&mut self, out: &mut [u8]) {
        self.0 += 1;
        out.fill(0x33);
        out[0] = self.0;
    }
}

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }
}

fn endpoint(role: Role, streams: StreamConfig) -> Ep {
    let cfg = EndpointConfig {
        role,
        initial_rtt_ns: 20 * MS,
        streams,
        ..EndpointConfig::default()
    };
    let xsk = SoftNic::xsk(UmemConfig::with_frames(2048), SoftNicMode::Scripted).unwrap();
    WarpEndpoint::new(cfg, xsk, Discard::default(), Wire::default()).unwrap()
}

struct Net {
    client: Ep,
    server: Ep,
    c_conn: SlotHandle,
    s_conn: Option<SlotHandle>,
    client_events: Vec<ConnectionEvent>,
    server_events: Vec<ConnectionEvent>,
    c_peers: PeerStreams,
    s_peers: PeerStreams,
    h3c: ClientConnection,
    h3s: ServerConnection,
    now: u64,
    rng: Rng,
    loss_ppm: u64,
}

impl Net {
    fn new(seed: u64, loss_ppm: u64) -> Self {
        Self::with_streams(
            seed,
            loss_ppm,
            StreamConfig {
                stream_window: 64 * 1024,
                send_buffer: 64 * 1024,
                conn_window: 512 * 1024,
                max_streams_bidi: 16,
                max_streams_uni: 4,
                ..StreamConfig::default()
            },
        )
    }

    fn with_streams(seed: u64, loss_ppm: u64, streams: StreamConfig) -> Self {
        let mut server = endpoint(Role::Server, streams);
        let setup = ServerSetup::new(
            vec![CertificateDer::from(SERVER_CERT.to_vec())],
            PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(SERVER_KEY.to_vec())),
            vec![ALPN.to_vec()],
        )
        .unwrap();
        server
            .listen(Listener::with_cids(setup, Box::new(Cids(0))))
            .unwrap();
        let mut client = endpoint(Role::Client, streams);
        let mut roots = RootCertStore::empty();
        roots.add(CertificateDer::from(TEST_CA.to_vec())).unwrap();
        let time = Arc::new(FixedTime(UnixTime::since_unix_epoch(Duration::from_secs(
            NOW_SECS,
        ))));
        let cs = ClientSetup::with_time(roots, vec![ALPN.to_vec()], time).unwrap();
        let odcid = [0x83, 0x94, 0xc8, 0xf0, 0x3e, 0x51, 0x57, 0x08];
        let c_conn = client
            .connect(&cs, "warp.test", b"client01", &odcid, 0)
            .unwrap();
        Self {
            client,
            server,
            c_conn,
            s_conn: None,
            client_events: vec![],
            server_events: vec![],
            c_peers: PeerStreams::default(),
            s_peers: PeerStreams::default(),
            h3c: ClientConnection::new(H3Config::default()),
            h3s: ServerConnection::new(H3Config::default()),
            now: 0,
            rng: Rng(seed),
            loss_ppm,
        }
    }

    fn wire(&mut self) {
        let up = std::mem::take(&mut self.client.tap_mut().0);
        let down = std::mem::take(&mut self.server.tap_mut().0);
        for d in up {
            if self.rng.next() % 1_000_000 >= self.loss_ppm {
                self.server.xsk_mut().backend_mut().deliver(&d);
            }
        }
        for d in down {
            if self.rng.next() % 1_000_000 >= self.loss_ppm {
                self.client.xsk_mut().backend_mut().deliver(&d);
            }
        }
    }

    /// One network step: deliver, receive, run TLS/streams, send.
    fn quic(&mut self) {
        self.wire();
        for _ in 0..8192 {
            let a = self.server.poll_and_step_quic_rx_one(self.now).unwrap();
            let b = self.client.poll_and_step_quic_rx_one(self.now).unwrap();
            if a == RxOutcome::Idle && b == RxOutcome::Idle {
                break;
            }
        }
        self.client.xsk_mut().backend_mut().step();
        self.server.xsk_mut().backend_mut().step();
        self.client.poll(self.now).unwrap();
        self.server.poll(self.now).unwrap();
        while let Some(e) = self.client.poll_connection_event() {
            self.client_events.push(e);
        }
        while let Some(e) = self.server.poll_connection_event() {
            self.server_events.push(e);
            if let ConnectionEvent::Accepted(h) = e {
                self.s_conn = Some(h);
            }
        }
        self.now += 2 * MS;
        if self.client.tap().0.is_empty()
            && self.server.tap().0.is_empty()
            && let Some(w) = [self.client.next_wake_ns(), self.server.next_wake_ns()]
                .into_iter()
                .flatten()
                .min()
        {
            // Skip ahead to the next timer (PTO, pacing), but never more
            // than 100 ms at a time: a quiet connection must not jump past
            // its idle timeout (Warp applies the peer's, RFC 9000 §10.1).
            self.now = self.now.max(w.min(self.now + 100 * MS));
        }
    }

    fn client_t(&mut self) -> WarpTransport<'_, SoftNic, Discard, Wire> {
        WarpTransport {
            endpoint: &mut self.client,
            conn: self.c_conn,
            peers: &mut self.c_peers,
            role: Role::Client,
            now_ns: self.now,
        }
    }

    #[cfg(feature = "vesper-endpoint")]
    fn server_t(&mut self) -> WarpTransport<'_, SoftNic, Discard, Wire> {
        WarpTransport {
            endpoint: &mut self.server,
            conn: self.s_conn.unwrap(),
            peers: &mut self.s_peers,
            role: Role::Server,
            now_ns: self.now,
        }
    }

    fn established(&self) -> bool {
        self.client.handshake_phase(self.c_conn) == Some(HandshakePhase::Confirmed)
    }

    /// Runs HTTP/3 on both sides and the network, serving `service`.
    fn step(&mut self, service: &Service<&'static str>) -> prism::ServeReport {
        let mut report = prism::ServeReport::default();
        if let Some(s) = self.s_conn {
            let mut t = WarpTransport {
                endpoint: &mut self.server,
                conn: s,
                peers: &mut self.s_peers,
                role: Role::Server,
                now_ns: self.now,
            };
            report = serve(
                &mut self.h3s,
                &mut t,
                service,
                &handler,
                TargetLimits::default(),
            );
        }
        let mut h3c = std::mem::replace(&mut self.h3c, ClientConnection::new(H3Config::default()));
        h3c.poll(&mut self.client_t());
        self.h3c = h3c;
        self.quic();
        report
    }

    fn send(&mut self, req: &ClientRequest) -> u64 {
        let mut h3c = std::mem::replace(&mut self.h3c, ClientConnection::new(H3Config::default()));
        let id = h3c.send_request(&mut self.client_t(), req).unwrap();
        self.h3c = h3c;
        id
    }

    fn handshake(&mut self, service: &Service<&'static str>) {
        for _ in 0..200 {
            if self.established() && self.s_conn.is_some() {
                // Let SETTINGS cross.
                for _ in 0..10 {
                    self.step(service);
                }
                return;
            }
            self.step(service);
        }
        panic!("no handshake");
    }

    fn responses(
        &mut self,
        service: &Service<&'static str>,
        n: usize,
        max_steps: usize,
    ) -> Vec<ClientResponse> {
        let mut out = Vec::new();
        for _ in 0..max_steps {
            self.step(service);
            while let Some(e) = self.h3c.poll_event() {
                match e {
                    ClientEvent::Response(r) => out.push(r),
                    e => panic!("unexpected {e:?}"),
                }
            }
            if out.len() == n {
                return out;
            }
        }
        panic!(
            "{} of {n} responses; client {:?} server {:?}",
            out.len(),
            self.h3c.error(),
            self.h3s.error()
        );
    }
}

/// Requires `x-api-key: secret` under /admin.
struct AdminGuard;
impl Middleware for AdminGuard {
    fn inspect(&self, request: &ParsedRequest) -> Flow {
        let admin = request.target().origin().is_some_and(|o| {
            o.segments()
                .first()
                .is_some_and(|s| s.as_bytes() == b"admin")
        });
        let ok = request
            .request()
            .head
            .headers("x-api-key")
            .any(|v| v == b"secret");
        if admin && !ok {
            Flow::Respond(PrismResponse::new(401, b"unauthorized".to_vec()))
        } else {
            Flow::Continue
        }
    }
}

fn service() -> Service<&'static str> {
    let mut router = Router::new(RouterLimits::default()).unwrap();
    router.insert("GET", "/", "index").unwrap();
    router.insert("GET", "/users/:id", "user").unwrap();
    router.insert("POST", "/echo", "echo").unwrap();
    router.insert("GET", "/admin/stats", "stats").unwrap();
    let mut s = Service::new(router, 4);
    s.push(Box::new(AdminGuard)).unwrap();
    s
}

/// The one handler, for HTTP/1.1 and HTTP/3 alike.
fn handler(req: &ParsedRequest, route: RouteMatch<'_, &'static str>) -> PrismResponse {
    match *route.value {
        "index" => {
            PrismResponse::new(200, b"prism index".to_vec()).header("Content-Type", b"text/plain")
        }
        "user" => {
            let id = route.param("id").and_then(|s| s.as_str()).unwrap_or("?");
            PrismResponse::new(200, format!("{{\"user\":\"{id}\"}}").into_bytes())
                .header("Content-Type", b"application/json")
        }
        "echo" => PrismResponse::new(200, req.request().body.clone()),
        "stats" => PrismResponse::new(200, b"42".to_vec()),
        _ => PrismResponse::new(500, Vec::new()),
    }
}

/// The same request through Prism's HTTP/1.1 connection codec.
fn http1(
    service: &Service<&'static str>,
    method: &str,
    path: &str,
    headers: &[(&str, &str)],
    body: &[u8],
) -> (u16, Vec<u8>) {
    let mut conn = Connection::new(ConnectionLimits::default()).unwrap();
    let mut wire = format!("{method} {path} HTTP/1.1\r\nHost: prism.test\r\n");
    for (n, v) in headers {
        wire.push_str(&format!("{n}: {v}\r\n"));
    }
    if !body.is_empty() {
        wire.push_str(&format!("Content-Length: {}\r\n", body.len()));
    }
    wire.push_str("\r\n");
    let mut bytes = wire.into_bytes();
    bytes.extend_from_slice(body);
    conn.receive(&bytes).unwrap();
    let RequestEvent::Request(inbound) = conn.poll_request() else {
        panic!("HTTP/1.1 request")
    };
    let response = answer(service, &handler, inbound.request, TargetLimits::default());
    conn.submit(inbound.id, response).unwrap();
    let out = conn.pending_output().to_vec();
    let text = String::from_utf8_lossy(&out);
    let status: u16 = text[9..12].parse().unwrap();
    let split = out.windows(4).position(|w| w == b"\r\n\r\n").unwrap() + 4;
    let body = if method == "HEAD" {
        Vec::new()
    } else {
        out[split..].to_vec()
    };
    (status, body)
}

fn request(method: &str, path: &str, headers: &[(&str, &str)], body: &[u8]) -> ClientRequest {
    ClientRequest {
        method: method.into(),
        scheme: "https".into(),
        authority: "prism.test".into(),
        path: path.into(),
        protocol: None,
        fields: headers.iter().map(|(n, v)| Field::new(*n, *v)).collect(),
        body: body.to_vec(),
    }
}

/// (method, path, fields, body).
type Case = (
    &'static str,
    &'static str,
    &'static [(&'static str, &'static str)],
    &'static [u8],
);

const CASES: &[Case] = &[
    ("GET", "/", &[], b""),
    ("GET", "/users/ada%20lovelace", &[], b""),
    (
        "POST",
        "/echo",
        &[("content-type", "application/octet-stream")],
        b"\x00\x01binary body\xff",
    ),
    ("GET", "/admin/stats", &[], b""),
    ("GET", "/admin/stats", &[("x-api-key", "secret")], b""),
    ("DELETE", "/users/7", &[], b""),
    ("GET", "/missing", &[], b""),
    ("GET", "/users/%2e%2e", &[], b""),
    ("HEAD", "/", &[], b""),
];

#[test]
fn same_handler_answers_http1_and_http3_over_warp() {
    let service = service();
    let mut net = Net::new(7, 0);
    net.handshake(&service);
    assert_eq!(
        net.client
            .connection(net.c_conn)
            .unwrap()
            .tls
            .unwrap()
            .alpn_protocol(),
        Some(ALPN)
    );
    assert!(net.h3c.peer_settings().is_some(), "server SETTINGS arrived");
    let mut ids = Vec::new();
    for (m, p, h, b) in CASES {
        ids.push(net.send(&request(m, p, h, b)));
    }
    let mut got = net.responses(&service, CASES.len(), 2_000);
    got.sort_by_key(|r| r.stream_id);
    for ((m, p, h, b), r) in CASES.iter().zip(&got) {
        let (status, body) = http1(&service, m, p, h, b);
        assert_eq!(r.head.status, status, "{m} {p}");
        assert_eq!(r.body, body, "{m} {p}");
    }
    let statuses: Vec<u16> = got.iter().map(|r| r.head.status).collect();
    assert_eq!(statuses, [200, 200, 200, 401, 200, 405, 404, 400, 200]);
    assert_eq!(got[1].body, b"{\"user\":\"ada lovelace\"}");
    let allow = got[5]
        .head
        .fields
        .iter()
        .find(|f| f.name == b"allow")
        .expect("Allow");
    assert_eq!(allow.value, b"GET, HEAD");
    assert!(
        got[8]
            .head
            .fields
            .contains(&Field::new("content-length", "11"))
    );
    assert_eq!(net.h3s.stats().requests, CASES.len() as u64);
    assert!(net.h3s.error().is_none() && net.h3c.error().is_none());
    // The server's QPACK encoder used the dynamic table across responses.
    assert!(net.h3s.encoder().stats().inserts > 0);
}

#[test]
fn http3_over_a_lossy_link() {
    let service = service();
    let mut net = Net::new(11, 50_000);
    net.handshake(&service);
    let body: Vec<u8> = (0..60_000u32).map(|i| (i * 7) as u8).collect();
    for i in 0..6 {
        net.send(&request(
            "POST",
            "/echo",
            &[("x-seq", &i.to_string())],
            &body,
        ));
    }
    let got = net.responses(&service, 6, 20_000);
    for r in got {
        assert_eq!(r.head.status, 200);
        assert_eq!(r.body, body);
    }
    assert!(net.h3s.error().is_none() && net.h3c.error().is_none());
}

#[test]
fn http3_connection_errors_reach_the_peer_as_close_codes() {
    let service = service();
    let mut net = Net::new(13, 0);
    net.handshake(&service);
    // A second client control stream is H3_STREAM_CREATION_ERROR (RFC 9114
    // §6.2.1); the server closes the QUIC connection with that code.
    let mut t = net.client_t();
    let id = t.open_uni().unwrap();
    let mut w = Vec::new();
    frame::put_varint(&mut w, frame::STREAM_CONTROL);
    Settings::default().encode(&mut w);
    assert_eq!(t.write(id, &w).unwrap(), w.len());
    let want = Code::STREAM_CREATION_ERROR;
    for _ in 0..200 {
        net.step(&service);
        if net.client.connection_error(net.c_conn).is_some() {
            break;
        }
    }
    assert_eq!(net.h3s.error().map(|e| e.code()), Some(want));
    assert_eq!(net.s_peers.closed_with(), Some(want));
    assert_eq!(
        net.server.connection_error(net.s_conn.unwrap()),
        Some(ConnectionError::Application { error_code: want.0 })
    );
    assert_eq!(
        net.client.connection_error(net.c_conn),
        Some(ConnectionError::Peer {
            error_code: want.0,
            frame_type: None
        })
    );
}

#[cfg(feature = "vesper-endpoint")]
#[path = "support/endpoint.rs"]
mod endpoint;

#[cfg(feature = "vesper-endpoint")]
#[test]
fn vesper_listener_agrees_with_hash_and_tile_lookup_after_reuse() {
    use vesper_prism_h3::endpoint::binding as tls;
    use vesper_warp_shard::{ConnState, ConnTable, ConnectionId, LANES, MAX_CID_LEN, TableConfig};

    const FULL_TILES: usize = 2;
    const CAPACITY: usize = FULL_TILES * LANES + 1;
    const SHORT_HEADER: u8 = 0x40;
    const PROTECTED_BYTES: usize = 32;
    const SLOTS: u64 = CAPACITY as u64;
    let check = |listener: &tls::Listener,
                 table: &ConnTable,
                 cid: ConnectionId,
                 expected: Option<(SlotHandle, tls::repr::ListenerSlot)>| {
        let bytes = cid.as_bytes();
        let hashed = table.lookup(bytes).unwrap();
        assert_eq!(hashed, table.lookup_cid_simd(bytes).unwrap());
        assert_eq!(hashed, table.lookup_cid_scalar(bytes).unwrap());
        let mut packet = vec![SHORT_HEADER];
        packet.extend(bytes);
        packet.extend([0x37; PROTECTED_BYTES]);
        let found = tls::listener_dispatch(listener, &packet).unwrap();
        assert_eq!(found.packet_len, packet.len() as u64);
        if let Some((slot, owner)) = expected {
            assert_eq!(hashed, Some(slot));
            assert_eq!(found.action.get(), tls::DispatchAction::DeliverPacket);
            assert_eq!(found.owner, owner);
            assert!(tls::listener_live(listener, &owner));
        } else {
            assert_eq!(hashed, None);
            assert_eq!(found.action.get(), tls::DispatchAction::ResetCandidate);
        }
    };

    for len in 1..=MAX_CID_LEN {
        let mut table = ConnTable::new(TableConfig::new(CAPACITY as u32, len as u8)).unwrap();
        let mut listener = tls::listener_new(SLOTS, SLOTS, len as u64).unwrap();
        let state = ConnState::new(ConnectionId::EMPTY, 0, u64::MAX);
        let mut entries = vec![];
        // Vary only the final octet to exercise every boundary between
        // packed words. Reverse insertion shifts the whole sorted index.
        for tag in (0..CAPACITY).rev() {
            let mut bytes = vec![0; len];
            bytes[len - 1] = tag as u8;
            let cid = ConnectionId::from_slice(&bytes).unwrap();
            let slot = table.insert(&cid, &state).unwrap();
            let owner = tls::listener_register(&mut listener, &bytes, &[]).unwrap();
            entries.push((cid, slot, owner));
        }
        for &(cid, slot, owner) in &entries {
            check(&listener, &table, cid, Some((slot, owner)));
            table.remove(slot).unwrap();
            assert!(tls::listener_release(&mut listener, &owner));
            check(&listener, &table, cid, None);
            let fresh = table.insert(&cid, &state).unwrap();
            let renewed = tls::listener_register(&mut listener, cid.as_bytes(), &[]).unwrap();
            assert_ne!(fresh, slot);
            assert_ne!(renewed, owner);
            assert!(table.remove(slot).is_err());
            assert!(!tls::listener_release(&mut listener, &owner));
            check(&listener, &table, cid, Some((fresh, renewed)));
        }
    }
}

/// Time application round trips on established connections. Neither
/// handshake nor a kernel socket is inside either timed window.
#[cfg(feature = "vesper-endpoint")]
#[test]
#[ignore = "manual optimized ABBA of the two encrypted Transport implementations"]
fn protected_stream_round_trip_abba() {
    use endpoint::wire::{STREAM_LIMIT, WINDOW};
    use std::time::Instant;
    use vesper_prism_h3::endpoint::{Cipher, ScheduledTransport};
    const EPOCHS: usize = 9;
    const ROUNDS: usize = 512;
    const WARMUP: usize = 64;
    const PAYLOAD: usize = CREDIT_WINDOW / 2;
    const SEED: u64 = 11;
    fn transfer(from: &mut ScheduledTransport, to: &mut ScheduledTransport, now: u64) {
        let mut wire = [0; endpoint::MTU];
        for _ in 0..endpoint::PKT_QUEUE {
            let n = from.send(now, &mut wire).unwrap();
            if n == 0 {
                return;
            }
            to.receive(&mut wire[..n], now).unwrap();
        }
        panic!("candidate did not drain");
    }
    fn check(t: &mut dyn Transport, id: u64, data: &[u8; PAYLOAD]) {
        let mut out = [0; PAYLOAD];
        let read = t.read(id, &mut out).unwrap();
        assert_eq!((read.len, read.fin), (PAYLOAD, false));
        assert_eq!(&out, data);
    }
    let cfg = StreamConfig {
        max_streams_bidi: STREAM_LIMIT,
        max_streams_uni: STREAM_LIMIT,
        stream_window: WINDOW as u32,
        send_buffer: WINDOW as u32,
        conn_window: WINDOW * STREAM_LIMIT,
        ..StreamConfig::default()
    };
    let mut a = Net::with_streams(SEED, 0, cfg);
    let mut b = endpoint::Pair::new(Cipher::Aes128Gcm);
    for _ in 0..SETTLE_STEPS {
        a.quic();
        b.step();
    }
    assert!(a.established() && b.client.ready());
    let id = a.client_t().open_bidi().unwrap();
    assert_eq!(b.client.open_bidi().unwrap(), id);
    let mut baseline = |data: &[u8; PAYLOAD]| {
        assert_eq!(a.client_t().write(id, data).unwrap(), PAYLOAD);
        // The tap delivers a submitted packet on the following poll.
        a.quic();
        a.quic();
        check(&mut a.server_t(), id, data);
        assert_eq!(a.server_t().write(id, data).unwrap(), PAYLOAD);
        a.quic();
        a.quic();
        check(&mut a.client_t(), id, data);
        while a
            .client
            .streams_mut(a.c_conn)
            .unwrap()
            .poll_event()
            .is_some()
        {}
        while a
            .server
            .streams_mut(a.s_conn.unwrap())
            .unwrap()
            .poll_event()
            .is_some()
        {}
    };
    let mut candidate = |data: &[u8; PAYLOAD]| {
        assert_eq!(b.client.write(id, data).unwrap(), PAYLOAD);
        b.now += MS;
        transfer(&mut b.client, &mut b.server, b.now);
        check(&mut b.server, id, data);
        assert_eq!(b.server.write(id, data).unwrap(), PAYLOAD);
        b.now += MS;
        transfer(&mut b.server, &mut b.client, b.now);
        check(&mut b.client, id, data);
        while b.client.poll_stream_event().is_some() {}
        while b.server.poll_stream_event().is_some() {}
    };
    for i in 0..WARMUP {
        baseline(&[i as u8; PAYLOAD]);
        candidate(&[i as u8; PAYLOAD]);
    }
    let measure = |round: &mut dyn FnMut(&[u8; PAYLOAD])| {
        let start = Instant::now();
        for i in 0..ROUNDS {
            round(&[i as u8; PAYLOAD]);
        }
        start.elapsed().as_nanos() as f64 / ROUNDS as f64
    };
    let mut rust = [0.; EPOCHS];
    let mut vesper = [0.; EPOCHS];
    let mut ratios = [0.; EPOCHS];
    for i in 0..EPOCHS {
        let a1 = measure(&mut baseline);
        let b1 = measure(&mut candidate);
        let b2 = measure(&mut candidate);
        let a2 = measure(&mut baseline);
        rust[i] = (a1 + a2) / 2.;
        vesper[i] = (b1 + b2) / 2.;
        ratios[i] = vesper[i] / rust[i];
    }
    let median = |mut values: [f64; EPOCHS]| {
        values.sort_by(f64::total_cmp);
        values[EPOCHS / 2]
    };
    println!(
        "{EPOCHS} epochs, {ROUNDS} round trips per leg, {PAYLOAD} bytes per direction, Rust {:.0} ns, Vesper {:.0} ns, paired median {:.3}x",
        median(rust),
        median(vesper),
        median(ratios),
    );
}

#[cfg(feature = "vesper-endpoint")]
#[test]
fn same_handler_over_vesper_endpoint() {
    use vesper_prism_h3::endpoint::Cipher;
    const POLLS: usize = 2_000;
    let service = service();
    for cipher in [
        Cipher::Aes128Gcm,
        Cipher::Aes256Gcm,
        Cipher::ChaCha20Poly1305,
    ] {
        let mut first = endpoint::Pair::new(cipher);
        let resumed = first.reconnect(cipher, false);
        let expired = first.reconnect(cipher, true);
        for mut net in [first, resumed, expired] {
            let mut client = ClientConnection::new(H3Config::default());
            let mut server = ServerConnection::new(H3Config::default());
            let mut sent = false;
            let mut responses = vec![];
            for _ in 0..POLLS {
                client.poll(&mut net.client);
                serve(
                    &mut server,
                    &mut net.server,
                    &service,
                    &handler,
                    TargetLimits::default(),
                );
                net.step();
                if !sent && client.peer_settings().is_some() {
                    for (m, p, h, b) in CASES {
                        client
                            .send_request(&mut net.client, &request(m, p, h, b))
                            .unwrap();
                    }
                    sent = true;
                }
                while let Some(event) = client.poll_event() {
                    match event {
                        ClientEvent::Response(r) => responses.push(r),
                        other => panic!("unexpected {other:?}"),
                    }
                }
                if responses.len() == CASES.len() {
                    break;
                }
            }
            assert!(server.error().is_none() && client.error().is_none());
            assert_eq!(responses.len(), CASES.len());
            responses.sort_by_key(|r| r.stream_id);
            for ((m, p, h, b), response) in CASES.iter().zip(responses) {
                let (status, body) = http1(&service, m, p, h, b);
                assert_eq!(response.head.status, status, "{m} {p}");
                assert_eq!(response.body, body, "{m} {p}");
            }
            assert!(server.encoder().stats().inserts > 0);
        }
    }
}

#[cfg(feature = "vesper-endpoint")]
#[test]
fn resumed_connection_reports_each_token_frame_and_validated_path() {
    use vesper_prism_h3::endpoint::{Cipher, ConnectionEvent as Lifecycle, ScheduledTransport};
    let cipher = Cipher::Aes128Gcm;
    let mut first = endpoint::Pair::new(cipher);
    let mut next = first.reconnect(cipher, false);
    let drain = |peer: &mut ScheduledTransport| {
        std::iter::from_fn(|| peer.poll_connection_event()).collect::<Vec<_>>()
    };
    assert_eq!(
        drain(&mut first.client),
        [
            Lifecycle::Retried,
            Lifecycle::HandshakeComplete,
            Lifecycle::HandshakeConfirmed,
            // Both PTO probes carry NEW_TOKEN after the fixture drops the first send.
            Lifecycle::TokenStored,
            Lifecycle::TokenStored
        ]
    );
    assert_eq!(
        drain(&mut next.client),
        [
            Lifecycle::HandshakeComplete,
            Lifecycle::HandshakeConfirmed,
            Lifecycle::PathValidated
        ]
    );
    assert_eq!(
        drain(&mut next.server),
        [
            Lifecycle::Accepted,
            Lifecycle::HandshakeComplete,
            Lifecycle::HandshakeConfirmed,
            Lifecycle::PeerMigrated,
            Lifecycle::PathValidated
        ]
    );
    next.step();
    assert!(drain(&mut next.client).is_empty());
    assert!(drain(&mut next.server).is_empty());
}

#[cfg(feature = "vesper-endpoint")]
#[test]
fn vesper_endpoint_delivers_transport_events_and_credit() {
    use vesper_prism_h3::{
        endpoint::{Cipher, StreamEvent},
        transport::TransportError,
    };
    const REUSES: usize = 96;
    const RESET: Code = Code::REQUEST_CANCELLED;
    let mut net = endpoint::Pair::new(Cipher::Aes128Gcm);
    let max = net.client.max_datagram_size().unwrap();
    assert_eq!(
        net.client.send_datagram(&vec![0; max + 1]),
        Err(TransportError::TooLarge)
    );
    net.client.send_datagram(&[]).unwrap();
    assert_eq!(net.client.send_datagram(&[]), Err(TransportError::NotReady));
    net.step();
    assert_eq!(net.server.recv_datagram(), Some(vec![]));
    assert_eq!(net.server.recv_datagram(), None);
    for _ in 0..REUSES {
        let id = net.client.open_uni().unwrap();
        assert_eq!(
            net.client.read(id, &mut []),
            Err(TransportError::UnknownStream)
        );
        assert_eq!(net.client.write(id, b"a").unwrap(), 1);
        net.client.finish(id).unwrap();
        net.step();
        assert_eq!(net.server.accept(), Some(id));
        let mut buf = [0; 1];
        let r = net.server.read(id, &mut buf).unwrap();
        assert_eq!((r.len, r.fin, &buf), (1, true, b"a"));
        net.step();
    }
    // No polling during the reuse sweep. The queue retains its oldest
    // notifications even as closed stream slots are recycled.
    let capacity = StreamConfig::default().event_capacity;
    let per_stream = 2;
    assert_eq!(
        net.server.dropped_stream_events(),
        (REUSES * per_stream - capacity) as u64
    );
    for ordinal in 0..capacity / per_stream {
        let id = vesper_warp::stream::stream_id(Role::Client, true, ordinal as u64);
        assert_eq!(
            net.server.poll_stream_event(),
            Some(StreamEvent::Opened(id))
        );
        assert_eq!(
            net.server.poll_stream_event(),
            Some(StreamEvent::Readable(id))
        );
    }
    assert_eq!(net.server.poll_stream_event(), None);
    let id = net.client.open_bidi().unwrap();
    assert_eq!(net.client.write(id, b"x").unwrap(), 1);
    net.step();
    assert_eq!(net.server.accept(), Some(id));
    assert_eq!(
        net.server.poll_stream_event(),
        Some(StreamEvent::Opened(id))
    );
    assert_eq!(
        net.server.poll_stream_event(),
        Some(StreamEvent::Readable(id))
    );
    net.server.stop_sending(id, RESET);
    net.step();
    assert_eq!(
        net.client.write(id, b"y"),
        Err(TransportError::Reset(RESET.0))
    );
    assert_eq!(net.client.finish(id), Err(TransportError::Reset(RESET.0)));
    net.step();
    assert_eq!(
        net.server.read(id, &mut [0; 1]),
        Err(TransportError::Reset(RESET.0))
    );
    net.client.close(Code::NO_ERROR);
    assert_eq!(net.client.open_bidi(), Err(TransportError::Closed));
}

#[cfg(feature = "vesper-endpoint")]
#[test]
fn vesper_stream_notifications_rearm_when_reads_release_credit() {
    use endpoint::wire::WINDOW;
    use vesper_prism_h3::endpoint::{Cipher, StreamEvent::*};
    let mut net = endpoint::Pair::new(Cipher::Aes128Gcm);
    let implicit = net.client.open_bidi().unwrap();
    let id = net.client.open_bidi().unwrap();
    let data = [1; WINDOW as usize + 1];
    let mut out = [0; WINDOW as usize];
    assert_eq!(net.client.write(id, &data).unwrap(), out.len());
    net.step();
    for event in [Opened(implicit), Opened(id), Readable(id)] {
        assert_eq!(net.server.poll_stream_event(), Some(event));
    }
    assert_eq!(net.server.poll_stream_event(), None);
    // Even after an ACK the sender has no remaining stream credit.
    net.step();
    assert_eq!(net.client.poll_stream_event(), None);
    assert_eq!(net.server.read(id, &mut out).unwrap().len, out.len());
    net.step();
    assert_eq!(net.client.poll_stream_event(), Some(Writable(id)));
    assert_eq!(net.client.poll_stream_event(), None);
    net.client.finish(id).unwrap();
    net.step();
    assert_eq!(net.server.poll_stream_event(), Some(Readable(id)));
    assert!(net.server.read(id, &mut out).unwrap().fin);
    // FIN can be the first packet after the peer piggybacked the
    // previous ACK on MAX_STREAM_DATA. Allow the negotiated ACK delay.
    let delay = vesper_prism_h3::endpoint::binding::params_default().max_ack_delay_ms;
    for _ in 0..=delay {
        net.step();
    }
    assert_eq!(net.client.poll_stream_event(), Some(Finished(id)));
    assert_eq!(net.client.poll_stream_event(), None);
}

#[cfg(feature = "vesper-endpoint")]
#[test]
fn vesper_endpoint_matches_warp_priority_order_after_reprioritization() {
    use vesper_prism_h3::endpoint::Cipher;
    use vesper_warp::stream::{PacketFrames, Priority, SentFrame, StreamSet};
    const STREAMS: usize = 5;
    use endpoint::MTU;
    let mut net = endpoint::Pair::new(Cipher::Aes128Gcm);
    net.step();
    let cfg = StreamConfig::default();
    let mut reference = StreamSet::new(Role::Client, cfg, cfg.local_params()).unwrap();
    let ids: [_; STREAMS] = std::array::from_fn(|_| {
        let id = net.client.open_bidi().unwrap();
        assert_eq!(id, reference.open(false).unwrap());
        id
    });
    for (pn, priorities) in [
        [(4, true), (1, false), (4, true), (1, false), (0, true)],
        [(3, true), (3, true), (3, true), (3, true), (3, true)],
        [(7, false), (3, true), (1, false), (0, false), (7, true)],
    ]
    .into_iter()
    .enumerate()
    {
        for (&id, (urgency, incremental)) in ids.iter().zip(priorities).rev() {
            assert_eq!(net.client.write(id, b"x").unwrap(), 1);
            assert_eq!(reference.write(id, b"x").unwrap(), 1);
            net.client.set_priority(id, urgency, incremental);
            reference
                .set_priority(
                    id,
                    Priority {
                        urgency,
                        incremental,
                    },
                )
                .unwrap();
        }
        let mut record = PacketFrames::default();
        assert!(reference.fill(&mut [0; MTU], &mut record) > 0);
        let expected: Vec<_> = record
            .frames()
            .iter()
            .filter_map(|frame| match frame {
                SentFrame::Stream { stream_id, .. } => Some(*stream_id),
                _ => None,
            })
            .collect();
        assert_eq!(expected.len(), STREAMS);
        reference.commit(pn as u64, &record);
        let mut received = vec![];
        while net.packet(true, &mut || false) {
            for id in ids {
                let mut b = [0];
                if let Ok(r) = net.server.read(id, &mut b)
                    && r.len > 0
                {
                    assert_eq!(&b, b"x");
                    received.push(id);
                }
            }
        }
        assert_eq!(received, expected);
        reference.on_packet_acked(pn as u64);
        net.step();
    }
}

#[cfg(feature = "vesper-endpoint")]
#[test]
fn vesper_endpoint_keeps_pending_fin_until_ack_and_discards_unsent_reset_data() {
    use endpoint::{MTU, PKT_QUEUE as POLLS};
    use vesper_prism_h3::{endpoint::Cipher, transport::TransportError};
    let mut net = endpoint::Pair::new(Cipher::Aes128Gcm);
    net.step();
    let id = net.client.open_uni().unwrap();
    let payload = b"terminal";
    assert_eq!(net.client.write(id, payload).unwrap(), payload.len());
    net.client.finish(id).unwrap();
    let mut dropped = 0;
    for _ in 0..POLLS {
        if net.client.send(net.now, &mut [0; MTU]).unwrap() == 0 {
            break;
        }
        dropped += 1;
    }
    assert!(dropped > 0);
    assert_eq!(net.client.finish(id), Ok(()));
    assert_eq!(net.server.accept(), None);
    for _ in 0..POLLS {
        let deadline = net.client.deadline().min(net.server.deadline());
        assert_ne!(deadline, u64::MAX);
        net.now = net.now.max(deadline);
        net.step();
        if net.server.accept() == Some(id) {
            break;
        }
    }
    let mut bytes = [0; MTU];
    let r = net.server.read(id, &mut bytes).unwrap();
    assert!(r.fin);
    assert_eq!(&bytes[..r.len], payload);
    for _ in 0..POLLS {
        net.step();
    }
    assert_eq!(net.client.finish(id), Err(TransportError::UnknownStream));
    let id = net.client.open_uni().unwrap();
    assert_eq!(net.client.write(id, payload).unwrap(), payload.len());
    net.client.reset(id, Code::REQUEST_CANCELLED);
    net.step();
    assert_eq!(net.server.accept(), Some(id));
    assert_eq!(
        net.server.read(id, &mut bytes),
        Err(TransportError::Reset(Code::REQUEST_CANCELLED.0))
    );
    assert_eq!(
        net.server.read(id, &mut bytes),
        Err(TransportError::UnknownStream)
    );
}

#[cfg(feature = "vesper-endpoint")]
#[test]
fn vesper_endpoint_stream_events_match_warp() {
    use vesper_prism_h3::endpoint::StreamEvent as Event;
    use vesper_prism_h3::endpoint::{Cipher, CloseReason, ConnectionPhase};
    use vesper_warp::stream::StreamEvent as Oracle;
    fn normalize(event: Oracle) -> Event {
        match event {
            Oracle::Opened(id) => Event::Opened(id),
            Oracle::Readable(id) => Event::Readable(id),
            Oracle::Writable(id) => Event::Writable(id),
            Oracle::Finished(id) => Event::Finished(id),
            Oracle::Reset {
                stream_id,
                error_code,
            } => Event::PeerReset {
                stream_id,
                error_code,
            },
            Oracle::StopSending {
                stream_id,
                error_code,
            } => Event::PeerStopSending {
                stream_id,
                error_code,
            },
        }
    }
    const POLLS: usize = 200;
    const DELIVERY_POLLS: usize = 8;
    const SEED: u64 = 19;
    let mut warp = Net::new(SEED, 0);
    for _ in 0..POLLS {
        if warp.established() && warp.s_conn.is_some() {
            break;
        }
        warp.quic();
    }
    assert!(warp.established() && warp.s_conn.is_some());
    let mut net = endpoint::Pair::new(Cipher::Aes128Gcm);
    use vesper_prism_h3::endpoint::ConnectionEvent as Lifecycle;
    let expected = |e: &ConnectionEvent| match e {
        ConnectionEvent::Accepted(_) => Lifecycle::Accepted,
        ConnectionEvent::HandshakeComplete(_) => Lifecycle::HandshakeComplete,
        ConnectionEvent::HandshakeConfirmed(_) => Lifecycle::HandshakeConfirmed,
        ConnectionEvent::NewToken(_) => Lifecycle::TokenStored,
        _ => panic!("unexpected handshake event {e:?}"),
    };
    // The Rust fixture issues a token upon handshake confirmation.
    let addr = net.wire.a.local_addr().unwrap();
    let std::net::SocketAddr::V4(addr) = addr else {
        unreachable!()
    };
    assert!(
        net.server
            .issue_token(&[0x72; 32], &addr.ip().octets(), addr.port(), net.now)
            .unwrap()
    );
    net.step();
    assert!(!net.client.take_token().is_empty());
    // The scheduled fixture above additionally demands a stateless Retry.
    assert_eq!(net.client.poll_connection_event(), Some(Lifecycle::Retried));
    for (peer, events) in [
        (&mut net.client, &warp.client_events),
        (&mut net.server, &warp.server_events),
    ] {
        assert!(!events.is_empty());
        for event in events {
            assert_eq!(peer.poll_connection_event(), Some(expected(event)));
        }
        assert_eq!(peer.poll_connection_event(), None);
        assert_eq!(peer.dropped_connection_events(), 0);
    }
    let pump = |warp: &mut Net, net: &mut endpoint::Pair| {
        for _ in 0..DELIVERY_POLLS {
            warp.quic();
            net.step();
        }
    };
    let send = |t: &mut dyn Transport| {
        let bidi = t.open_bidi().unwrap();
        let uni = t.open_uni().unwrap();
        let unknown = t.read(uni, &mut []);
        let tx = t.write(bidi, b"request");
        let side = t.write(uni, b"side channel");
        t.finish(uni).unwrap();
        t.finish(uni).unwrap();
        (bidi, uni, unknown, tx, side)
    };
    let expected = send(&mut warp.client_t());
    assert_eq!(send(&mut net.client), expected);
    let (bidi, uni, ..) = expected;
    pump(&mut warp, &mut net);
    let receive = |t: &mut dyn Transport| {
        let ids = [t.accept(), t.accept(), t.accept()];
        let mut b = [0; 32];
        let mut request = [0; 32];
        let first = t.read(uni, &mut b[..1]);
        let last = t.read(uni, &mut b[1..]);
        let body = t.read(bidi, &mut request);
        t.stop_sending(bidi, Code::REQUEST_CANCELLED);
        t.stop_sending(bidi, Code::INTERNAL_ERROR);
        t.write(bidi, b"response").unwrap();
        t.finish(bidi).unwrap();
        (ids, b, first, last, body, request)
    };
    let expected = receive(&mut warp.server_t());
    assert_eq!(expected.0, [Some(uni), Some(bidi), None]);
    assert_eq!(receive(&mut net.server), expected);
    pump(&mut warp, &mut net);
    let finish = |t: &mut dyn Transport| {
        let mut response = [0; 32];
        let more = t.write(bidi, b"ignored");
        let finish = t.finish(bidi);
        let body = t.read(bidi, &mut response);
        (more, finish, body, response)
    };
    assert_eq!(finish(&mut net.client), finish(&mut warp.client_t()));
    pump(&mut warp, &mut net);
    assert_eq!(
        net.server.read(bidi, &mut []),
        warp.server_t().read(bidi, &mut [])
    );
    for (peer, streams) in [
        (
            &mut net.client,
            warp.client.streams_mut(warp.c_conn).unwrap(),
        ),
        (
            &mut net.server,
            warp.server.streams_mut(warp.s_conn.unwrap()).unwrap(),
        ),
    ] {
        let oracle: Vec<_> = std::iter::from_fn(|| streams.poll_event().map(normalize)).collect();
        let actual: Vec<_> = std::iter::from_fn(|| peer.poll_stream_event()).collect();
        assert!(!oracle.is_empty());
        assert_eq!(actual, oracle);
        assert_eq!(peer.dropped_stream_events(), 0);
    }
    let close = Code::STREAM_CREATION_ERROR;
    warp.server_t().close(close);
    net.server.close(close);
    net.server.close(Code::NO_ERROR);
    assert_eq!(warp.s_peers.closed_with(), Some(close));
    assert_eq!(net.server.close_reason(), CloseReason::Application(close.0));
    assert_eq!(net.server.connection_phase(), ConnectionPhase::Closing);
    for _ in 0..POLLS {
        warp.quic();
        if warp.client.connection_error(warp.c_conn).is_some() {
            break;
        }
    }
    net.step();
    assert_eq!(
        warp.client.connection_error(warp.c_conn),
        Some(ConnectionError::Peer {
            error_code: close.0,
            frame_type: None
        })
    );
    assert_eq!(
        net.client.close_reason(),
        CloseReason::PeerApplication(close.0)
    );
    assert_eq!(net.client.connection_phase(), ConnectionPhase::PeerDraining);
    for side in [&mut net.client, &mut net.server] {
        let reason = side.close_reason();
        let deadline = side.deadline();
        assert_ne!(deadline, u64::MAX);
        side.timeout(deadline).unwrap();
        assert_eq!(side.connection_phase(), ConnectionPhase::Terminated);
        assert_eq!(side.close_reason(), reason);
        assert_eq!(
            side.poll_connection_event(),
            Some(Lifecycle::ConnectionClosed)
        );
        assert_eq!(side.poll_connection_event(), None);
    }
}

#[cfg(feature = "vesper-endpoint")]
#[test]
fn vesper_endpoint_transport_close_idle_and_stateless_reset() {
    use endpoint::wire::{MAX_IDLE_MS, MTU};
    use vesper_prism_h3::endpoint::{Cipher, CloseReason, ConnectionPhase, binding};
    const FLOW_CONTROL: u64 = 3;
    const STREAM_FRAME: u64 = 8;
    const TOKEN_KEY: &[u8] = &[0x52; 32];
    const ALIAS: &[u8] = b"server02";
    let mut net = endpoint::Pair::new(Cipher::Aes128Gcm);
    net.server
        .transport_close(FLOW_CONTROL, STREAM_FRAME)
        .unwrap();
    net.step();
    assert_eq!(
        net.server.close_reason(),
        CloseReason::LocalTransport {
            code: FLOW_CONTROL,
            frame_type: STREAM_FRAME
        }
    );
    assert_eq!(
        net.client.close_reason(),
        CloseReason::PeerTransport {
            code: FLOW_CONTROL,
            frame_type: STREAM_FRAME
        }
    );
    let mut net = endpoint::Pair::new(Cipher::Aes128Gcm);
    net.step();
    let secret = binding::reset_secret(TOKEN_KEY, ALIAS).unwrap();
    net.server.issue_id(ALIAS, &secret).unwrap();
    net.step();
    let mut packet = [0; MTU];
    let n = binding::stateless_reset(TOKEN_KEY, ALIAS, MTU as u64, &mut packet).unwrap() as usize;
    assert!(!net.server.accept_reset(&packet[..n]));
    assert!(net.client.accept_reset(&packet[..n]));
    assert_eq!(net.client.close_reason(), CloseReason::StatelessReset);
    assert_eq!(net.client.connection_phase(), ConnectionPhase::Terminated);
    assert_eq!(net.client.send(net.now, &mut packet).unwrap(), 0);
    assert_eq!(net.server.close_reason(), CloseReason::Active);
    let idle = net.now + MAX_IDLE_MS * MS;
    net.server.timeout(idle).unwrap();
    assert_eq!(net.server.close_reason(), CloseReason::IdleTimeout);
    assert_eq!(net.server.connection_phase(), ConnectionPhase::TimedOut);
    assert_eq!(net.server.send(idle, &mut packet).unwrap(), 0);
    for side in [&mut net.client, &mut net.server] {
        let events = std::iter::from_fn(|| side.poll_connection_event()).collect::<Vec<_>>();
        assert_eq!(
            events.last(),
            Some(&binding::ConnectionEvent::ConnectionClosed)
        );
        assert_eq!(side.poll_connection_event(), None);
    }
}

#[cfg(feature = "vesper-endpoint")]
#[test]
fn vesper_endpoint_lossy_service_and_close_match_warp() {
    use vesper_prism_h3::endpoint::{Cipher, CloseReason};
    const SEED: u64 = 11;
    const LOSS_PPM: u64 = 50_000;
    const MILLION: u64 = 1_000_000;
    const BODY: u32 = 60_000;
    const REQUESTS: usize = 6;
    const POLLS: usize = 20_000;
    let mut legacy = Net::new(SEED, LOSS_PPM);
    let service = service();
    legacy.handshake(&service);
    let body: Vec<u8> = (0..BODY).map(|i| (i * 7) as u8).collect();
    let requests: Vec<_> = (0..REQUESTS)
        .map(|i| request("POST", "/echo", &[("x-seq", &i.to_string())], &body))
        .collect();
    for req in &requests {
        legacy.send(req);
    }
    let mut expected = legacy.responses(&service, REQUESTS, POLLS);
    expected.sort_by_key(|r| r.stream_id);
    let mut net = endpoint::Pair::new(Cipher::Aes128Gcm);
    const UPDATE_EVERY: u64 = 16;
    net.client.set_key_update_interval(UPDATE_EVERY);
    net.server.set_key_update_interval(UPDATE_EVERY);
    let mut client = ClientConnection::new(H3Config::default());
    let mut server = ServerConnection::new(H3Config::default());
    let mut sent = false;
    let mut received = Vec::new();
    let mut rng = Rng(SEED);
    let mut loss = 0;
    for _ in 0..POLLS {
        client.poll(&mut net.client);
        serve(
            &mut server,
            &mut net.server,
            &service,
            &handler,
            TargetLimits::default(),
        );
        if !sent && client.peer_settings().is_some() {
            for req in &requests {
                client.send_request(&mut net.client, req).unwrap();
            }
            sent = true;
        }
        net.step_with_loss(&mut || {
            let discard = rng.next() % MILLION < LOSS_PPM;
            loss += usize::from(discard);
            discard
        });
        while let Some(event) = client.poll_event() {
            match event {
                ClientEvent::Response(r) => received.push(r),
                other => panic!("unexpected {other:?}"),
            }
        }
        if received.len() == REQUESTS {
            break;
        }
    }
    assert!(loss > 0);
    for ep in [&net.client, &net.server] {
        assert!(ep.send_generation() > 1 && ep.recv_generation() > 1);
    }
    assert_eq!(received.len(), expected.len());
    assert!(server.error().is_none() && client.error().is_none());
    received.sort_by_key(|r| r.stream_id);
    for (actual, want) in received.iter().zip(expected) {
        assert_eq!(actual.stream_id, want.stream_id);
        assert_eq!(actual.head, want.head);
        assert_eq!(actual.body, want.body);
    }
    let id = net.client.open_uni().unwrap();
    let mut duplicate = vec![];
    frame::put_varint(&mut duplicate, frame::STREAM_CONTROL);
    Settings::default().encode(&mut duplicate);
    assert_eq!(net.client.write(id, &duplicate).unwrap(), duplicate.len());
    for _ in 0..POLLS {
        serve(
            &mut server,
            &mut net.server,
            &service,
            &handler,
            TargetLimits::default(),
        );
        net.step();
        if net.client.close_reason() != CloseReason::Active {
            break;
        }
    }
    let close = Code::STREAM_CREATION_ERROR;
    assert_eq!(server.error().map(|e| e.code()), Some(close));
    assert_eq!(net.server.close_reason(), CloseReason::Application(close.0));
    assert_eq!(
        net.client.close_reason(),
        CloseReason::PeerApplication(close.0)
    );
}

#[cfg(feature = "vesper-endpoint")]
#[test]
fn vesper_endpoint_drops_duplicate_packets_across_reordering() {
    use vesper_prism_h3::endpoint::Cipher;
    let mut net = endpoint::Pair::new(Cipher::Aes128Gcm);
    net.step();
    let mut packets = vec![];
    for payload in [b"first".as_slice(), b"second"] {
        net.client.send_datagram(payload).unwrap();
        for _ in 0..endpoint::PKT_QUEUE {
            let mut packet = [0; endpoint::MTU];
            let n = net.client.send(net.now, &mut packet).unwrap();
            if n == 0 {
                break;
            }
            packets.push(packet[..n].to_vec());
        }
    }
    assert!(packets.len() >= 2);
    for packet in packets.iter().rev() {
        net.server.receive(&mut packet.clone(), net.now).unwrap();
    }
    assert_eq!(
        net.server.recv_datagram().as_deref(),
        Some(b"second".as_slice())
    );
    assert_eq!(
        net.server.recv_datagram().as_deref(),
        Some(b"first".as_slice())
    );
    let deadline = net.server.deadline();
    for packet in &mut packets {
        net.server.receive(packet, net.now + 1).unwrap();
    }
    assert_eq!(net.server.recv_datagram(), None);
    assert_eq!(net.server.deadline(), deadline);
    net.step();
    for packet in &mut packets {
        net.server.receive(packet, net.now).unwrap();
    }
    assert_eq!(net.server.recv_datagram(), None);
}

#[cfg(feature = "vesper-endpoint")]
#[test]
fn vesper_endpoint_bbr_arms_the_next_datagram_deadline() {
    use vesper_prism_h3::endpoint::Cipher;
    let mut net = endpoint::Pair::new(Cipher::Aes256Gcm);
    for _ in 0..SETTLE_STEPS {
        net.step();
    }
    net.client.send_datagram(b"first").unwrap();
    assert!(net.packet(true, &mut || false));
    assert_eq!(
        net.server.recv_datagram().as_deref(),
        Some(b"first".as_slice())
    );
    let after_send = net.client.bbr(net.now).unwrap();
    let launch = after_send.next_edt_ns;
    assert!(launch > net.now);
    net.client.send_datagram(b"second").unwrap();
    assert!(!net.packet(true, &mut || false));
    assert_eq!(net.client.deadline(), launch);
    assert_eq!(
        net.client.bbr(net.now).unwrap().inflight,
        after_send.inflight
    );
    net.now = launch;
    net.client.timeout(net.now).unwrap();
    assert!(net.packet(true, &mut || false));
    assert_eq!(
        net.server.recv_datagram().as_deref(),
        Some(b"second".as_slice())
    );
    for _ in 0..SETTLE_STEPS {
        net.step();
    }
    assert_eq!(net.client.bbr(net.now).unwrap().inflight, 0);
}

#[cfg(feature = "vesper-endpoint")]
#[test]
fn unknown_server_address_does_not_consume_the_packet_number() {
    use vesper_prism_h3::endpoint::{
        Cipher, RouteError,
        binding::ScheduledReceiveFromError::vesper__warp_2tls__ids__RouteError as Route,
    };
    const UNKNOWN: u64 = 3;
    let mut net = endpoint::Pair::new(Cipher::Aes128Gcm);
    for _ in 0..SETTLE_STEPS {
        net.step();
    }
    net.server.send_datagram(b"verified").unwrap();
    let mut bytes = [0; endpoint::MTU];
    let len = net.server.send(net.now, &mut bytes).unwrap();
    let wire = &mut bytes[..len];
    assert!(matches!(
        net.client.receive_from(wire, UNKNOWN, false, net.now),
        Err(Route(RouteError::UnknownDestination))
    ));
    assert_eq!(net.client.recv_datagram(), None);
    net.client.receive(wire, net.now).unwrap();
    assert_eq!(
        net.client.recv_datagram().as_deref(),
        Some(b"verified".as_slice())
    );
}

#[cfg(feature = "vesper-endpoint")]
#[test]
fn nat_rebinding_rechecks_mtu_keeps_bbr_and_ignores_a_late_old_path() {
    use vesper_prism_h3::endpoint::{Cipher, ConnectionEvent};
    const REBOUND: u64 = 1;
    let mut net = endpoint::Pair::new(Cipher::Aes256Gcm);
    for _ in 0..SETTLE_STEPS {
        net.step();
    }
    while net.server.poll_connection_event().is_some() {}
    let prior = net.server.bbr(net.now).unwrap().delivered;
    assert!(prior > 0);
    let original = net.server.current_path();
    let mut old = [0; endpoint::MTU];
    let mut fresh = [0; endpoint::MTU];
    net.client.send_datagram(b"first").unwrap();
    let first = net.client.send(net.now, &mut old).unwrap();
    net.now += MS;
    net.client.send_datagram(b"second").unwrap();
    let second = net.client.send(net.now, &mut fresh).unwrap();
    assert!(first > 0 && second > 0);
    net.server
        .receive_from(&mut fresh[..second], REBOUND, true, net.now)
        .unwrap();
    assert_eq!(
        net.server.recv_datagram().as_deref(),
        Some(b"second".as_slice())
    );
    assert_eq!(
        net.server.poll_connection_event(),
        Some(ConnectionEvent::PeerMigrated)
    );
    let mut buf = [0; endpoint::MTU];
    for padded in [false, true] {
        net.now += MS;
        let probe = net.server.send_to(net.now, &mut buf).unwrap();
        assert_eq!(probe.path, REBOUND);
        assert!(probe.len > 0);
        assert_eq!(probe.len == endpoint::MTU as u64, padded);
        net.client
            .receive(&mut buf[..probe.len as usize], net.now)
            .unwrap();
        net.now += MS;
        let len = net.client.send(net.now, &mut buf).unwrap();
        assert!(len > 0);
        net.server
            .receive_from(&mut buf[..len], REBOUND, true, net.now)
            .unwrap();
        assert_eq!(
            net.server.current_path(),
            if padded { REBOUND } else { original }
        );
    }
    assert_eq!(
        net.server.poll_connection_event(),
        Some(ConnectionEvent::PathValidated)
    );
    net.server
        .receive_from(&mut old[..first], original, true, net.now)
        .unwrap();
    assert_eq!(
        net.server.recv_datagram().as_deref(),
        Some(b"first".as_slice())
    );
    assert_eq!(net.server.current_path(), REBOUND);
    assert_eq!(net.server.poll_connection_event(), None);
    assert!(net.server.bbr(net.now).unwrap().delivered >= prior);
}

#[cfg(feature = "vesper-endpoint")]
#[test]
fn vesper_endpoint_retires_the_previous_receive_key_on_time() {
    use vesper_prism_h3::endpoint::{
        Cipher, ScheduledTransport,
        binding::ScheduledReceiveError::vesper__warp_2crypto__WcErr as Crypto,
        binding::vesper__warp_2crypto__WcErr::KeyRetired,
    };
    let mut net = endpoint::Pair::new(Cipher::ChaCha20Poly1305);
    net.client.send_datagram(b"prime").unwrap();
    for _ in 0..SETTLE_STEPS {
        net.step();
    }
    assert_eq!(
        net.server.recv_datagram().as_deref(),
        Some(b"prime".as_slice())
    );
    assert!(net.client.key_update_permitted());
    let now = net.now;
    let packet = |client: &mut ScheduledTransport, data: &[u8]| {
        client.send_datagram(data).unwrap();
        let mut packet = [0; endpoint::MTU];
        let n = client.send(now, &mut packet).unwrap();
        assert_ne!(n, 0);
        packet[..n].to_vec()
    };
    let mut early = packet(&mut net.client, b"within");
    let mut late = packet(&mut net.client, b"outside");
    net.client.initiate_key_update().unwrap();
    assert!(!net.client.key_update_permitted());
    assert!(net.client.initiate_key_update().is_err());
    let mut next = packet(&mut net.client, b"current");
    net.server.receive(&mut next, now).unwrap();
    assert_eq!(net.server.recv_generation(), 1);
    assert_eq!(net.server.send_generation(), 1);
    net.server.receive(&mut early, now).unwrap();
    assert_eq!(
        net.server.recv_datagram().as_deref(),
        Some(b"current".as_slice())
    );
    assert_eq!(
        net.server.recv_datagram().as_deref(),
        Some(b"within".as_slice())
    );
    for _ in 0..SETTLE_STEPS {
        net.step();
    }
    let retire = now + endpoint::wire::config().retire_window_ns;
    assert_eq!(net.server.deadline(), retire);
    net.server.timeout(retire).unwrap();
    assert!(net.server.deadline() > retire);
    assert!(matches!(
        net.server.receive(&mut late, retire),
        Err(Crypto(KeyRetired))
    ));
    assert!(net.server.recv_datagram().is_none());
    assert_eq!(net.client.recv_generation(), 1);
    assert!(net.client.key_update_permitted());
}

#[cfg(feature = "vesper-endpoint")]
#[test]
fn vesper_endpoint_probes_the_latest_stream_credit_after_loss() {
    use vesper_prism_h3::endpoint::Cipher;
    let mut net = endpoint::Pair::new(Cipher::Aes128Gcm);
    for _ in 0..SETTLE_STEPS {
        net.step();
    }
    let id = net.client.open_bidi().unwrap();
    for i in 0..2 {
        let data = [i; CREDIT_WINDOW];
        assert_eq!(net.client.write(id, &data).unwrap(), CREDIT_WINDOW);
        while net.packet(true, &mut || false) {}
        if i == 0 {
            assert_eq!(net.server.accept(), Some(id));
        }
        let mut buf = [0; CREDIT_WINDOW];
        assert_eq!(net.server.read(id, &mut buf).unwrap().len, CREDIT_WINDOW);
        assert_eq!(buf, data);
        // Drop the second grant. The second data packet now carries
        // the ACK for the first grant, freeing its history slot.
        while net.packet(false, &mut || i != 0) {}
    }
    assert_eq!(net.client.write(id, b"x").unwrap(), 0);
    net.now = net.server.deadline();
    let probes = net.server.timeout(net.now).unwrap().packets.get();
    assert_eq!(probes, 2);
    assert!(net.packet(false, &mut || false));
    assert_eq!(net.client.write(id, b"x").unwrap(), 1);
}

#[cfg(feature = "vesper-endpoint")]
#[test]
fn vesper_endpoint_second_probe_uses_newest_grant_when_both_are_unacked() {
    use vesper_prism_h3::endpoint::Cipher;
    const HALF: usize = CREDIT_WINDOW / 2;
    let mut net = endpoint::Pair::new(Cipher::Aes128Gcm);
    for _ in 0..SETTLE_STEPS {
        net.step();
    }
    let id = net.client.open_bidi().unwrap();
    assert_eq!(
        net.client.write(id, &[0; CREDIT_WINDOW]).unwrap(),
        CREDIT_WINDOW
    );
    while net.packet(true, &mut || false) {}
    assert_eq!(net.server.accept(), Some(id));
    // Consume in two steps so both grants are issued for a single
    // data packet. Lose the client's packet acknowledging the first.
    assert_eq!(net.server.read(id, &mut [0; HALF]).unwrap().len, HALF);
    assert!(net.packet(false, &mut || false));
    assert_eq!(net.client.write(id, &[1; HALF]).unwrap(), HALF);
    assert!(net.packet(true, &mut || true));
    assert_eq!(net.server.read(id, &mut [0; HALF]).unwrap().len, HALF);
    assert!(net.packet(false, &mut || true));
    assert_eq!(net.client.write(id, b"x").unwrap(), 0);
    net.now = net.server.deadline();
    let probes = net.server.timeout(net.now).unwrap().packets.get();
    assert_eq!(probes, 2);
    assert!(net.packet(false, &mut || false));
    assert_eq!(net.client.write(id, b"x").unwrap(), 0);
    assert!(net.packet(false, &mut || false));
    assert_eq!(net.client.write(id, b"x").unwrap(), 1);
}

#[cfg(feature = "vesper-endpoint")]
mod zero_rtt {
    use super::{
        NOW_SECS, TEST_CA,
        endpoint::{Pair, flight, wire::*},
    };
    use vesper_prism_h3::{
        endpoint::{Cipher, ScheduledTransport, binding as tls},
        transport::Transport,
    };
    const ISSUE_MS: u64 = 1_000;
    const RESUME_MS: u64 = ISSUE_MS + 1;
    const LIFETIME: u64 = 60;
    const FIRST_STREAM: u64 = 0;
    const EARLY_REQUEST: &[u8] = &[0x5a; 1_000];
    const STREAMS: usize = 3;
    const POLLS: usize = 300;

    fn resume(cipher: Cipher, permit: bool, lose_first: bool) -> (Pair, Vec<u64>) {
        let mut first = Pair::new(cipher);
        first.step();
        let mut ticket = first.server.issue_early_ticket(ISSUE_MS, LIFETIME).unwrap();
        for _ in 0..PKT_QUEUE {
            first.step();
            if first.client.ticket_ready() {
                break;
            }
        }
        let mut cached = first.client.take_ticket(ISSUE_MS).unwrap();
        let local = params(CLIENT, false);
        let remote = params(SERVER, true);
        let mut client = cached
            .resume_early_client(NAME, ALPN, &local, RESUME_MS)
            .unwrap();
        assert!(
            cached
                .resume_early_client(NAME, ALPN, &local, RESUME_MS)
                .is_err()
        );
        let mut server = tls::channel_listen(cipher);
        let mut left =
            tls::channel_new(&client, ORIGINAL, CLIENT, MTU as u64, RTT_NS, HISTORY).unwrap();
        let mut right =
            tls::channel_new(&server, ORIGINAL, SERVER, MTU as u64, RTT_NS, HISTORY).unwrap();
        let wire = first.wire;
        let config = config();
        let mut now = first.now + MS;
        if cipher == Cipher::Aes256Gcm {
            tls::channel_bbr(&mut left, MAX_PACING_LEAD_NS, now).unwrap();
        }
        let mut sender = tls::early_start(&mut left, &client, &local, config.slots).unwrap();
        assert!(tls::early_start(&mut left, &client, &local, config.slots).is_err());
        let mut hello = vec![0; MTU];
        let n = tls::channel_send(&mut left, &client, now, &mut hello).unwrap() as usize;
        assert_eq!(n, MTU);
        let mut ids = vec![];
        let mut datagrams = vec![];
        for _ in 0..STREAMS {
            let id = tls::early_open(&mut sender, false).unwrap();
            ids.push(id);
            assert_eq!(
                tls::early_write(&mut sender, id, EARLY_REQUEST).unwrap(),
                EARLY_REQUEST.len() as u64
            );
            tls::early_finish(&mut sender, id).unwrap();
            let mut packet = vec![0; MTU];
            let n = tls::early_send(&mut sender, &left, &mut client, now, &mut packet).unwrap()
                as usize;
            assert!(n > EARLY_REQUEST.len(), "id={id} n={n}");
            packet.truncate(n);
            datagrams.push(packet);
        }
        if lose_first {
            datagrams.remove(0);
        }
        // Reorder the stream packets and coalesce one with the Initial.
        hello.extend(datagrams.pop().unwrap());
        wire.transfer(&mut hello, true);
        let at = tls::channel_receive(&mut right, &mut server, &mut hello, now).unwrap() as usize;
        assert_eq!(at, MTU);
        assert_eq!(tls::channel_identity(&right).unwrap(), ticket.identity());
        let mut prefs = tls::preferences_new();
        assert!(tls::preferences_cipher(&mut prefs, cipher).unwrap());
        assert!(tls::preferences_protocol(&mut prefs, ALPN).unwrap());
        if permit {
            tls::channel_allow_early(&mut right).unwrap();
        }
        assert!(
            ticket
                .resume_server(&mut right, &mut server, &prefs, &remote, RESUME_MS)
                .unwrap()
        );
        assert_eq!(server.as_ref().session().accepted(), permit);
        for pkt in &mut datagrams {
            wire.transfer(pkt, true);
        }
        datagrams.push(hello.split_off(at));
        let receiver = if permit {
            let mut early = tls::early_start(&mut right, &server, &remote, config.slots).unwrap();
            assert!(tls::early_open(&mut early, false).is_err());
            for packet in datagrams.iter().rev() {
                for _ in 0..2 {
                    assert_eq!(
                        tls::early_receive(
                            &mut early,
                            &right,
                            &mut server,
                            &mut packet.clone(),
                            now
                        )
                        .unwrap(),
                        packet.len() as u64
                    );
                }
            }
            Some(early)
        } else {
            assert!(tls::early_start(&mut right, &server, &remote, config.slots).is_err());
            for pkt in &mut datagrams {
                assert_eq!(
                    tls::channel_receive(&mut right, &mut server, pkt, now).unwrap(),
                    pkt.len() as u64
                );
            }
            None
        };
        now += MS;
        flight(
            &wire,
            &mut right,
            &server,
            &mut left,
            &mut client,
            None,
            now,
        );
        tls::channel_verify(&mut left, &mut client, TEST_CA, NOW_SECS).unwrap();
        now += MS;
        flight(
            &wire,
            &mut left,
            &client,
            &mut right,
            &mut server,
            None,
            now,
        );
        assert_eq!(right.as_ref().progress(), tls::Progress::ChannelDone);
        let client =
            ScheduledTransport::from_early(client, left, sender, &local, &config, now).unwrap();
        let server = match receiver {
            Some(early) => {
                ScheduledTransport::from_early(server, right, early, &remote, &config, now).unwrap()
            }
            None => ScheduledTransport::from_channel(server, right, &remote, &config, now).unwrap(),
        };
        let mut net = Pair {
            wire,
            client,
            server,
            now,
        };
        for _ in 0..PKT_QUEUE {
            net.step();
            if net.client.ready() {
                break;
            }
        }
        assert!(net.client.ready());
        assert!(net.client.resumed() && net.server.resumed());
        assert_eq!(net.client.early_accepted(), permit);
        assert_eq!(net.server.early_accepted(), permit);
        let decision = if permit {
            tls::ConnectionEvent::ZeroRttAccepted
        } else {
            tls::ConnectionEvent::ZeroRttRejected
        };
        assert_eq!(net.client.poll_connection_event(), Some(decision));
        assert_eq!(
            net.client.poll_connection_event(),
            Some(tls::ConnectionEvent::HandshakeComplete)
        );
        assert_eq!(
            net.client.poll_connection_event(),
            Some(tls::ConnectionEvent::HandshakeConfirmed)
        );
        assert_eq!(net.client.poll_connection_event(), None);
        assert!(!net.client.key_update_permitted());
        (net, ids)
    }

    #[test]
    fn accepted_streams_recover_lost_packets_under_application_keys() {
        for cipher in [
            Cipher::Aes128Gcm,
            Cipher::Aes256Gcm,
            Cipher::ChaCha20Poly1305,
        ] {
            for lose_first in [false, true] {
                let (mut net, ids) = resume(cipher, true, lose_first);
                for id in ids {
                    assert_eq!(net.server.accept(), Some(id));
                    let mut request = vec![];
                    let mut fin = false;
                    for _ in 0..POLLS {
                        let mut bytes = [0; MTU];
                        let read = net.server.read(id, &mut bytes).unwrap();
                        request.extend_from_slice(&bytes[..read.len]);
                        if read.fin {
                            fin = true;
                            break;
                        }
                        net.step();
                    }
                    assert!(fin);
                    assert_eq!(request, EARLY_REQUEST);
                }
                assert_eq!(net.server.accept(), None);
                assert_ne!(net.client.open_bidi().unwrap(), FIRST_STREAM);
            }
        }
    }

    #[test]
    fn rejected_streams_restart_and_application_can_resend() {
        let (mut net, ids) = resume(Cipher::Aes128Gcm, false, false);
        assert_eq!(ids[0], FIRST_STREAM);
        assert_eq!(net.server.accept(), None);
        let id = net.client.open_bidi().unwrap();
        assert_eq!(id, FIRST_STREAM);
        let body = b"again, in 1-RTT";
        assert_eq!(net.client.write(id, body).unwrap(), body.len());
        net.client.finish(id).unwrap();
        net.step();
        assert_eq!(net.server.accept(), Some(id));
        let mut bytes = [0; MTU];
        let read = net.server.read(id, &mut bytes).unwrap();
        assert!(read.fin);
        assert_eq!(&bytes[..read.len], body);
    }
}

#[cfg(feature = "vesper-endpoint")]
mod preferred {
    use super::endpoint::{Pair, wire::*};
    use std::{
        net::{Ipv4Addr, Ipv6Addr},
        sync::Arc,
    };
    use vesper_prism_h3::{
        endpoint::{Cipher, binding as tls},
        transport::Transport,
    };

    const ORIGINAL_PATH: u64 = 0;
    const PREFERRED_PATH: u64 = 1;
    const PREFERRED_TOKEN: &[u8] = &[0x74; 16];
    const PREFERRED_CID: &[u8] = b"server02";
    const V6_PORT: u16 = 8443;
    const PROBES: usize = 3;
    const MAX_RETRY_WAIT: u64 = 1_000 * MS;
    const SLOTS: u64 = 2;
    const ALIASES: u64 = 3;

    #[test]
    fn preferred_address_requires_a_usable_socket_and_fresh_id() {
        let template = params(SERVER, true);
        let v4 = Ipv4Addr::LOCALHOST.octets();
        let params = |ip: &[u8], port: u16, id: &[u8], token: &[u8]| {
            tls::params_with_preferred(&template, ip, port, &[], 0, id, token)
        };
        assert!(params(&v4, 443, PREFERRED_CID, PREFERRED_TOKEN).is_ok());
        assert!(params(&[], 0, PREFERRED_CID, PREFERRED_TOKEN).is_err());
        assert!(params(&v4, 0, PREFERRED_CID, PREFERRED_TOKEN).is_err());
        assert!(params(&[0; 4], 443, PREFERRED_CID, PREFERRED_TOKEN).is_err());
        assert!(params(&v4, 443, SERVER, PREFERRED_TOKEN).is_err());
        assert!(params(&v4, 443, b"short", PREFERRED_TOKEN).is_err());
        assert!(params(&v4, 443, PREFERRED_CID, b"short").is_err());
    }

    fn setup(migration: bool) -> (Pair, Wire) {
        let wire = Wire::new();
        let socket = wire.a.peer_addr().unwrap();
        let params = tls::params_with_preferred(
            &params_with_migration(SERVER, true, migration),
            &Ipv4Addr::LOCALHOST.octets(),
            socket.port(),
            &Ipv6Addr::LOCALHOST.octets(),
            V6_PORT,
            PREFERRED_CID,
            PREFERRED_TOKEN,
        )
        .unwrap();
        let mut net = Pair::with_server_params(Cipher::Aes128Gcm, &params);
        assert_eq!(net.client.preferred_address(false), Some(socket));
        assert_eq!(
            net.client.preferred_address(true),
            Some((Ipv6Addr::LOCALHOST, V6_PORT).into())
        );
        let mut reset = vec![0x41; MTU];
        reset.extend(PREFERRED_TOKEN);
        assert!(net.client.matches_reset(&reset));
        // The transport parameter consumes one of the two available IDs.
        assert!(net.server.issue_id(b"server03", &[0x53; 16]).is_err());
        net.server
            .bind_preferred_path(PREFERRED_PATH, false, net.now)
            .unwrap();
        net.step();
        for peer in [&mut net.client, &mut net.server] {
            while peer.poll_connection_event().is_some() {}
        }
        (net, wire)
    }

    fn transfer(net: &mut Pair) {
        let id = net.client.open_bidi().unwrap();
        let msg = b"after path validation";
        assert_eq!(net.client.write(id, msg).unwrap(), msg.len());
        net.client.finish(id).unwrap();
        net.step();
        assert_eq!(net.server.accept(), Some(id));
        let mut data = [0; MTU];
        let read = net.server.read(id, &mut data).unwrap();
        assert_eq!(&data[..read.len], msg);
        assert!(read.fin);
    }

    #[test]
    fn both_peers_validate_the_preferred_address_even_if_migration_is_disabled() {
        for migration in [false, true] {
            let (mut net, preferred) = setup(migration);
            let mut listener = tls::listener_new(SLOTS, ALIASES, SERVER.len() as u64).unwrap();
            let owner = tls::listener_register(&mut listener, SERVER, ORIGINAL).unwrap();
            net.server.sync_listener(&mut listener, &owner).unwrap();
            net.client
                .bind_preferred_path(PREFERRED_PATH, false, net.now)
                .unwrap();
            let mut client_first = false;
            for _ in 0..PKT_QUEUE {
                net.now += MS;
                for to_server in [true, false] {
                    let (from, to) = if to_server {
                        (&mut net.client, &mut net.server)
                    } else {
                        (&mut net.server, &mut net.client)
                    };
                    for _ in 0..PKT_QUEUE {
                        let mut packet = [0; MTU];
                        let sent = from.send_to(net.now, &mut packet).unwrap();
                        if sent.len == 0 {
                            break;
                        }
                        let bytes = &mut packet[..sent.len as usize];
                        match sent.path {
                            ORIGINAL_PATH => net.wire.transfer(bytes, to_server),
                            PREFERRED_PATH => preferred.transfer(bytes, to_server),
                            _ => unreachable!(),
                        }
                        if to_server {
                            let delivery = tls::listener_dispatch(&listener, bytes).unwrap();
                            assert_eq!(delivery.owner, owner);
                            assert_eq!(delivery.action.get(), tls::DispatchAction::DeliverPacket);
                        }
                        to.receive_from(bytes, sent.path, false, net.now).unwrap();
                        if to_server {
                            to.sync_listener(&mut listener, &owner).unwrap();
                        }
                    }
                }
                if net.client.current_path() == PREFERRED_PATH {
                    if net.server.current_path() == PREFERRED_PATH {
                        break;
                    }
                    client_first = true;
                }
            }
            assert!(client_first);
            assert_eq!(net.client.current_path(), PREFERRED_PATH);
            assert_eq!(net.client.destination_sequence(), 1);
            assert_eq!(net.server.current_path(), PREFERRED_PATH);
            for peer in [&mut net.client, &mut net.server] {
                assert_eq!(
                    peer.poll_connection_event(),
                    Some(tls::ConnectionEvent::PathValidated)
                );
                assert_eq!(
                    peer.poll_connection_event(),
                    Some(tls::ConnectionEvent::MovedToPreferredAddress)
                );
                assert_eq!(peer.poll_connection_event(), None);
            }
            net.wire = Arc::new(preferred);
            transfer(&mut net);
            assert_eq!(net.server.issue_id(b"server03", &[0x53; 16]).unwrap(), 2);
        }
    }

    #[test]
    fn ignored_or_unreachable_preferred_socket_keeps_the_original_path() {
        for follow in [false, true] {
            let (mut net, _alternate) = setup(false);
            if follow {
                net.client
                    .bind_preferred_path(PREFERRED_PATH, false, net.now)
                    .unwrap();
            }
            let mut probes = 0;
            for _ in 0..PKT_QUEUE {
                let mut packet = [0; MTU];
                for _ in 0..PKT_QUEUE {
                    let sent = net.client.send_to(net.now, &mut packet).unwrap();
                    if sent.len == 0 {
                        break;
                    }
                    if sent.path == PREFERRED_PATH {
                        probes += 1;
                    } else {
                        let data = &mut packet[..sent.len as usize];
                        net.wire.transfer(data, true);
                        net.server.receive(data, net.now).unwrap();
                    }
                }
                let deadline = net.client.deadline();
                if deadline > net.now + MAX_RETRY_WAIT {
                    break;
                }
                net.now = deadline;
                net.client.timeout(net.now).unwrap();
            }
            assert_eq!(probes, if follow { PROBES } else { 0 });
            assert_eq!(
                net.client.poll_connection_event(),
                follow.then_some(tls::ConnectionEvent::PathFailed)
            );
            assert_eq!(net.client.poll_connection_event(), None);
            assert_eq!(net.client.destination_sequence(), 0);
            assert_eq!(net.client.current_path(), ORIGINAL_PATH);
            assert_eq!(net.server.current_path(), ORIGINAL_PATH);
            transfer(&mut net);
        }
    }
}
