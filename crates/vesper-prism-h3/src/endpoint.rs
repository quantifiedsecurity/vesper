//! Vesper Warp transport for the existing HTTP/3 client and server.
//!
//! Use [`ScheduledTransport::from_channel`] with a [`binding::Channel`]
//! to retain the handshake packet scheduler through confirmation.
//! If another transport supplies the TLS messages, use [`binding`] directly.
//! After the client emits Finished or the server verifies it, pass the
//! handshake and exact local parameters to [`VesperTransport::attach`].
//! Feed protected 1-RTT packets to [`ScheduledTransport::receive`], drain
//! [`ScheduledTransport::send`] and service the endpoint's monotonic timer.
//! Once ready, pass the transport to the normal client or Prism service.

use crate::error::Code;
use crate::transport::{ReadOutcome, Transport, TransportError};
// Keep the native imports of the Vesper endpoint linked even when the
// compatibility adapter and its transitive crypto dependency are disabled.
extern crate vesper_crypto_sys;

use binding::vesper__prism_2h3__TransportError as Error;

#[allow(unsafe_code, missing_docs, dead_code, clippy::all)]
#[rustfmt::skip]
#[path = "../port/endpoint_binding.rs"]
pub mod binding;

pub use binding::{
    CloseReason, ConnectionEvent, EndpointAttachError, EndpointReceiveError, EndpointSendError,
    QuicTls, StreamEvent,
    repr::{
        EndpointConfig, vesper__warp__TimeoutOut as Timeout,
        vesper__warp_2tls__delivery__BbrStats as BbrStats,
        vesper__warp_2tls__route__Routed as Routed,
    },
    vesper__warp_2crypto__Cipher as Cipher, vesper__warp_2tls__ids__RouteError as RouteError,
    vesper__warp_2tls__mux__ConnectionPhase as ConnectionPhase,
    vesper__warp_2tls__recovery__RecoveryError as RecoveryError,
};

fn map(error: Error) -> TransportError {
    match error {
        Error::NotReady => TransportError::NotReady,
        Error::Reset(code) => TransportError::Reset(code),
        Error::UnknownStream => TransportError::UnknownStream,
        Error::Closed => TransportError::Closed,
        Error::Unsupported => TransportError::Unsupported,
        Error::H3TooLarge => TransportError::TooLarge,
    }
}

/// Create one per client handshake. Vesper stores only the non-exportable
/// NIST ephemeral key in this borrowed slot, including across packet loss.
/// Dropping it cancels any unfinished key agreement.
#[derive(Default)]
pub struct ClientHandshake(std::sync::atomic::AtomicPtr<core::ffi::c_void>);

impl ClientHandshake {
    #[allow(unsafe_code)]
    fn slot(&self) -> binding::EcdhSlot<'_> {
        // SAFETY: crypto-sys defines EcdhSlot as AtomicPtr<c_void>.
        // The private field starts empty and only the slot imports access it.
        unsafe { binding::EcdhSlot::lend(&self.0) }
    }

    pub fn receive(
        &mut self,
        channel: &mut binding::Channel,
        tls: &mut QuicTls,
        datagram: &mut [u8],
        now_ns: u64,
    ) -> Result<u64, binding::ChannelReceiveClientError> {
        binding::channel_receive_client(channel, tls, self.slot(), datagram, now_ns)
    }
}

impl Drop for ClientHandshake {
    fn drop(&mut self) {
        binding::ecdh_clear(self.slot());
    }
}

/// Keeps the committed handshake and packet number space paired.
pub struct VesperTransport<S = ()> {
    schedule: S,
    tls: QuicTls,
    state: binding::Endpoint,
}

impl VesperTransport {
    pub fn attach(
        mut tls: QuicTls,
        local: &[u8],
        source_cid: &[u8],
        destination_cid: &[u8],
        config: &EndpointConfig,
        now_ns: u64,
    ) -> Result<Self, EndpointAttachError> {
        let state =
            binding::endpoint_attach(&mut tls, local, source_cid, destination_cid, config, now_ns)
                .inspect_err(|_| binding::quic_tls_close(&mut tls))?;
        Ok(Self {
            tls,
            state,
            schedule: (),
        })
    }

