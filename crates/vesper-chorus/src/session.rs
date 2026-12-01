//! Linear `Session<P>` typestate channels (design §25.2).
//!
//! A protocol is a Rust type built from [`Send`], [`Recv`], [`Select`],
//! [`Offer`], [`Act`], [`Rec`], [`Var`] and [`End`]. Each operation consumes
//! the session and returns it at the next protocol state, so out-of-order
//! use does not compile. Binding a session ([`Session::bind`]) also checks,
//! at run time, that the Rust protocol type is alpha-equivalent to the
//! choreography's projection for that role, and every frame is checked again
//! by a dynamic [`Monitor`] on both sides, so a misbehaving peer that does
//! not use these types is rejected at the receiving boundary.
//!
//! Linearity: `Session`, [`RawSession`] and [`Fault`] are non-`Clone`,
//! `#[must_use]` owners. Their only exits are `close` (at `End`),
//! [`Fault::into_error`] (after a transport failure), and the explicit
//! [`RawSession::fault`] recovery exit. Dropping one any other way is
//! recorded by the [`LeakAuditor`] and the peer is told the channel was
//! abandoned. This is host-library discipline enforced by Rust ownership plus
//! run-time auditing; it is not an implementation of the Vesper source
//! typing rules for `Session[P]`.

use crate::chor::{Choreography, RoleId};
use crate::port::{self, binding};
use crate::project::{LBranch, LocalType, ProjectionError, project};
use std::collections::{HashMap, HashSet, VecDeque};
use std::fmt;
use std::marker::PhantomData;
use std::sync::{Arc, Condvar, Mutex, OnceLock};

// ---------------------------------------------------------------- errors

/// Transport-level failure (`NetFail`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NetFail {
    /// Nothing to receive yet (non-blocking transports only).
    WouldBlock,
    /// The peer dropped or faulted its end of this channel.
    PeerGone,
    /// The network was shut down.
    Closed,
    Timeout,
    Crashed,
    Shutdown,
    /// The peer's bytes on a stream transport could not be decoded (bad
    /// header, unknown record, oversized field, invalid UTF-8).
    Malformed,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ChorusError {
    Projection(ProjectionError),
    UnknownRole(String),
    /// The Rust protocol type does not match the projected local type.
    TypestateMismatch {
        role: String,
        projected: String,
        rust_type: String,
    },
    /// A frame or call does not match the projected local type.
    ProtocolViolation {
        role: String,
        expected: String,
        found: String,
    },
    /// A frame arrived on the wrong channel or between the wrong roles.
    Misrouted {
        channel: u64,
    },
    Decode {
        label: String,
        reason: String,
    },
    Net(NetFail),
}

impl fmt::Display for ChorusError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Projection(e) => write!(f, "{e}"),
            Self::UnknownRole(r) => write!(f, "role `{r}` is not declared"),
            Self::TypestateMismatch {
                role,
                projected,
                rust_type,
            } => write!(
                f,
                "session type for `{role}` is `{rust_type}` but the choreography projects `{projected}`"
            ),
            Self::ProtocolViolation {
                role,
                expected,
                found,
            } => write!(f, "`{role}` expected {expected}, found {found}"),
            Self::Misrouted { channel } => write!(f, "frame misrouted on channel {channel}"),
            Self::Decode { label, reason } => write!(f, "cannot decode `{label}`: {reason}"),
            Self::Net(n) => write!(f, "network failure: {n:?}"),
        }
    }
}

impl std::error::Error for ChorusError {}

impl From<ProjectionError> for ChorusError {
    fn from(e: ProjectionError) -> Self {
        ChorusError::Projection(e)
    }
}

// ---------------------------------------------------------------- frames, messages

/// One message on the wire.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Frame {
    pub channel: u64,
    pub from: RoleId,
    pub to: RoleId,
    /// Per-(channel, from, to) sequence number starting at 0.
    pub seq: u64,
    pub label: String,
    pub payload_ty: String,
    pub body: Vec<u8>,
}

/// A message type that a choreography label carries.
pub trait Message: Sized {
    const LABEL: &'static str;
    /// Payload type name as written in the choreography (empty for `L()`).
    const PAYLOAD: &'static str;
    fn encode(&self, out: &mut Vec<u8>);
    fn decode(bytes: &[u8]) -> Result<Self, String>;
}

/// Type-level role name.
pub trait RoleName {
    const NAME: &'static str;
}

/// Type-level local action name.
pub trait ActionName {
    const NAME: &'static str;
}

/// Declare a zero-sized role marker: `role!(Buyer = "B");`.
#[macro_export]
macro_rules! role {
    ($t:ident = $n:literal) => {
        pub struct $t;
        impl $crate::session::RoleName for $t {
            const NAME: &'static str = $n;
        }
    };
}

/// Declare a payload-free message: `unit_message!(Quit = "Quit");`.
#[macro_export]
macro_rules! unit_message {
    ($t:ident = $l:literal) => {
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
        pub struct $t;
        impl $crate::session::Message for $t {
            const LABEL: &'static str = $l;
            const PAYLOAD: &'static str = "";
            fn encode(&self, _out: &mut Vec<u8>) {}
            fn decode(bytes: &[u8]) -> Result<Self, String> {
                if bytes.is_empty() {
                    Ok($t)
                } else {
                    Err(format!("{} trailing bytes", bytes.len()))
                }
            }
        }
    };
}

/// Declare a message carrying one `u64` (big-endian, exactly 8 bytes).
#[macro_export]
macro_rules! u64_message {
    ($t:ident = $l:literal, $ty:literal) => {
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        pub struct $t(pub u64);
        impl $crate::session::Message for $t {
            const LABEL: &'static str = $l;
            const PAYLOAD: &'static str = $ty;
            fn encode(&self, out: &mut Vec<u8>) {
                out.extend_from_slice(&self.0.to_be_bytes());
            }
            fn decode(bytes: &[u8]) -> Result<Self, String> {
                let arr: [u8; 8] = bytes
                    .try_into()
                    .map_err(|_| format!("expected 8 bytes, got {}", bytes.len()))?;
                Ok($t(u64::from_be_bytes(arr)))
            }
        }
    };
}

/// Longest string body, in bytes, that [`crate::string_message!`]
/// decodes. Public only so that the exported macro can name it.
#[doc(hidden)]
pub const MAX_STRING_MESSAGE_LEN: usize = 4096;

/// Declare a message carrying a UTF-8 string of at most 4096 bytes.
#[macro_export]
macro_rules! string_message {
    ($t:ident = $l:literal, $ty:literal) => {
        #[derive(Debug, Clone, PartialEq, Eq)]
        pub struct $t(pub String);
        impl $crate::session::Message for $t {
            const LABEL: &'static str = $l;
            const PAYLOAD: &'static str = $ty;
            fn encode(&self, out: &mut Vec<u8>) {
                out.extend_from_slice(self.0.as_bytes());
            }
            fn decode(bytes: &[u8]) -> Result<Self, String> {
                if bytes.len() > $crate::session::MAX_STRING_MESSAGE_LEN {
                    return Err(format!("{} bytes exceeds 4096", bytes.len()));
                }
                String::from_utf8(bytes.to_vec())
                    .map($t)
                    .map_err(|e| e.to_string())
            }
        }
    };
}

