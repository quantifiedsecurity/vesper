//! Exercise the public Transport through real loopback datagrams. Vesper
//! schedules the protected flights. This fixture drops three first sends.
#[path = "wire.rs"]
pub(super) mod wire;
use std::sync::Arc;
use vesper_prism_h3::{
    endpoint::{Cipher, ClientHandshake, ScheduledTransport, SessionTicket, binding as tls},
    transport::{Transport, TransportError},
};
use wire::*;
pub(super) use wire::{MTU, PKT_QUEUE};

const SERVER_CERT: &[u8] = include_bytes!("../fixtures/server.der");
const SERVER_KEY: &[u8] = include_bytes!("../fixtures/server.key.der");
const TEST_CA: &[u8] = include_bytes!("../fixtures/test-ca.der");
const NOW_SECS: u64 = 1_893_456_000;

fn drop_flight(from: &mut tls::Channel, keys: &tls::QuicTls, now: u64) -> u64 {
    let mut packet = [0; MTU];
    let mut dropped = 0;
    for _ in 0..PKT_QUEUE {
        if tls::channel_send(from, keys, now, &mut packet).unwrap() == 0 {
            break;
        }
        dropped += 1;
    }
    assert!(dropped > 0);
    let retry = tls::channel_deadline(from);
    assert!(retry > now && retry != u64::MAX);
    assert!(tls::channel_timeout(from, retry).unwrap().packets.get() > 0);
    retry
}

pub(super) fn flight(
    wire: &Wire,
    from: &mut tls::Channel,
    keys: &tls::QuicTls,
    to: &mut tls::Channel,
    receive: &mut tls::QuicTls,
    mut pending: Option<&mut ClientHandshake>,
    now: u64,
) {
    let mut packet = [0; MTU];
    for _ in 0..PKT_QUEUE {
        let len = tls::channel_send(from, keys, now, &mut packet).unwrap() as usize;
        if len == 0 {
            return;
        }
        wire.transfer(&mut packet[..len], receive.as_ref().server());
        let mut duplicate = packet;
        let consumed = if let Some(storage) = pending.as_deref_mut() {
            storage
                .receive(to, receive, &mut packet[..len], now)
                .unwrap()
        } else {
            tls::channel_receive(to, receive, &mut packet[..len], now).unwrap()
        };
        assert_eq!(consumed, len as u64);
        let progress = to.as_ref().progress();
        let again = tls::channel_receive(to, receive, &mut duplicate[..len], now).unwrap();
        assert_eq!(again, len as u64);
        assert_eq!(to.as_ref().progress(), progress);
        if to.as_ref().progress() == tls::Progress::ChannelDone {
            return;
        }
    }
    panic!("handshake failed to drain");
}

pub struct Pair {
    pub(super) wire: Arc<Wire>,
    pub client: ScheduledTransport,
    pub server: ScheduledTransport,
    pub(super) now: u64,
}