    pub fn receive(&mut self, packet: &mut [u8], now_ns: u64) -> Result<(), EndpointReceiveError> {
        binding::endpoint_receive(&mut self.state, &mut self.tls, packet, now_ns)
    }

    pub fn send(&mut self, now_ns: u64, dst: &mut [u8]) -> Result<usize, EndpointSendError> {
        binding::endpoint_send(&mut self.state, now_ns, dst).map(|len| len as usize)
    }

    pub fn send_to(
        &mut self,
        now_ns: u64,
        dst: &mut [u8],
    ) -> Result<Routed, binding::EndpointSendToError> {
        binding::endpoint_send_to(&mut self.state, now_ns, dst)
    }

    pub fn receive_from(
        &mut self,
        packet: &mut [u8],
        from: u64,
        port_only: bool,
        now_ns: u64,
    ) -> Result<(), binding::EndpointReceiveFromError> {
        binding::endpoint_receive_from(
            &mut self.state,
            &mut self.tls,
            packet,
            from,
            port_only,
            now_ns,
        )
    }

    pub fn deadline(&self) -> u64 {
        binding::endpoint_deadline(&self.state)
    }

    pub fn timeout(&mut self, now_ns: u64) -> Result<Timeout, RecoveryError> {
        binding::endpoint_timeout(&mut self.state, now_ns)
    }
}

/// A Vesper handshake scheduler retained during 1-RTT confirmation.
pub struct Schedule(binding::Channel);

impl Drop for Schedule {
    fn drop(&mut self) {
        binding::channel_dispose(&mut self.0);
    }
}

/// Owns the handshake scheduler as well as the established transport.
/// Use this path when Warp carries Initial and Handshake CRYPTO packets.
pub type ScheduledTransport = VesperTransport<Schedule>;

impl ScheduledTransport {
    /// Allow 1-RTT stream writes after server authentication. Data may
    /// accompany Finished. Reads and migration still require confirmation.
    pub fn enable_unconfirmed_writes(&mut self) -> Result<bool, RecoveryError> {
        binding::scheduled_enable_writes(&self.schedule.0, &mut self.state)
    }

    /// Finish a channel started with `binding::early_start`. On rejection
    /// the application can open new streams and decide what to resend.
    pub fn from_early(
        mut tls: QuicTls,
        channel: binding::Channel,
        mut early: binding::EarlyTransport,
        local: &[u8],
        config: &EndpointConfig,
        now_ns: u64,
    ) -> Result<Self, binding::ScheduledAttachEarlyError> {
        let mut schedule = Schedule(channel);
        let state = binding::scheduled_attach_early(
            &mut schedule.0,
            &mut tls,
            &mut early,
            local,
            config,
            now_ns,
        )
        .inspect_err(|_| binding::quic_tls_close(&mut tls))?;
        Ok(Self {
            tls,
            state,
            schedule,
        })
    }

    pub fn from_channel(
        mut tls: QuicTls,
        channel: binding::Channel,
        local: &[u8],
        config: &EndpointConfig,
        now_ns: u64,
    ) -> Result<Self, binding::ScheduledAttachError> {
        let mut schedule = Schedule(channel);
        let state = binding::scheduled_attach(&mut schedule.0, &mut tls, local, config, now_ns)
            .inspect_err(|_| binding::quic_tls_close(&mut tls))?;
        Ok(Self {
            tls,
            state,
            schedule,
        })
    }

    pub fn receive(
        &mut self,
        datagram: &mut [u8],
        now_ns: u64,
    ) -> Result<(), binding::ScheduledReceiveError> {
        binding::scheduled_receive(
            &mut self.schedule.0,
            &mut self.state,
            &mut self.tls,
            datagram,
            now_ns,
        )
    }

    pub fn send(
        &mut self,
        now_ns: u64,
        dst: &mut [u8],
    ) -> Result<usize, binding::ScheduledSendError> {
        binding::scheduled_send(
            &mut self.schedule.0,
            &mut self.state,
            &self.tls,
            now_ns,
            dst,
        )
        .map(|n| n as usize)
    }