// ---------------------------------------------------------------- protocol markers

pub struct Send<To, M, Next>(PhantomData<(To, M, Next)>);
pub struct Recv<From, M, Next>(PhantomData<(From, M, Next)>);
/// One labelled branch: message `M`, then protocol `P`.
pub struct Branch<M, P>(PhantomData<(M, P)>);
/// Binary internal choice towards `To`.
pub struct Select<To, L, R>(PhantomData<(To, L, R)>);
/// Binary external choice offered by `From`.
pub struct Offer<From, L, R>(PhantomData<(From, L, R)>);
/// Local action `A`, then `Next`.
pub struct Act<A, Next>(PhantomData<(A, Next)>);
/// `rec` binder (de Bruijn).
pub struct Rec<P>(PhantomData<P>);
/// Reference to the `N`-th enclosing `Rec` (`Z` is the innermost).
pub struct Var<N>(PhantomData<N>);
pub struct Z;
pub struct S<N>(PhantomData<N>);
pub struct End;

/// N-ary internal choice towards `To` over the branch list `Bs` (built with
/// [`branches!`](crate::branches)). The branch is chosen by its message type.
pub struct SelectN<To, Bs>(PhantomData<(To, Bs)>);
/// N-ary external choice offered by `From` over the branch list `Bs`.
pub struct OfferN<From, Bs>(PhantomData<(From, Bs)>);
/// Empty branch list.
pub struct BNil;
/// Branch list cell: branch `B` (a [`Branch`]), then the rest `T`.
pub struct BCons<B, T>(PhantomData<(B, T)>);

/// Fan-out: send the same message `M` to every role of the role list `Tos`
/// (built with [`roles!`](crate::roles)), in order, then `Next`. Describes
/// itself as one `Send` per role, so it matches a choreography that sends
/// `M` from this role to each of them in turn.
pub struct Broadcast<Tos, M, Next>(PhantomData<(Tos, M, Next)>);
/// Fan-in: receive one `M` from every role of `Froms`, in order, then `Next`.
pub struct Gather<Froms, M, Next>(PhantomData<(Froms, M, Next)>);
/// Empty role list.
pub struct RNil;
/// Role list cell.
pub struct RCons<R, T>(PhantomData<(R, T)>);

/// Branch list type: `branches![Branch<A, P>, Branch<B, Q>, ...]`.
#[macro_export]
macro_rules! branches {
    () => { $crate::session::BNil };
    ($h:ty $(, $t:ty)* $(,)?) => {
        $crate::session::BCons<$h, $crate::branches!($($t),*)>
    };
}

/// Role list type: `roles![F1, F2, ...]`.
#[macro_export]
macro_rules! roles {
    () => { $crate::session::RNil };
    ($h:ty $(, $t:ty)* $(,)?) => {
        $crate::session::RCons<$h, $crate::roles!($($t),*)>
    };
}

/// Type-level index of a branch in a branch list (inferred).
pub struct Here;
/// The branch is further down the list.
pub struct There<I>(PhantomData<I>);

/// The branch of list `Self` that carries message `M`, at index `I`. The
/// index is inferred, so `select(&msg)` picks the branch by message type;
/// a message that is not in the list, or appears twice, does not compile:
///
/// ```compile_fail
/// use vesper_chorus::session::{Branch, End, SelectN, Session};
/// use vesper_chorus::{branches, role, unit_message};
/// role!(S = "S");
/// unit_message!(Get = "Get");
/// unit_message!(Put = "Put");
/// unit_message!(Other = "Other");
/// fn f(s: Session<SelectN<S, branches![Branch<Get, End>, Branch<Put, End>]>>) {
///     let _ = s.select(&Other); // `Other` is not a branch
/// }
/// ```
///
/// Using a session in a state it is not in does not compile either:
///
/// ```compile_fail
/// use vesper_chorus::session::{Branch, End, OfferN, Session};
/// use vesper_chorus::{branches, role, unit_message};
/// role!(C = "C");
/// unit_message!(Get = "Get");
/// fn f(s: Session<OfferN<C, branches![Branch<Get, End>]>>) {
///     let _ = s.select(&Get); // an offer cannot select
/// }
/// ```
///
/// The same code with a branch that exists compiles:
///
/// ```
/// use vesper_chorus::session::{Branch, End, SelectN, Session};
/// use vesper_chorus::{branches, role, unit_message};
/// role!(S = "S");
/// unit_message!(Get = "Get");
/// unit_message!(Put = "Put");
/// fn f(s: Session<SelectN<S, branches![Branch<Get, End>, Branch<Put, End>]>>) {
///     if let Ok(s) = s.select(&Put) {
///         s.close();
///     }
/// }
/// ```
pub trait Pick<M, I> {
    /// The protocol after that branch's message.
    type Next;
}
impl<M, P, T> Pick<M, Here> for BCons<Branch<M, P>, T> {
    type Next = P;
}
impl<M, H, T: Pick<M, I>, I> Pick<M, There<I>> for BCons<H, T> {
    type Next = T::Next;
}

/// A type-level list of branches.
pub trait BranchList {
    fn describe_all(cx: &mut Describe<'_>, out: &mut Vec<LBranch>) -> Result<(), ChorusError>;
}
impl BranchList for BNil {
    fn describe_all(_: &mut Describe<'_>, _: &mut Vec<LBranch>) -> Result<(), ChorusError> {
        Ok(())
    }
}
impl<B: BranchSpec, T: BranchList> BranchList for BCons<B, T> {
    fn describe_all(cx: &mut Describe<'_>, out: &mut Vec<LBranch>) -> Result<(), ChorusError> {
        out.push(B::describe_branch(cx)?);
        T::describe_all(cx, out)
    }
}

/// A type-level list of roles.
pub trait RoleList {
    fn names(out: &mut Vec<&'static str>);
}
impl RoleList for RNil {
    fn names(_: &mut Vec<&'static str>) {}
}
impl<R: RoleName, T: RoleList> RoleList for RCons<R, T> {
    fn names(out: &mut Vec<&'static str>) {
        out.push(R::NAME);
        T::names(out);
    }
}

fn role_names<L: RoleList>() -> Vec<&'static str> {
    let mut v = Vec::new();
    L::names(&mut v);
    v
}

pub trait Nat {
    const VALUE: usize;
}
impl Nat for Z {
    const VALUE: usize = 0;
}
impl<N: Nat> Nat for S<N> {
    const VALUE: usize = N::VALUE + 1;
}

/// Context for describing a protocol type as a [`LocalType`].
pub struct Describe<'a> {
    chor: &'a Choreography,
    depth: usize,
}

impl Describe<'_> {
    fn role(&self, name: &str) -> Result<RoleId, ChorusError> {
        self.chor
            .role_id(name)
            .ok_or_else(|| ChorusError::UnknownRole(name.to_owned()))
    }
}