fn admit(
    wire: &Wire,
    left: &mut tls::Channel,
    client: &mut tls::QuicTls,
    server: &mut tls::QuicTls,
    now: u64,
    cached: bool,
    bbr: bool,
) -> (tls::Channel, tls::Admission) {
    let port = wire.a.local_addr().unwrap().port();
    let wrong = port ^ 1;
    let mut packet = [0; MTU];
    let mut reply = [0; MTU];
    let mut receive = |left: &mut tls::Channel, client: &tls::QuicTls| {
        let n = tls::channel_send(left, client, now, &mut packet).unwrap() as usize;
        assert_eq!(n, MTU);
        wire.transfer(&mut packet[..n], true);
        packet
    };
    let mut first = receive(left, client);
    let check = |bytes: &[u8], port, ns| {
        tls::admit_initial(ADDRESS_KEY, CLIENT_IP, port, bytes, ns, RETRY_NS, NEW_NS)
    };
    assert!(check(&first[..MTU - 1], port, now).is_err());
    let mut a = check(&first, port, now).unwrap();
    assert_eq!(a.as_ref().validated(), cached);
    assert!(!a.as_ref().retried());
    if cached {
        assert!(!check(&first, wrong, now).unwrap().as_ref().validated());
        assert!(
            !check(&first, port, now + NEW_NS + 1)
                .unwrap()
                .as_ref()
                .validated()
        );
    } else {
        let n = tls::admit_retry(&a, ADDRESS_KEY, CLIENT_IP, port, RETRY_ID, now, &mut reply)
            .unwrap() as usize;
        wire.transfer(&mut reply[..n], false);
        assert_eq!(
            tls::channel_receive(left, client, &mut reply[..n], now).unwrap(),
            n as u64
        );
        assert_eq!(
            tls::channel_receive(left, client, &mut reply[..n], now).unwrap(),
            n as u64
        );
        first = receive(left, client);
        assert!(check(&first, wrong, now).is_err());
        assert!(check(&first, port, now + RETRY_NS + 1).is_err());
        a = check(&first, port, now).unwrap();
        assert!(a.as_ref().retried());
        assert_eq!(a.as_ref().destination().to_vec(), RETRY_ID);
    }
    assert!(a.as_ref().validated());
    assert_eq!(a.as_ref().original().to_vec(), ORIGINAL);
    assert!(tls::admit_retry(&a, ADDRESS_KEY, CLIENT_IP, port, RETRY_ID, now, &mut reply).is_err());
    let mut right = tls::channel_admitted(server, &a, SERVER, MTU as u64, RTT_NS, HISTORY).unwrap();
    assert!(right.as_ref().validated());
    if bbr {
        tls::channel_bbr(&mut right, MAX_PACING_LEAD_NS, now).unwrap();
    }
    if cached {
        tls::channel_group(&mut right, tls::KeyGroup::Secp256r1).unwrap();
    }
    let mut duplicate = first;
    tls::channel_receive(&mut right, server, &mut first, now).unwrap();
    let credit = right.as_ref().credit();
    tls::channel_receive(&mut right, server, &mut duplicate, now).unwrap();
    assert_eq!(right.as_ref().credit(), credit);
    flight(wire, left, client, &mut right, server, None, now);
    (right, a)
}

const ISSUED_MS: u64 = 1_000;
const RESUME_MS: u64 = ISSUED_MS + 10;
const LIFETIME_SECONDS: u64 = 60;
const MS_PER_SECOND: u64 = 1_000;
const EXPIRY_MS: u64 = ISSUED_MS + LIFETIME_SECONDS * MS_PER_SECOND;

impl Pair {
    pub fn new(cipher: Cipher) -> Self {
        Self::with_server_params(cipher, &params(SERVER, true))
    }

    pub fn with_server_params(cipher: Cipher, remote: &[u8]) -> Self {
        Self::handshake(cipher, None, false, Arc::new(Wire::new()), &[], MS, remote)
    }

    pub fn reconnect(&mut self, cipher: Cipher, expired: bool) -> Self {
        self.step();
        let server = self
            .server
            .issue_ticket(ISSUED_MS, LIFETIME_SECONDS)
            .unwrap();
        assert!(!self.client.ticket_ready());
        for _ in 0..PKT_QUEUE {
            self.step();
            if self.client.ticket_ready() {
                break;
            }
        }
        assert!(self.client.ticket_ready());
        let client = self.client.take_ticket(ISSUED_MS).unwrap();
        assert_eq!(client.identity(), server.identity());
        assert!(!self.client.ticket_ready());
        let mut token = vec![];
        if !expired {
            self.step();
            let port = self.wire.a.local_addr().unwrap().port();
            assert!(
                self.server
                    .issue_token(ADDRESS_KEY, CLIENT_IP, port, self.now)
                    .unwrap()
            );
            assert!(
                !self
                    .server
                    .issue_token(ADDRESS_KEY, CLIENT_IP, port, self.now)
                    .unwrap()
            );
            // The reliable queue must recover a lost NEW_TOKEN packet.
            let mut sent = 0;
            for _ in 0..PKT_QUEUE {
                if self.server.send(self.now, &mut [0; MTU]).unwrap() == 0 {
                    break;
                }
                sent += 1;
            }
            assert!(sent > 0);
            for _ in 0..PKT_QUEUE {
                let deadline = self.server.deadline().min(self.client.deadline());
                assert_ne!(deadline, u64::MAX);
                self.now = self.now.max(deadline);
                self.step();
                token = self.client.take_token();
                if !token.is_empty() {
                    break;
                }
            }
            assert!(!token.is_empty());
            assert!(self.client.take_token().is_empty());
        }
        Self::handshake(
            cipher,
            Some((client, server)),
            expired,
            Arc::clone(&self.wire),
            &token,
            self.now + MS,
            &params(SERVER, true),
        )
    }