    /// The returned path selects the address pair for the datagram.
    pub fn send_to(
        &mut self,
        now_ns: u64,
        dst: &mut [u8],
    ) -> Result<Routed, binding::ScheduledSendToError> {
        binding::scheduled_send_to(
            &mut self.schedule.0,
            &mut self.state,
            &self.tls,
            now_ns,
            dst,
        )
    }

    /// Use stable address pair identifiers, starting with zero for the
    /// handshake. Set port_only for rebinding on the same IP address.
    pub fn receive_from(
        &mut self,
        datagram: &mut [u8],
        from: u64,
        port_only: bool,
        now_ns: u64,
    ) -> Result<(), binding::ScheduledReceiveFromError> {
        binding::scheduled_receive_from(
            &mut self.schedule.0,
            &mut self.state,
            &mut self.tls,
            datagram,
            from,
            port_only,
            now_ns,
        )
    }

    pub fn deadline(&self) -> u64 {
        binding::scheduled_deadline(&self.schedule.0, &self.state)
    }

    pub fn timeout(&mut self, now_ns: u64) -> Result<Timeout, RecoveryError> {
        binding::scheduled_timeout(&mut self.schedule.0, &mut self.state, now_ns)
    }
}

/// A single-use ticket. Retain server tickets by identity and keep the
/// client ticket with the verified name, protocol and trust configuration
/// that issued it. Clear cached tickets when roots or revocation lists change.
pub struct SessionTicket(binding::Ticket);

impl Drop for SessionTicket {
    fn drop(&mut self) {
        binding::ticket_close(&mut self.0);
    }
}

impl SessionTicket {
    pub fn identity(&self) -> Vec<u8> {
        self.0.as_ref().identity().to_vec()
    }

    pub fn resume_client(
        &mut self,
        name: &[u8],
        alpn: &[u8],
        local: &[u8],
        now_ms: u64,
    ) -> Result<QuicTls, binding::QuicTlsResumeClientError> {
        binding::quic_tls_resume_client(&mut self.0, name, alpn, local, now_ms, false, &mut vec![])
    }

    /// Allow replay-safe streams only when the server ticket permits them.
    pub fn resume_early_client(
        &mut self,
        name: &[u8],
        alpn: &[u8],
        local: &[u8],
        now_ms: u64,
    ) -> Result<QuicTls, binding::QuicTlsResumeClientError> {
        binding::quic_tls_resume_client(&mut self.0, name, alpn, local, now_ms, true, &mut vec![])
    }

    /// A false result permits normal certificate negotiation.
    pub fn resume_server(
        &mut self,
        channel: &mut binding::Channel,
        tls: &mut QuicTls,
        preferences: &binding::Preferences,
        local: &[u8],
        now_ms: u64,
    ) -> Result<bool, binding::ChannelResumeError> {
        binding::channel_resume(channel, tls, &mut self.0, preferences, local, now_ms)
    }
}

impl<S> VesperTransport<S> {
    /// Synchronize CID aliases after confirmation, issuance or retirement.
    pub fn sync_listener(
        &self,
        listener: &mut binding::Listener,
        owner: &binding::repr::ListenerSlot,
    ) -> Result<(), binding::EndpointSyncError> {
        binding::endpoint_sync(&self.state, listener, owner)
    }

    /// Drain notifications after receive, send and timeout. The channel's
    /// unread events precede application and path notifications.
    pub fn poll_connection_event(&mut self) -> Option<ConnectionEvent> {
        binding::endpoint_event(&mut self.state)
            .get()
            .map(|event| event.get())
    }

    pub fn dropped_connection_events(&self) -> u64 {
        binding::endpoint_dropped_events(&self.state)
    }

    /// Poll stream notifications independently of connection events.
    /// Reading or accepting a stream does not drain its notifications.
    pub fn poll_stream_event(&mut self) -> Option<StreamEvent> {
        binding::endpoint_stream_event(&mut self.state)
            .get()
            .map(|event| event.get())
    }

    /// Number of new notifications discarded while the queue was full.
    pub fn dropped_stream_events(&self) -> u64 {
        binding::endpoint_dropped_stream_events(&self.state)
    }

    pub fn current_path(&self) -> u64 {
        binding::endpoint_current(&self.state)
    }