/// Every protocol marker type describes itself as a local session type.
pub trait Protocol {
    fn describe(cx: &mut Describe<'_>) -> Result<LocalType, ChorusError>;
}

/// A branch of `Select`/`Offer`.
pub trait BranchSpec {
    fn describe_branch(cx: &mut Describe<'_>) -> Result<LBranch, ChorusError>;
}

impl<M: Message, P: Protocol> BranchSpec for Branch<M, P> {
    fn describe_branch(cx: &mut Describe<'_>) -> Result<LBranch, ChorusError> {
        Ok(LBranch {
            label: M::LABEL.to_owned(),
            payload: M::PAYLOAD.to_owned(),
            next: P::describe(cx)?,
        })
    }
}

impl Protocol for End {
    fn describe(_: &mut Describe<'_>) -> Result<LocalType, ChorusError> {
        Ok(LocalType::End)
    }
}
impl<To: RoleName, M: Message, N: Protocol> Protocol for Send<To, M, N> {
    fn describe(cx: &mut Describe<'_>) -> Result<LocalType, ChorusError> {
        Ok(LocalType::Send {
            peer: cx.role(To::NAME)?,
            label: M::LABEL.to_owned(),
            payload: M::PAYLOAD.to_owned(),
            next: Box::new(N::describe(cx)?),
        })
    }
}
impl<F: RoleName, M: Message, N: Protocol> Protocol for Recv<F, M, N> {
    fn describe(cx: &mut Describe<'_>) -> Result<LocalType, ChorusError> {
        Ok(LocalType::Recv {
            peer: cx.role(F::NAME)?,
            label: M::LABEL.to_owned(),
            payload: M::PAYLOAD.to_owned(),
            next: Box::new(N::describe(cx)?),
        })
    }
}
impl<To: RoleName, L: BranchSpec, R: BranchSpec> Protocol for Select<To, L, R> {
    fn describe(cx: &mut Describe<'_>) -> Result<LocalType, ChorusError> {
        let peer = cx.role(To::NAME)?;
        let branches = vec![L::describe_branch(cx)?, R::describe_branch(cx)?];
        Ok(LocalType::choice(true, peer, branches))
    }
}
impl<F: RoleName, L: BranchSpec, R: BranchSpec> Protocol for Offer<F, L, R> {
    fn describe(cx: &mut Describe<'_>) -> Result<LocalType, ChorusError> {
        let peer = cx.role(F::NAME)?;
        let branches = vec![L::describe_branch(cx)?, R::describe_branch(cx)?];
        Ok(LocalType::choice(false, peer, branches))
    }
}
/// Describes an n-ary choice. One branch is a plain send or receive (as in
/// projection); no branches describes an empty choice, which no
/// projection produces, so binding it fails with `TypestateMismatch`.
fn describe_choice<Bs: BranchList>(
    cx: &mut Describe<'_>,
    send: bool,
    peer: RoleId,
) -> Result<LocalType, ChorusError> {
    let mut branches = Vec::new();
    Bs::describe_all(cx, &mut branches)?;
    if branches.is_empty() {
        return Ok(if send {
            LocalType::Select { peer, branches }
        } else {
            LocalType::Offer { peer, branches }
        });
    }
    Ok(LocalType::choice(send, peer, branches))
}
impl<To: RoleName, Bs: BranchList> Protocol for SelectN<To, Bs> {
    fn describe(cx: &mut Describe<'_>) -> Result<LocalType, ChorusError> {
        let peer = cx.role(To::NAME)?;
        describe_choice::<Bs>(cx, true, peer)
    }
}
impl<F: RoleName, Bs: BranchList> Protocol for OfferN<F, Bs> {
    fn describe(cx: &mut Describe<'_>) -> Result<LocalType, ChorusError> {
        let peer = cx.role(F::NAME)?;
        describe_choice::<Bs>(cx, false, peer)
    }
}
impl<Tos: RoleList, M: Message, N: Protocol> Protocol for Broadcast<Tos, M, N> {
    fn describe(cx: &mut Describe<'_>) -> Result<LocalType, ChorusError> {
        let mut t = N::describe(cx)?;
        for r in role_names::<Tos>().into_iter().rev() {
            t = LocalType::Send {
                peer: cx.role(r)?,
                label: M::LABEL.to_owned(),
                payload: M::PAYLOAD.to_owned(),
                next: Box::new(t),
            };
        }
        Ok(t)
    }
}
impl<Froms: RoleList, M: Message, N: Protocol> Protocol for Gather<Froms, M, N> {
    fn describe(cx: &mut Describe<'_>) -> Result<LocalType, ChorusError> {
        let mut t = N::describe(cx)?;
        for r in role_names::<Froms>().into_iter().rev() {
            t = LocalType::Recv {
                peer: cx.role(r)?,
                label: M::LABEL.to_owned(),
                payload: M::PAYLOAD.to_owned(),
                next: Box::new(t),
            };
        }
        Ok(t)
    }
}
impl<A: ActionName, N: Protocol> Protocol for Act<A, N> {
    fn describe(cx: &mut Describe<'_>) -> Result<LocalType, ChorusError> {
        Ok(LocalType::Action {
            name: A::NAME.to_owned(),
            next: Box::new(N::describe(cx)?),
        })
    }
}
impl<P: Protocol> Protocol for Rec<P> {
    fn describe(cx: &mut Describe<'_>) -> Result<LocalType, ChorusError> {
        let var = format!("#{}", cx.depth);
        cx.depth += 1;
        let body = P::describe(cx);
        cx.depth -= 1;
        Ok(LocalType::Rec {
            var,
            body: Box::new(body?),
        })
    }
}
impl<N: Nat> Protocol for Var<N> {
    fn describe(cx: &mut Describe<'_>) -> Result<LocalType, ChorusError> {
        match cx.depth.checked_sub(1 + N::VALUE) {
            Some(i) => Ok(LocalType::Var(format!("#{i}"))),
            None => Err(ChorusError::UnknownRole(format!(
                "Var<{}> outside of {} enclosing Rec",
                N::VALUE,
                cx.depth
            ))),
        }
    }
}

/// Describe a protocol type against a choreography's role table.
pub fn describe<P: Protocol>(chor: &Choreography) -> Result<LocalType, ChorusError> {
    P::describe(&mut Describe { chor, depth: 0 })
}

// ---------------------------------------------------------------- auditor

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LeakRecord {
    pub channel: u64,
    pub role: String,
    /// The protocol state the owner was dropped in.
    pub state: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AuditCounts {
    pub opened: u64,
    pub closed: u64,
    pub faulted: u64,
    pub leaked: u64,
    /// Duplicate frames discarded by sequence number.
    pub duplicates_discarded: u64,
}

/// Counts every session owner's exit. A dropped owner is a counted leak.
#[derive(Clone)]
pub struct LeakAuditor {
    inner: Arc<Mutex<binding::vesper__chorus__session__Auditor>>,
}

impl Default for LeakAuditor {
    fn default() -> Self {
        Self::new()
    }
}

impl LeakAuditor {
    pub fn new() -> Self {
        Self {
            inner: Arc::new(Mutex::new(binding::p2_auditor_new())),
        }
    }
    pub fn counts(&self) -> AuditCounts {
        let c = binding::p2_auditor_counts(&self.lock());
        AuditCounts {
            opened: c.opened,
            closed: c.closed,
            faulted: c.faulted,
            leaked: c.leaked,
            duplicates_discarded: c.duplicates_discarded,
        }
    }
    pub fn leaks(&self) -> Vec<LeakRecord> {
        let g = self.lock();
        let r = g.as_ref();
        let chans = r.leak_chan().as_slice();
        let roff = r.leak_role_off().as_slice();
        let rlen = r.leak_role_len().as_slice();
        let soff = r.leak_state_off().as_slice();
        let slen = r.leak_state_len().as_slice();
        let txt = r.txt().as_slice();
        chans
            .iter()
            .enumerate()
            .map(|(i, &channel)| {
                let role =
                    String::from_utf8_lossy(&txt[roff[i] as usize..(roff[i] + rlen[i]) as usize])
                        .into_owned();
                let state =
                    String::from_utf8_lossy(&txt[soff[i] as usize..(soff[i] + slen[i]) as usize])
                        .into_owned();
                LeakRecord {
                    channel,
                    role,
                    state,
                }
            })
            .collect()
    }
    /// Sessions opened but not yet closed, faulted or leaked.
    pub fn open(&self) -> u64 {
        binding::p2_auditor_open(&self.lock())
    }
    fn lock(&self) -> std::sync::MutexGuard<'_, binding::vesper__chorus__session__Auditor> {
        // A poisoned auditor still holds valid counters.
        self.inner.lock().unwrap_or_else(|p| p.into_inner())
    }
    fn opened(&self) {
        binding::p2_auditor_opened(&mut self.lock());
    }
    fn closed(&self) {
        binding::p2_auditor_closed(&mut self.lock());
    }
    fn faulted(&self) {
        binding::p2_auditor_faulted(&mut self.lock());
    }
    fn dup(&self) {
        binding::p2_auditor_dup(&mut self.lock());
    }
    fn leak(&self, rec: LeakRecord) {
        binding::p2_auditor_leak(&mut self.lock(), rec.channel, &rec.role, &rec.state);
    }
}

// ---------------------------------------------------------------- monitor

// The status words of the Vesper monitor and endpoint, mirroring the enums
// of `vesper/src/session.ves`. Only the codes compared here are listed;
// each `match` ends in the remaining code as its fallback arm.

/// `Mon.status` and bind results (`MonStatus`); the fallback is
/// `TypestateMismatch`.
mod mon_status {
    pub(super) const OK: u64 = 0;
    pub(super) const UNKNOWN_ROLE: u64 = 1;
    pub(super) const PROJECTION_ERROR: u64 = 2;
}

/// A monitor step that matched the local type (`StepErr::Ok`).
const STEP_OK: u64 = 0;

/// Endpoint send check results (`EpSendStatus`); the fallback is
/// `NetClosed`.
mod ep_send_status {
    pub(super) const OK: u64 = 0;
    pub(super) const UNKNOWN_ROLE: u64 = 1;
    pub(super) const PROTOCOL_VIOLATION: u64 = 2;
}

/// Endpoint pre-receive check results (`EpPreRecvStatus`); the fallback is
/// `NeedTransport`.
mod ep_pre_recv_status {
    pub(super) const HIT: u64 = 1;
    pub(super) const UNKNOWN_ROLE: u64 = 2;
    pub(super) const PROTOCOL_VIOLATION: u64 = 3;
}

/// Endpoint on-frame results (`EpFrameStatus`); the fallback is
/// `ProtocolViolation`.
mod ep_frame_status {
    pub(super) const ACCEPTED_NOW: u64 = 0;
    pub(super) const BUFFERED: u64 = 1;
    pub(super) const DUPLICATE: u64 = 2;
    pub(super) const MISROUTED: u64 = 3;
}

/// Dynamic checker for one role's projected local type.
pub struct Monitor {
    role: String,
    mon: binding::vesper__chorus__session__Mon,
    cached_current: OnceLock<LocalType>,
}

impl Clone for Monitor {
    fn clone(&self) -> Self {
        Self {
            role: self.role.clone(),
            mon: binding::p2_mon_clone(&self.mon),
            cached_current: OnceLock::new(),
        }
    }
}

impl fmt::Debug for Monitor {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Monitor")
            .field("role", &self.role)
            .field("current", self.current())
            .finish()
    }
}

impl Monitor {
    pub fn new(chor: &Choreography, role: &str) -> Result<Self, ChorusError> {
        let (w, t) = port::encode_chor(chor);
        let mon = binding::p2_mon_new(&w, &t, role);
        match mon.as_ref().status() {
            mon_status::OK => Ok(Self::from_mon(role.to_owned(), mon)),
            mon_status::UNKNOWN_ROLE => Err(ChorusError::UnknownRole(role.to_owned())),
            _ => Err(ChorusError::Projection(port::mon_projection_error(
                &mon.as_ref(),
            ))),
        }
    }