    fn handshake(
        cipher: Cipher,
        mut tickets: Option<(SessionTicket, SessionTicket)>,
        expired: bool,
        wire: Arc<Wire>,
        token: &[u8],
        start: u64,
        template: &[u8],
    ) -> Self {
        let local = params(CLIENT, false);
        let mut prefs = tls::preferences_new();
        let fallback = if cipher == Cipher::Aes128Gcm {
            Cipher::ChaCha20Poly1305
        } else {
            Cipher::Aes128Gcm
        };
        assert!(tls::preferences_cipher(&mut prefs, cipher).unwrap());
        assert!(tls::preferences_cipher(&mut prefs, fallback).unwrap());
        assert!(tls::preferences_protocol(&mut prefs, ALPN).unwrap());
        let mut client = if let Some((client, _)) = &mut tickets {
            let tls = client.resume_client(NAME, ALPN, &local, RESUME_MS).unwrap();
            assert!(client.resume_client(NAME, ALPN, &local, RESUME_MS).is_err());
            tls
        } else {
            let mut offer = tls::preferences_new();
            assert!(tls::preferences_cipher(&mut offer, fallback).unwrap());
            assert!(tls::preferences_cipher(&mut offer, cipher).unwrap());
            assert!(tls::preferences_protocol(&mut offer, b"other").unwrap());
            assert!(tls::preferences_protocol(&mut offer, ALPN).unwrap());
            tls::quic_tls_negotiate_client(&offer, NAME, &local, &mut vec![]).unwrap()
        };
        let mut chain = tls::server_chain_new();
        assert!(tls::server_chain_add(&mut chain, SERVER_CERT).unwrap());
        let mut server = tls::channel_listen(fallback);
        let mut left =
            tls::channel_new(&client, ORIGINAL, CLIENT, MTU as u64, RTT_NS, HISTORY).unwrap();
        // Exercise both congestion profiles in the same route matrix.
        let bbr = cipher == Cipher::Aes256Gcm;
        if bbr {
            tls::channel_bbr(&mut left, MAX_PACING_LEAD_NS, start).unwrap();
        }
        if !token.is_empty() {
            tls::channel_use_token(&mut left, token).unwrap();
        }
        let retry = drop_flight(&mut left, &client, start);
        assert!(tls::channel_use_token(&mut left, token).is_err());
        let (mut right, admission) = admit(
            &wire,
            &mut left,
            &mut client,
            &mut server,
            retry,
            !token.is_empty(),
            bbr,
        );
        let remote = tls::admit_parameters(&admission, SERVER, template).unwrap();
        let mut pending = ClientHandshake::default();
        let mut initial = retry + MS;
        if let Some((_, ticket)) = &mut tickets
            && !expired
        {
            assert!(
                !ticket
                    .resume_server(&mut right, &mut server, &prefs, &remote, RESUME_MS)
                    .unwrap()
            );
            tls::channel_negotiate(
                &mut right,
                &mut server,
                &prefs,
                &remote,
                &chain,
                tls::ServerSignature::EcdsaP256,
                SERVER_KEY,
            )
            .unwrap();
            assert!(right.as_ref().retry_offset() > 0);
            assert!(!right.as_ref().installed());
            flight(
                &wire,
                &mut right,
                &server,
                &mut left,
                &mut client,
                Some(&mut pending),
                initial,
            );
            assert!(left.as_ref().retry_offset() > 0);
            initial += MS;
            flight(
                &wire,
                &mut left,
                &client,
                &mut right,
                &mut server,
                None,
                initial,
            );
            initial += MS;
        }
        assert_eq!(right.as_ref().progress(), tls::Progress::AcceptClient);
        if let Some((_, ticket)) = &mut tickets {
            assert_eq!(tls::channel_identity(&right).unwrap(), ticket.identity());
            let server_now = if expired { EXPIRY_MS } else { RESUME_MS };
            assert_eq!(
                ticket
                    .resume_server(&mut right, &mut server, &prefs, &remote, server_now)
                    .unwrap(),
                !expired
            );
        } else {
            assert!(tls::channel_identity(&right).unwrap().is_empty());
        }
        let resumed = tickets.is_some() && !expired;
        if !resumed {
            tls::channel_negotiate(
                &mut right,
                &mut server,
                &prefs,
                &remote,
                &chain,
                tls::ServerSignature::EcdsaP256,
                SERVER_KEY,
            )
            .unwrap();
        }
        assert_eq!(server.as_ref().cipher(), cipher);
        flight(
            &wire,
            &mut right,
            &server,
            &mut left,
            &mut client,
            Some(&mut pending),
            initial,
        );
        assert_eq!(left.as_ref().progress(), tls::Progress::VerifyServer);
        tls::channel_verify(&mut left, &mut client, TEST_CA, NOW_SECS).unwrap();
        assert_eq!(left.as_ref().progress(), tls::Progress::AttachApplication);
        assert_eq!(client.as_ref().cipher(), cipher);
        assert_eq!(client.as_ref().alpn().to_vec(), ALPN);
        assert_eq!(left.as_ref().peer().to_vec(), SERVER);
        assert_eq!(right.as_ref().peer().to_vec(), CLIENT);
        let config = config();
        let mut client =
            ScheduledTransport::from_channel(client, left, &local, &config, initial).unwrap();
        assert_eq!(client.open_bidi(), Err(TransportError::NotReady));
        assert!(!client.key_update_permitted());
        assert!(client.initiate_key_update().is_err());
        // Lose every packet containing the first client Finished. The
        // application already owns the channel and its active loss timer.
        let mut packet = [0; MTU];
        let mut dropped = 0;
        for _ in 0..PKT_QUEUE {
            if client.send(initial + MS, &mut packet).unwrap() == 0 {
                break;
            }
            dropped += 1;
        }
        assert!(dropped > 0);
        let now = client.deadline();
        assert!(now > initial && now != u64::MAX);
        assert!(client.timeout(now).unwrap().packets.get() > 0);
        for _ in 0..PKT_QUEUE {
            let len = client.send(now, &mut packet).unwrap();
            if len == 0 {
                break;
            }
            wire.transfer(&mut packet[..len], true);
            tls::channel_receive(&mut right, &mut server, &mut packet[..len], now).unwrap();
            if right.as_ref().progress() == tls::Progress::ChannelDone {
                break;
            }
        }
        assert_eq!(right.as_ref().progress(), tls::Progress::ChannelDone);
        let mut server =
            ScheduledTransport::from_channel(server, right, &remote, &config, now).unwrap();
        assert!(server.ready());
        // The first HANDSHAKE_DONE never arrives. Probe it on the same
        // connection and retain the recovered packet numbers.
        assert!(server.send(now + MS, &mut [0; MTU]).unwrap() > 0);
        let now = server.deadline();
        assert!(server.timeout(now).unwrap().packets.get() > 0);
        transfer(&wire, &mut server, &mut client, now, false);
        assert!(client.ready());
        for ep in [&client, &server] {
            assert_eq!(ep.bbr(now).is_some(), bbr);
            if bbr {
                assert!(ep.bbr(now).unwrap().delivered > 0);
            }
        }
        assert_eq!(client.peer_certificate_count(), 1);
        assert_eq!(client.peer_certificate(0), SERVER_CERT);
        assert_eq!(server.peer_certificate_count(), 0);
        assert!(server.peer_certificate(0).is_empty());
        assert_eq!(client.resumed(), resumed);
        assert_eq!(server.resumed(), resumed);
        let mut pair = Self {
            wire,
            client,
            server,
            now,
        };
        if resumed {
            pair.rebind();
        }
        pair
    }