    pub fn destination_sequence(&self) -> u64 {
        binding::endpoint_destination_sequence(&self.state)
    }

    /// Register this CID with the listener before draining the next send.
    pub fn issue_id(&mut self, cid: &[u8], token: &[u8]) -> Result<u64, RouteError> {
        binding::endpoint_issue(&mut self.state, cid, token)
    }

    /// Return the advertised server address in the current family when available.
    pub fn preferred_address(&self, current_is_v6: bool) -> Option<std::net::SocketAddr> {
        let mut bytes = Vec::new();
        let port = binding::endpoint_preferred(&self.state, current_is_v6, &mut bytes);
        if let Ok(ip) = <[u8; 4]>::try_from(bytes.as_slice()) {
            Some((ip, port).into())
        } else {
            Some((<[u8; 16]>::try_from(bytes.as_slice()).ok()?, port).into())
        }
    }

    /// Map a stable path handle to the advertised server socket after
    /// confirmation. Clients begin probing. Servers wait for a packet on
    /// this path. Keep both sockets available to send_to and receive_from.
    pub fn bind_preferred_path(
        &mut self,
        target: u64,
        port_only: bool,
        now_ns: u64,
    ) -> Result<(), RouteError> {
        binding::endpoint_preferred_path(&mut self.state, target, port_only, now_ns)
    }

    /// Start client path validation. Use send_to and receive_from until
    /// current_path changes or validation expires.
    pub fn migrate(&mut self, target: u64, now_ns: u64) -> Result<(), RouteError> {
        binding::endpoint_migrate(&mut self.state, target, now_ns)
    }

    /// Check the original datagram after packet protection fails.
    pub fn matches_reset(&self, datagram: &[u8]) -> bool {
        binding::endpoint_reset_matches(&self.state, datagram)
    }

    /// Issue a reliable NEW_TOKEN for this server's confirmed peer.
    /// Returns false when backpressured or already issued.
    pub fn issue_token(
        &mut self,
        key: &[u8],
        ip: &[u8],
        port: u16,
        now_ns: u64,
    ) -> Result<bool, binding::EndpointIssueTokenError> {
        binding::endpoint_issue_token(&mut self.state, key, ip, port, now_ns)
    }

    /// Save the newest token under this connection's authenticated server name.
    pub fn take_token(&mut self) -> Vec<u8> {
        binding::endpoint_take_token(&mut self.state)
    }

    pub fn connection_phase(&self) -> ConnectionPhase {
        binding::endpoint_phase(&self.state)
    }

    /// Set the number of packets to protect with each send key before
    /// requesting an update, subject to confirmation and acknowledgment.
    pub fn set_key_update_interval(&mut self, packets: u64) {
        binding::endpoint_set_key_interval(&mut self.state, packets)
    }

    pub fn key_update_permitted(&self) -> bool {
        binding::endpoint_update_allowed(&self.state)
    }

    pub fn initiate_key_update(&mut self) -> Result<(), binding::EndpointUpdateKeysError> {
        binding::endpoint_update_keys(&mut self.state)
    }

    pub fn send_generation(&self) -> u64 {
        binding::endpoint_generation(&self.state, false)
    }

    pub fn recv_generation(&self) -> u64 {
        binding::endpoint_generation(&self.state, true)
    }

    /// The active application's BBRv3 model and launch schedule, when enabled.
    pub fn bbr(&self, now_ns: u64) -> Option<BbrStats> {
        binding::endpoint_bbr(&self.state, now_ns).into()
    }

    pub fn close_reason(&self) -> CloseReason {
        binding::endpoint_reason(&self.state)
    }

    /// After decryption failed, check the untouched wire image. A
    /// matching stateless reset ends this connection silently.
    pub fn accept_reset(&mut self, datagram: &[u8]) -> bool {
        binding::endpoint_accept_reset(&mut self.state, datagram)
    }

    pub fn transport_close(
        &mut self,
        code: u64,
        frame_type: u64,
    ) -> Result<(), binding::vesper__warp__FrameErr> {
        binding::endpoint_transport_close(&mut self.state, code, frame_type)
    }

    pub fn ticket_ready(&self) -> bool {
        binding::endpoint_ticket_ready(&self.state)
    }