    fn from_mon(role: String, mon: binding::vesper__chorus__session__Mon) -> Self {
        Self {
            role,
            mon,
            cached_current: OnceLock::new(),
        }
    }

    pub fn current(&self) -> &LocalType {
        self.cached_current.get_or_init(|| {
            let mut m = binding::p2_mon_clone(&self.mon);
            binding::p2_mon_emit_current(&mut m);
            port::mon_decode_local(&m.as_ref())
        })
    }

    pub fn is_end(&self) -> bool {
        binding::p2_mon_is_end(&self.mon)
    }

    pub fn role_id(&self, name: &str) -> Option<RoleId> {
        let r = binding::p2_mon_role_id(&self.mon, name);
        (r != port::NONE).then_some(RoleId(r as u16))
    }

    fn expected(&self) -> String {
        let mut m = binding::p2_mon_clone(&self.mon);
        binding::p2_mon_expected(&mut m);
        port::mon_decode_err_a(&m.as_ref())
    }

    fn violation(&self, found: String) -> ChorusError {
        ChorusError::ProtocolViolation {
            role: self.role.clone(),
            expected: self.expected(),
            found,
        }
    }

    fn last_violation(&self) -> ChorusError {
        let r = self.mon.as_ref();
        ChorusError::ProtocolViolation {
            role: self.role.clone(),
            expected: port::mon_decode_err_a(&r),
            found: port::mon_decode_err_b(&r),
        }
    }

    pub fn on_send(&mut self, peer: RoleId, label: &str, payload: &str) -> Result<(), ChorusError> {
        if binding::p2_mon_on_send(&mut self.mon, u64::from(peer.0), label, payload) == STEP_OK {
            self.cached_current.take();
            Ok(())
        } else {
            Err(self.last_violation())
        }
    }