    fn rebind(&mut self) {
        const NEXT_PATH: u64 = 1;
        const LOCAL_PATH: u64 = 0;
        const SERVER_TOKEN: &[u8] = &[0xa5; 16];
        const CLIENT_TOKEN: &[u8] = &[0xb6; 16];
        assert!(self.client.migrate(NEXT_PATH, self.now).is_err());
        assert_eq!(self.server.issue_id(b"server02", SERVER_TOKEN).unwrap(), 1);
        assert_eq!(self.client.issue_id(b"client02", CLIENT_TOKEN).unwrap(), 1);
        const SLOTS: u64 = 2;
        const ALIASES: u64 = 3;
        let mut listener = tls::listener_new(SLOTS, ALIASES, SERVER.len() as u64).unwrap();
        let owner = tls::listener_register(&mut listener, SERVER, ORIGINAL).unwrap();
        self.server.sync_listener(&mut listener, &owner).unwrap();
        assert!(tls::listener_register(&mut listener, SERVER, &[]).is_err());
        self.step();
        assert!(self.server.migrate(NEXT_PATH, self.now).is_err());
        assert_eq!(self.client.destination_sequence(), 0);
        assert_eq!(self.server.destination_sequence(), 0);
        let mut reset = vec![0x41; 32];
        reset.extend(SERVER_TOKEN);
        assert!(self.client.matches_reset(&reset));
        assert!(!self.server.matches_reset(&reset));
        self.client.migrate(NEXT_PATH, self.now).unwrap();

        let mut packet = [0; MTU];
        let drop_probe = self.client.send_to(self.now, &mut packet).unwrap();
        assert_eq!(drop_probe.path, NEXT_PATH);
        assert_eq!(drop_probe.len, MTU as u64);
        assert_eq!(self.client.current_path(), LOCAL_PATH);
        let alternate = Arc::new(Wire::new());
        let mut retried = false;
        for _ in 0..PKT_QUEUE {
            self.now = self.client.deadline().min(self.server.deadline());
            assert_ne!(self.now, u64::MAX);
            for ep in [&mut self.client, &mut self.server] {
                if ep.deadline() <= self.now {
                    ep.timeout(self.now).unwrap();
                }
            }
            for to_server in [true, false, true, false] {
                let (from, to) = if to_server {
                    (&mut self.client, &mut self.server)
                } else {
                    (&mut self.server, &mut self.client)
                };
                for _ in 0..PKT_QUEUE {
                    let sent = from.send_to(self.now, &mut packet).unwrap();
                    if sent.len == 0 {
                        break;
                    }
                    let wire = match sent.path {
                        LOCAL_PATH => &self.wire,
                        NEXT_PATH => {
                            retried |= to_server;
                            &alternate
                        }
                        _ => panic!("unknown path"),
                    };
                    let bytes = &mut packet[..sent.len as usize];
                    wire.transfer(bytes, to_server);
                    if to_server {
                        let delivery = tls::listener_dispatch(&listener, bytes).unwrap();
                        assert_eq!(delivery.action.get(), tls::DispatchAction::DeliverPacket);
                        assert_eq!(delivery.owner, owner);
                    }
                    to.receive_from(bytes, sent.path, true, self.now).unwrap();
                    if to_server {
                        to.sync_listener(&mut listener, &owner).unwrap();
                    }
                }
            }
            if self.client.current_path() == NEXT_PATH && self.server.current_path() == NEXT_PATH {
                break;
            }
        }
        assert!(retried);
        for ep in [&self.client, &self.server] {
            assert_eq!(ep.current_path(), NEXT_PATH);
            assert_eq!(ep.destination_sequence(), 1);
        }
        self.wire = alternate;
        self.step();
        self.server.sync_listener(&mut listener, &owner).unwrap();
        let fresh = tls::listener_register(&mut listener, SERVER, &[]).unwrap();
        assert_ne!(fresh, owner);
        assert!(tls::listener_release(&mut listener, &owner));
        assert!(self.server.sync_listener(&mut listener, &owner).is_err());
    }