    pub fn take_ticket(
        &mut self,
        now_ms: u64,
    ) -> Result<SessionTicket, binding::EndpointTakeTicketError> {
        binding::endpoint_take_ticket(&mut self.state, &self.tls, now_ms).map(SessionTicket)
    }

    pub fn issue_ticket(
        &mut self,
        now_ms: u64,
        lifetime_secs: u64,
    ) -> Result<SessionTicket, binding::EndpointIssueTicketError> {
        binding::endpoint_issue_ticket(&mut self.state, &self.tls, now_ms, lifetime_secs)
            .map(SessionTicket)
    }

    /// Keep a single server-side owner for this consumable ticket.
    pub fn issue_early_ticket(
        &mut self,
        now_ms: u64,
        lifetime_secs: u64,
    ) -> Result<SessionTicket, binding::EndpointIssueEarlyTicketError> {
        binding::endpoint_issue_early_ticket(&mut self.state, &self.tls, now_ms, lifetime_secs)
            .map(SessionTicket)
    }

    pub fn early_accepted(&self) -> bool {
        self.tls.as_ref().session().accepted()
    }

    /// Number of authenticated DER certificates in peer order.
    pub fn peer_certificate_count(&self) -> u64 {
        binding::quic_tls_peer_certificate_count(&self.tls)
    }

    /// The leaf is entry zero. An absent entry returns an empty vector.
    pub fn peer_certificate(&self, index: u64) -> Vec<u8> {
        binding::quic_tls_peer_certificate(&self.tls, index)
    }

    pub fn resumed(&self) -> bool {
        self.tls.as_ref().session().resumed()
    }

    pub fn ready(&self) -> bool {
        binding::endpoint_ready(&self.state)
    }
}

impl<S> Drop for VesperTransport<S> {
    fn drop(&mut self) {
        binding::endpoint_dispose(&mut self.state);
        binding::quic_tls_close(&mut self.tls);
    }
}

impl<S> Transport for VesperTransport<S> {
    fn open_uni(&mut self) -> Result<u64, TransportError> {
        binding::endpoint_open(&mut self.state, true).map_err(map)
    }

    fn open_bidi(&mut self) -> Result<u64, TransportError> {
        binding::endpoint_open(&mut self.state, false).map_err(map)
    }

    fn write(&mut self, id: u64, data: &[u8]) -> Result<usize, TransportError> {
        binding::endpoint_write(&mut self.state, id, data)
            .map(|len| len as usize)
            .map_err(map)
    }

    fn finish(&mut self, id: u64) -> Result<(), TransportError> {
        binding::endpoint_finish(&mut self.state, id).map_err(map)
    }

    fn read(&mut self, id: u64, out: &mut [u8]) -> Result<ReadOutcome, TransportError> {
        binding::endpoint_read(&mut self.state, id, out)
            .map(|r| ReadOutcome {
                len: r.len as usize,
                fin: r.fin.get(),
            })
            .map_err(map)
    }

    fn reset(&mut self, id: u64, code: Code) {
        binding::endpoint_reset(&mut self.state, id, code.0);
    }

    fn stop_sending(&mut self, id: u64, code: Code) {
        binding::endpoint_stop(&mut self.state, id, code.0);
    }

    fn accept(&mut self) -> Option<u64> {
        binding::endpoint_accept(&mut self.state).into()
    }

    fn close(&mut self, code: Code) {
        let _ = binding::endpoint_close(&mut self.state, code.0);
    }

    fn max_datagram_size(&mut self) -> Option<usize> {
        binding::endpoint_max_datagram(&self.state)
            .get()
            .map(|len| len as usize)
    }

    fn send_datagram(&mut self, data: &[u8]) -> Result<(), TransportError> {
        binding::endpoint_queue(&mut self.state, data).map_err(map)
    }

    fn recv_datagram(&mut self) -> Option<Vec<u8>> {
        let mut data = vec![];
        binding::endpoint_take(&mut self.state, &mut data).then_some(data)
    }

    fn set_priority(&mut self, id: u64, urgency: u8, incremental: bool) {
        binding::endpoint_priority(&mut self.state, id, urgency, incremental);
    }
}