    pub fn on_recv(&mut self, peer: RoleId, label: &str, payload: &str) -> Result<(), ChorusError> {
        if binding::p2_mon_on_recv(&mut self.mon, u64::from(peer.0), label, payload) == STEP_OK {
            self.cached_current.take();
            Ok(())
        } else {
            Err(self.last_violation())
        }
    }

    pub fn on_action(&mut self, name: &str) -> Result<(), ChorusError> {
        if binding::p2_mon_on_action(&mut self.mon, name) == STEP_OK {
            self.cached_current.take();
            Ok(())
        } else {
            Err(self.last_violation())
        }
    }

    /// The role this monitor is waiting to receive from, if any.
    pub fn awaiting(&self) -> Option<RoleId> {
        let r = binding::p2_mon_awaiting(&self.mon);
        (r != port::NONE).then_some(RoleId(r as u16))
    }
}

// ---------------------------------------------------------------- raw linear session

/// Why a [`RawSession`] was abandoned through its recovery exit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FaultReason {
    Net(NetFail),
    /// The peer sent a frame that violates the projection.
    Violation,
    /// The owning node crashed (simulation).
    Crash,
    /// A higher-level protocol superseded the exchange (for example a newer
    /// Raft term).
    Superseded,
}

/// A monitored, transport-agnostic linear session owner. Callers move frames
/// themselves and report each one; the monitor rejects anything outside the
/// projection. Exits: [`close`](Self::close) at `End` or
/// [`fault`](Self::fault).
#[must_use = "a session must be closed at End or explicitly faulted"]
pub struct RawSession {
    channel: u64,
    monitor: Option<Box<Monitor>>,
    auditor: LeakAuditor,
}

impl RawSession {
    pub fn open(
        chor: &Choreography,
        role: &str,
        channel: u64,
        auditor: &LeakAuditor,
    ) -> Result<Self, ChorusError> {
        let monitor = Monitor::new(chor, role)?;
        auditor.opened();
        Ok(Self {
            channel,
            monitor: Some(Box::new(monitor)),
            auditor: auditor.clone(),
        })
    }

    pub fn channel(&self) -> u64 {
        self.channel
    }

    pub fn monitor(&self) -> &Monitor {
        self.monitor.as_ref().expect("live session")
    }

    fn m(&mut self) -> &mut Monitor {
        self.monitor.as_mut().expect("live session")
    }

    pub fn on_send(&mut self, peer: RoleId, label: &str, payload: &str) -> Result<(), ChorusError> {
        self.m().on_send(peer, label, payload)
    }

    pub fn on_recv(&mut self, peer: RoleId, label: &str, payload: &str) -> Result<(), ChorusError> {
        self.m().on_recv(peer, label, payload)
    }

    pub fn on_action(&mut self, name: &str) -> Result<(), ChorusError> {
        self.m().on_action(name)
    }

    pub fn is_end(&self) -> bool {
        self.monitor().is_end()
    }

    /// Close at `End`. Returns the session unchanged if it is not at `End`.
    pub fn close(mut self) -> Result<(), (ChorusError, RawSession)> {
        if !self.is_end() {
            let e = self.monitor().violation("close".to_owned());
            return Err((e, self));
        }
        self.monitor = None;
        self.auditor.closed();
        Ok(())
    }

    /// The recovery exit: abandon the exchange explicitly.
    pub fn fault(mut self, _reason: FaultReason) {
        self.monitor = None;
        self.auditor.faulted();
    }
}

impl Drop for RawSession {
    fn drop(&mut self) {
        if let Some(m) = self.monitor.take() {
            self.auditor.leak(LeakRecord {
                channel: self.channel,
                role: m.role.clone(),
                state: m.expected(),
            });
        }
    }
}

// ---------------------------------------------------------------- transports

/// Frame transport used by typed sessions. Implementations are keyed by
/// `(channel, from, to)`; ordering across different keys is not assumed.
pub trait Transport: std::marker::Send {
    fn send(&mut self, frame: Frame) -> Result<(), NetFail>;
    /// Next available frame for `(channel, from, to)`, if any. Frames may be
    /// returned out of sequence order; the endpoint reorders them.
    fn try_recv(
        &mut self,
        channel: u64,
        from: RoleId,
        to: RoleId,
    ) -> Result<Option<Frame>, NetFail>;
    /// Blocking receive. Non-blocking transports return `WouldBlock`.
    fn recv(&mut self, channel: u64, from: RoleId, to: RoleId) -> Result<Frame, NetFail> {
        match self.try_recv(channel, from, to)? {
            Some(f) => Ok(f),
            None => Err(NetFail::WouldBlock),
        }
    }
    /// The local end `me` of `channel` was dropped or faulted.
    fn abandon(&mut self, _channel: u64, _me: RoleId) {}
    /// The local end `me` of `channel` closed at `End`: nothing more will be
    /// sent or received on it. Stream transports end their streams here.
    fn finish(&mut self, _channel: u64, _me: RoleId) {}
}

#[derive(Default)]
struct MemState {
    queues: HashMap<(u64, RoleId, RoleId), VecDeque<Frame>>,
    abandoned: HashSet<(u64, RoleId)>,
    closed: bool,
}

/// In-memory transport shared by threads. Blocking receives wait on a
/// condition variable without timeouts (no clock is read); they return
/// `PeerGone` when the sender abandoned the channel and `Closed` after
/// [`MemoryNet::shutdown`].
#[derive(Clone, Default)]
pub struct MemoryNet {
    inner: Arc<(Mutex<MemState>, Condvar)>,
}

impl MemoryNet {
    pub fn new() -> Self {
        Self::default()
    }
    pub fn handle(&self) -> Box<dyn Transport> {
        Box::new(self.clone())
    }
    /// Deliver an arbitrary frame (models a peer that does not use the
    /// typed API).
    pub fn inject(&self, frame: Frame) {
        let (m, cv) = &*self.inner;
        let mut g = m.lock().unwrap_or_else(|p| p.into_inner());
        g.queues
            .entry((frame.channel, frame.from, frame.to))
            .or_default()
            .push_back(frame);
        cv.notify_all();
    }
    pub fn shutdown(&self) {
        let (m, cv) = &*self.inner;
        m.lock().unwrap_or_else(|p| p.into_inner()).closed = true;
        cv.notify_all();
    }
    /// Frames sent but never received.
    pub fn undelivered(&self) -> usize {
        let (m, _) = &*self.inner;
        m.lock()
            .unwrap_or_else(|p| p.into_inner())
            .queues
            .values()
            .map(VecDeque::len)
            .sum()
    }
}