    pub fn packet(&mut self, to_server: bool, drop: &mut impl FnMut() -> bool) -> bool {
        let (from, to) = if to_server {
            (&mut self.client, &mut self.server)
        } else {
            (&mut self.server, &mut self.client)
        };
        let mut buf = [0; MTU];
        let n = from.send(self.now, &mut buf).unwrap();
        if n == 0 {
            return false;
        }
        self.wire.transfer(&mut buf[..n], to_server);
        if !drop() {
            to.receive(&mut buf[..n], self.now).unwrap();
        }
        true
    }

    pub fn step(&mut self) {
        self.step_with_loss(&mut || false);
    }

    pub fn step_with_loss(&mut self, drop: &mut impl FnMut() -> bool) {
        self.now += MS;
        for ep in [&mut self.client, &mut self.server] {
            if ep.deadline() <= self.now {
                ep.timeout(self.now).unwrap();
            }
        }
        for to_server in [true, false] {
            assert!(
                (0..PKT_QUEUE).any(|_| !self.packet(to_server, drop)),
                "endpoint failed to drain"
            );
        }
    }
}

fn transfer(
    wire: &Wire,
    from: &mut ScheduledTransport,
    to: &mut ScheduledTransport,
    now: u64,
    to_server: bool,
) {
    let mut buf = [0; MTU];
    for _ in 0..PKT_QUEUE {
        let n = from.send(now, &mut buf).unwrap();
        if n == 0 {
            return;
        }
        wire.transfer(&mut buf[..n], to_server);
        to.receive(&mut buf[..n], now).unwrap();
    }
    panic!("endpoint failed to drain");
}