impl Transport for MemoryNet {
    fn send(&mut self, frame: Frame) -> Result<(), NetFail> {
        let (m, cv) = &*self.inner;
        let mut g = m.lock().unwrap_or_else(|p| p.into_inner());
        if g.closed {
            return Err(NetFail::Closed);
        }
        if g.abandoned.contains(&(frame.channel, frame.to)) {
            return Err(NetFail::PeerGone);
        }
        g.queues
            .entry((frame.channel, frame.from, frame.to))
            .or_default()
            .push_back(frame);
        cv.notify_all();
        Ok(())
    }
    fn try_recv(
        &mut self,
        channel: u64,
        from: RoleId,
        to: RoleId,
    ) -> Result<Option<Frame>, NetFail> {
        let (m, _) = &*self.inner;
        let mut g = m.lock().unwrap_or_else(|p| p.into_inner());
        if let Some(f) = g
            .queues
            .get_mut(&(channel, from, to))
            .and_then(VecDeque::pop_front)
        {
            return Ok(Some(f));
        }
        if g.abandoned.contains(&(channel, from)) {
            return Err(NetFail::PeerGone);
        }
        if g.closed {
            return Err(NetFail::Closed);
        }
        Ok(None)
    }
    fn recv(&mut self, channel: u64, from: RoleId, to: RoleId) -> Result<Frame, NetFail> {
        let (m, cv) = &*self.inner;
        let mut g = m.lock().unwrap_or_else(|p| p.into_inner());
        loop {
            if let Some(f) = g
                .queues
                .get_mut(&(channel, from, to))
                .and_then(VecDeque::pop_front)
            {
                return Ok(f);
            }
            if g.abandoned.contains(&(channel, from)) {
                return Err(NetFail::PeerGone);
            }
            if g.closed {
                return Err(NetFail::Closed);
            }
            g = cv.wait(g).unwrap_or_else(|p| p.into_inner());
        }
    }
    fn abandon(&mut self, channel: u64, me: RoleId) {
        let (m, cv) = &*self.inner;
        m.lock()
            .unwrap_or_else(|p| p.into_inner())
            .abandoned
            .insert((channel, me));
        cv.notify_all();
    }
}

// ---------------------------------------------------------------- endpoint

struct Endpoint {
    channel: u64,
    me: RoleId,
    monitor: Monitor,
    transport: Box<dyn Transport>,
    frames: Vec<Option<Frame>>,
    auditor: LeakAuditor,
}

impl Endpoint {
    fn send<M: Message>(&mut self, to: &str, msg: &M) -> Result<(), ChorusError> {
        let out = binding::p2_mon_ep_send(&mut self.monitor.mon, to, M::LABEL, M::PAYLOAD);
        match out.status {
            ep_send_status::OK => {
                self.monitor.cached_current.take();
                let mut body = Vec::new();
                msg.encode(&mut body);
                let frame = Frame {
                    channel: self.channel,
                    from: self.me,
                    to: RoleId(out.peer as u16),
                    seq: out.seq,
                    label: M::LABEL.to_owned(),
                    payload_ty: M::PAYLOAD.to_owned(),
                    body,
                };
                self.transport.send(frame).map_err(ChorusError::Net)
            }
            ep_send_status::UNKNOWN_ROLE => Err(ChorusError::UnknownRole(to.to_owned())),
            ep_send_status::PROTOCOL_VIOLATION => Err(self.monitor.last_violation()),
            _ => Err(ChorusError::Net(NetFail::Closed)),
        }
    }

    /// Receive one frame from `from` and check it against the monitor.
    fn recv_checked(&mut self, from: &str, blocking: bool) -> Result<Option<Frame>, ChorusError> {
        let pre = binding::p2_mon_ep_pre_recv(&mut self.monitor.mon, from);
        match pre.status {
            ep_pre_recv_status::HIT => {
                self.monitor.cached_current.take();
                let slot = pre.slot as usize;
                return Ok(Some(self.frames[slot].take().expect("buffered frame")));
            }
            ep_pre_recv_status::UNKNOWN_ROLE => {
                return Err(ChorusError::UnknownRole(from.to_owned()));
            }
            ep_pre_recv_status::PROTOCOL_VIOLATION => return Err(self.monitor.last_violation()),
            _ => {}
        }
        let exp_from = RoleId(pre.peer as u16);
        loop {
            let got = if blocking {
                Some(self.transport.recv(self.channel, exp_from, self.me))
            } else {
                match self.transport.try_recv(self.channel, exp_from, self.me) {
                    Ok(Some(f)) => Some(Ok(f)),
                    Ok(None) => None,
                    Err(e) => Some(Err(e)),
                }
            };
            let frame = match got {
                None => return Ok(None),
                Some(Err(e)) => return Err(ChorusError::Net(e)),
                Some(Ok(f)) => f,
            };
            let slot = self
                .frames
                .iter()
                .position(Option::is_none)
                .unwrap_or(self.frames.len());
            let res = binding::p2_mon_ep_on_frame(
                &mut self.monitor.mon,
                self.channel,
                u64::from(self.me.0),
                pre.peer,
                frame.channel,
                u64::from(frame.from.0),
                u64::from(frame.to.0),
                frame.seq,
                &frame.label,
                &frame.payload_ty,
                slot as u64,
            );
            match res {
                ep_frame_status::ACCEPTED_NOW => {
                    self.monitor.cached_current.take();
                    return Ok(Some(frame));
                }
                ep_frame_status::BUFFERED => {
                    if slot == self.frames.len() {
                        self.frames.push(Some(frame));
                    } else {
                        self.frames[slot] = Some(frame);
                    }
                }
                ep_frame_status::DUPLICATE => self.auditor.dup(),
                ep_frame_status::MISROUTED => {
                    return Err(ChorusError::Misrouted {
                        channel: frame.channel,
                    });
                }
                _ => return Err(self.monitor.last_violation()),
            }
        }
    }
}

fn decode<M: Message>(f: &Frame) -> Result<M, ChorusError> {
    if f.label != M::LABEL || f.payload_ty != M::PAYLOAD {
        return Err(ChorusError::Decode {
            label: f.label.clone(),
            reason: format!("expected {}({})", M::LABEL, M::PAYLOAD),
        });
    }
    M::decode(&f.body).map_err(|reason| ChorusError::Decode {
        label: f.label.clone(),
        reason,
    })
}

// ---------------------------------------------------------------- fault owner

/// A session that failed. Its only exit is [`Fault::into_error`], which
/// hands the error to the recovery handler.
#[must_use = "a faulted session must be handed to a recovery handler"]
pub struct Fault {
    error: ChorusError,
    armed: Option<Box<(LeakAuditor, LeakRecord)>>,
}

impl Fault {
    pub fn error(&self) -> &ChorusError {
        &self.error
    }
    pub fn into_error(mut self) -> ChorusError {
        if let Some(armed) = self.armed.take() {
            armed.0.faulted();
        }
        self.error.clone()
    }
}

impl fmt::Debug for Fault {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Fault({:?})", self.error)
    }
}

impl Drop for Fault {
    fn drop(&mut self) {
        if let Some(armed) = self.armed.take() {
            let (a, rec) = *armed;
            a.leak(rec);
        }
    }
}

// ---------------------------------------------------------------- typed session

/// Linear typestate channel at protocol state `P` (with recursion
/// environment `E`).
#[must_use = "a session must be driven to End and closed"]
pub struct Session<P, E = ()> {
    ep: Option<Endpoint>,
    _p: PhantomData<fn() -> (P, E)>,
}

/// Result of a non-blocking receive.
#[must_use]
pub enum TryRecv<Ok, S> {
    Ready(Ok),
    /// Nothing yet: the session comes back unchanged.
    Empty(S),
    Fault(Fault),
}

impl<P, E> Session<P, E> {
    fn wrap(ep: Endpoint) -> Self {
        Session {
            ep: Some(ep),
            _p: PhantomData,
        }
    }
    fn take(&mut self) -> Endpoint {
        self.ep.take().expect("live session")
    }
    fn advance<Q, F>(mut self) -> Session<Q, F> {
        Session::wrap(self.take())
    }
    pub fn channel(&self) -> u64 {
        self.ep.as_ref().map_or(0, |e| e.channel)
    }
    /// The dynamic monitor's view of the remaining protocol.
    pub fn remaining(&self) -> Option<&LocalType> {
        self.ep.as_ref().map(|e| e.monitor.current())
    }
}

fn fault(mut ep: Endpoint, error: ChorusError) -> Fault {
    ep.transport.abandon(ep.channel, ep.me);
    let rec = LeakRecord {
        channel: ep.channel,
        role: ep.monitor.role.clone(),
        state: ep.monitor.expected(),
    };
    Fault {
        error,
        armed: Some(Box::new((ep.auditor.clone(), rec))),
    }
}

impl<P: Protocol> Session<P, ()> {
    /// Bind `role`'s end of `channel`, checking that `P` is the projection of
    /// `chor` for `role`.
    pub fn bind(
        chor: &Choreography,
        role: &str,
        channel: u64,
        transport: Box<dyn Transport>,
        auditor: &LeakAuditor,
    ) -> Result<Self, ChorusError> {
        let me = chor
            .role_id(role)
            .ok_or_else(|| ChorusError::UnknownRole(role.to_owned()))?;
        let rust = match describe::<P>(chor) {
            Ok(r) => r,
            Err(e) => {
                project(chor, role)?;
                return Err(e);
            }
        };
        let (w, t) = port::encode_chor_with_local(chor, &rust);
        let mon = binding::p2_mon_bind(&w, &t, role);
        match mon.as_ref().status() {
            mon_status::OK => {
                auditor.opened();
                Ok(Session::wrap(Endpoint {
                    channel,
                    me,
                    monitor: Monitor::from_mon(role.to_owned(), mon),
                    transport,
                    frames: Vec::new(),
                    auditor: auditor.clone(),
                }))
            }
            mon_status::UNKNOWN_ROLE => Err(ChorusError::UnknownRole(role.to_owned())),
            mon_status::PROJECTION_ERROR => Err(ChorusError::Projection(
                port::mon_projection_error(&mon.as_ref()),
            )),
            _ => {
                let projected = port::mon_decode_local(&mon.as_ref());
                Err(ChorusError::TypestateMismatch {
                    role: role.to_owned(),
                    projected: projected.render(chor),
                    rust_type: rust.render(chor),
                })
            }
        }
    }
}

impl<To: RoleName, M: Message, N, E> Session<Send<To, M, N>, E> {
    pub fn send(mut self, msg: &M) -> Result<Session<N, E>, Fault> {
        let mut ep = self.take();
        match ep.send(To::NAME, msg) {
            Ok(()) => Ok(Session::wrap(ep)),
            Err(e) => Err(fault(ep, e)),
        }
    }
}

impl<F: RoleName, M: Message, N, E> Session<Recv<F, M, N>, E> {
    pub fn recv(mut self) -> Result<(M, Session<N, E>), Fault> {
        let mut ep = self.take();
        let r = ep
            .recv_checked(F::NAME, true)
            .and_then(|f| decode::<M>(&f.expect("blocking receive returns a frame")));
        match r {
            Ok(m) => Ok((m, Session::wrap(ep))),
            Err(e) => Err(fault(ep, e)),
        }
    }

    pub fn try_recv(mut self) -> TryRecv<(M, Session<N, E>), Self> {
        let mut ep = self.take();
        match ep.recv_checked(F::NAME, false) {
            Ok(None) => TryRecv::Empty(Session::wrap(ep)),
            Ok(Some(f)) => match decode::<M>(&f) {
                Ok(m) => TryRecv::Ready((m, Session::wrap(ep))),
                Err(e) => TryRecv::Fault(fault(ep, e)),
            },
            Err(e) => TryRecv::Fault(fault(ep, e)),
        }
    }
}

impl<To: RoleName, ML: Message, PL, MR: Message, PR, E>
    Session<Select<To, Branch<ML, PL>, Branch<MR, PR>>, E>
{
    pub fn select_left(mut self, msg: &ML) -> Result<Session<PL, E>, Fault> {
        let mut ep = self.take();
        match ep.send(To::NAME, msg) {
            Ok(()) => Ok(Session::wrap(ep)),
            Err(e) => Err(fault(ep, e)),
        }
    }
    pub fn select_right(mut self, msg: &MR) -> Result<Session<PR, E>, Fault> {
        let mut ep = self.take();
        match ep.send(To::NAME, msg) {
            Ok(()) => Ok(Session::wrap(ep)),
            Err(e) => Err(fault(ep, e)),
        }
    }
}

/// The branch a peer selected.
pub enum Offered<ML, PL, MR, PR, E> {
    Left(ML, Session<PL, E>),
    Right(MR, Session<PR, E>),
}

impl<F: RoleName, ML: Message, PL, MR: Message, PR, E>
    Session<Offer<F, Branch<ML, PL>, Branch<MR, PR>>, E>
{
    fn branch(ep: Endpoint, f: Frame) -> Result<Offered<ML, PL, MR, PR, E>, Fault> {
        if f.label == ML::LABEL {
            match decode::<ML>(&f) {
                Ok(m) => Ok(Offered::Left(m, Session::wrap(ep))),
                Err(e) => Err(fault(ep, e)),
            }
        } else {
            match decode::<MR>(&f) {
                Ok(m) => Ok(Offered::Right(m, Session::wrap(ep))),
                Err(e) => Err(fault(ep, e)),
            }
        }
    }

    pub fn offer(mut self) -> Result<Offered<ML, PL, MR, PR, E>, Fault> {
        let mut ep = self.take();
        match ep.recv_checked(F::NAME, true) {
            Ok(f) => Self::branch(ep, f.expect("blocking receive returns a frame")),
            Err(e) => Err(fault(ep, e)),
        }
    }

    pub fn try_offer(mut self) -> TryRecv<Offered<ML, PL, MR, PR, E>, Self> {
        let mut ep = self.take();
        match ep.recv_checked(F::NAME, false) {
            Ok(None) => TryRecv::Empty(Session::wrap(ep)),
            Ok(Some(f)) => match Self::branch(ep, f) {
                Ok(o) => TryRecv::Ready(o),
                Err(fl) => TryRecv::Fault(fl),
            },
            Err(e) => TryRecv::Fault(fault(ep, e)),
        }
    }
}

impl<A: ActionName, N, E> Session<Act<A, N>, E> {
    /// Record that the local action ran.
    pub fn act(mut self) -> Session<N, E> {
        let mut ep = self.take();
        ep.monitor
            .on_action(A::NAME)
            .expect("bind checked the action against the projection");
        Session::wrap(ep)
    }
}

impl<P, E> Session<Rec<P>, E> {
    pub fn enter(self) -> Session<P, (P, E)> {
        self.advance()
    }
}

impl<P, E> Session<Var<Z>, (P, E)> {
    /// Jump back to the innermost enclosing `Rec`.
    pub fn repeat(self) -> Session<P, (P, E)> {
        self.advance()
    }
}

impl<N, P, E> Session<Var<S<N>>, (P, E)> {
    /// Leave the innermost `Rec` scope.
    pub fn pop(self) -> Session<Var<N>, E> {
        self.advance()
    }
}

impl<E> Session<End, E> {
    pub fn close(mut self) {
        let mut ep = self.take();
        debug_assert!(ep.monitor.is_end());
        ep.transport.finish(ep.channel, ep.me);
        ep.auditor.closed();
    }
}

// ---------------------------------------------------------------- n-ary choice, fan-out

impl<To: RoleName, Bs, E> Session<SelectN<To, Bs>, E> {
    /// Select the branch that carries `M` (its index `I` is inferred).
    pub fn select<M: Message, I>(mut self, msg: &M) -> Result<Session<Bs::Next, E>, Fault>
    where
        Bs: Pick<M, I>,
    {
        let mut ep = self.take();
        match ep.send(To::NAME, msg) {
            Ok(()) => Ok(Session::wrap(ep)),
            Err(e) => Err(fault(ep, e)),
        }
    }
}

/// A received n-ary choice, not yet matched against the branch list `Bs`.
/// Walk it with [`Choice::split`]. It is a linear owner like [`Session`].
#[must_use = "a received choice must be matched to its branch"]
pub struct Choice<Bs, E> {
    ep: Option<Endpoint>,
    frame: Frame,
    _p: PhantomData<fn() -> (Bs, E)>,
}

/// One step of matching a [`Choice`]: the first branch of the list, or the
/// rest of the list.
pub enum Case<M, S, Rest> {
    This(M, S),
    Other(Rest),
}

impl<Bs, E> Choice<Bs, E> {
    /// The label the peer selected.
    pub fn label(&self) -> &str {
        &self.frame.label
    }
    fn take(&mut self) -> Endpoint {
        self.ep.take().expect("live choice")
    }
}

impl<M: Message, P, T, E> Choice<BCons<Branch<M, P>, T>, E> {
    /// Is the selected branch the first one in the list?
    #[allow(clippy::type_complexity)]
    pub fn split(mut self) -> Result<Case<M, Session<P, E>, Choice<T, E>>, Fault> {
        let ep = self.take();
        let frame = std::mem::replace(
            &mut self.frame,
            Frame {
                channel: 0,
                from: RoleId(0),
                to: RoleId(0),
                seq: 0,
                label: String::new(),
                payload_ty: String::new(),
                body: Vec::new(),
            },
        );
        if frame.label == M::LABEL && frame.payload_ty == M::PAYLOAD {
            match decode::<M>(&frame) {
                Ok(m) => Ok(Case::This(m, Session::wrap(ep))),
                Err(e) => Err(fault(ep, e)),
            }
        } else {
            Ok(Case::Other(Choice {
                ep: Some(ep),
                frame,
                _p: PhantomData,
            }))
        }
    }
}

impl<E> Choice<BNil, E> {
    /// No branch matched. The monitor accepted the frame against the
    /// projection, and binding checked the branch list against the same
    /// projection, so this is unreachable for a bound session; it is still a
    /// typed fault rather than a panic.
    pub fn exhausted(mut self) -> Fault {
        let ep = self.take();
        let found = format!("label {}", self.frame.label);
        let e = ep.monitor.violation(found);
        fault(ep, e)
    }
}

impl<Bs, E> Drop for Choice<Bs, E> {
    fn drop(&mut self) {
        if let Some(mut ep) = self.ep.take() {
            ep.transport.abandon(ep.channel, ep.me);
            ep.auditor.leak(LeakRecord {
                channel: ep.channel,
                role: ep.monitor.role.clone(),
                state: format!("unmatched choice {}", self.frame.label),
            });
        }
    }
}

impl<F: RoleName, Bs, E> Session<OfferN<F, Bs>, E> {
    pub fn offer(mut self) -> Result<Choice<Bs, E>, Fault> {
        let mut ep = self.take();
        match ep.recv_checked(F::NAME, true) {
            Ok(f) => Ok(Choice {
                ep: Some(ep),
                frame: f.expect("blocking receive returns a frame"),
                _p: PhantomData,
            }),
            Err(e) => Err(fault(ep, e)),
        }
    }

    pub fn try_offer(mut self) -> TryRecv<Choice<Bs, E>, Self> {
        let mut ep = self.take();
        match ep.recv_checked(F::NAME, false) {
            Ok(None) => TryRecv::Empty(Session::wrap(ep)),
            Ok(Some(frame)) => TryRecv::Ready(Choice {
                ep: Some(ep),
                frame,
                _p: PhantomData,
            }),
            Err(e) => TryRecv::Fault(fault(ep, e)),
        }
    }
}

impl<Tos: RoleList, M: Message, N, E> Session<Broadcast<Tos, M, N>, E> {
    /// Send `msg` to every role of `Tos`, in order.
    pub fn broadcast(mut self, msg: &M) -> Result<Session<N, E>, Fault> {
        let mut ep = self.take();
        for to in role_names::<Tos>() {
            if let Err(e) = ep.send(to, msg) {
                return Err(fault(ep, e));
            }
        }
        Ok(Session::wrap(ep))
    }
}

impl<Froms: RoleList, M: Message, N, E> Session<Gather<Froms, M, N>, E> {
    /// Receive one `M` from every role of `Froms`, in order (blocking).
    /// Frames from later roles that arrive early are buffered by the
    /// transport meanwhile.
    pub fn gather(mut self) -> Result<(Vec<M>, Session<N, E>), Fault> {
        let mut ep = self.take();
        let mut out = Vec::new();
        for from in role_names::<Froms>() {
            let r = ep
                .recv_checked(from, true)
                .and_then(|f| decode::<M>(&f.expect("blocking receive returns a frame")));
            match r {
                Ok(m) => out.push(m),
                Err(e) => return Err(fault(ep, e)),
            }
        }
        Ok((out, Session::wrap(ep)))
    }
}

impl<P, E> Drop for Session<P, E> {
    fn drop(&mut self) {
        if let Some(mut ep) = self.ep.take() {
            ep.transport.abandon(ep.channel, ep.me);
            ep.auditor.leak(LeakRecord {
                channel: ep.channel,
                role: ep.monitor.role.clone(),
                state: ep.monitor.expected(),
            });
        }
    }
}
