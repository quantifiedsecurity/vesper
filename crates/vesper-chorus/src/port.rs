//! The Vesper library (port wave P3b lane 6, #1068), the only build:
//! parsing, well-formedness, projection, duality and exploration forward to
//! the Vesper library `chorus` (`vesper/`) through the generated binding
//! (`port/binding.rs`). Only the representation adapters live here: the
//! encoding of the crate's trees as words and text, and the decoding of
//! the library's result words.
//!
//! Inputs are words plus one text buffer: a string is `(offset, length)`
//! into the text. Trees are written in postorder (children first) so that
//! the library rebuilds them with a value stack, without recursion, and
//! interns every local type on the way. The forms are listed in
//! `vesper/src/lib.ves`. Results use the same forms with one word per
//! string: a symbol id into the library's symbol table, read here from the
//! returned handle.

use crate::check::{ExploreError, ExploreLimits, ExploreReport};
use crate::chor::{Choreography, GBranch, GlobalChor, RoleId, WellFormedError};
use crate::parse::{ParseError, ParseErrorKind};
use crate::project::{LBranch, LocalType, PayloadMismatch, ProjectionError, Unmergeable};
use crate::raft::{Violation, WireError};
use std::collections::BTreeMap;

// Generated and committed, but kept outside src/ so formatters, which
// check every file under src/, never reflow it (see the porting recipe).
#[allow(unsafe_code, missing_docs, dead_code, unused_variables, clippy::all)]
#[rustfmt::skip]
#[path = "../port/binding.rs"]
pub(crate) mod binding;

/// Live sequence allocations of the Vesper library (for leak tests).
pub fn live_allocations() -> i64 {
    binding::live_allocations()
}

// ---------------------------------------------------------------- word codes
//
// The word codes of the library's inputs and results, mirroring the enums
// of `vesper/src/*.ves` (each module is named after its enum). Only the
// codes the adapters compare or write are listed; the last code of each
// decoded set is the fallback arm of its `match`.

/// The library's `none()` (`vesper/src/util.ves`): no role, no index, no
/// vote.
pub(crate) const NONE: u64 = u64::MAX;

/// The first word of a result (`Out`, `vesper/src/util.ves`).
const OUT_OK: u64 = 0;

/// Tags of global tree nodes (`GTag`, `vesper/src/util.ves`).
mod gtag {
    pub(super) const COMM: u64 = 1;
    pub(super) const LOCAL: u64 = 2;
    pub(super) const REC: u64 = 3;
    pub(super) const VAR: u64 = 4;
    pub(super) const END: u64 = 5;
}

/// Tags of local-type nodes (`LTag`, `vesper/src/util.ves`).
mod ltag {
    pub(super) const SEND: u64 = 1;
    pub(super) const RECV: u64 = 2;
    pub(super) const SELECT: u64 = 3;
    pub(super) const OFFER: u64 = 4;
    pub(super) const ACTION: u64 = 5;
    pub(super) const REC: u64 = 6;
    pub(super) const VAR: u64 = 7;
    pub(super) const END: u64 = 8;
}

/// Well-formedness error codes (`Wf`, `vesper/src/util.ves`); the
/// fallback is `TooDeep`.
mod wf {
    pub(super) const NO_ROLES: u64 = 0;
    pub(super) const TOO_MANY_ROLES: u64 = 1;
    pub(super) const DUPLICATE_ROLE: u64 = 2;
    pub(super) const BAD_IDENTIFIER: u64 = 3;
    pub(super) const UNKNOWN_ROLE: u64 = 4;
    pub(super) const SELF_COMMUNICATION: u64 = 5;
    pub(super) const EMPTY_CHOICE: u64 = 6;
    pub(super) const DUPLICATE_LABEL: u64 = 7;
    pub(super) const SHADOWED_RECURSION_VARIABLE: u64 = 8;
    pub(super) const UNBOUND_RECURSION_VARIABLE: u64 = 9;
    pub(super) const UNGUARDED_RECURSION: u64 = 10;
    pub(super) const UNUSED_ROLE: u64 = 11;
    pub(super) const TOO_LARGE: u64 = 12;
}

/// Merge failures (`Mf`, `vesper/src/project.ves`); the fallback is
/// `PayloadMismatch`.
mod mf {
    pub(super) const UNMERGEABLE: u64 = 1;
}

/// Parse error kinds (`PErr`, `vesper/src/parse.ves`); the fallback is
/// `Invalid`.
mod perr {
    pub(super) const TOO_LONG: u64 = 0;
    pub(super) const UNEXPECTED_CHAR: u64 = 1;
    pub(super) const UNEXPECTED_TOKEN: u64 = 2;
    pub(super) const UNEXPECTED_EOF: u64 = 3;
    pub(super) const UNKNOWN_ROLE: u64 = 4;
    pub(super) const IDENTIFIER_TOO_LONG: u64 = 5;
    pub(super) const UNREACHABLE: u64 = 6;
    pub(super) const TOO_DEEP: u64 = 7;
    pub(super) const TOO_LARGE: u64 = 8;
}

/// Explorer error kinds (`XErr`, `vesper/src/explore.ves`); the fallback
/// is `StateBudgetExceeded`.
mod xerr {
    pub(super) const PROJECTION: u64 = 1;
    pub(super) const DEADLOCK: u64 = 2;
    pub(super) const UNEXPECTED_MESSAGE: u64 = 3;
    pub(super) const ORPHANS: u64 = 4;
}

/// Invariant violation kinds (`ViolKind`, `vesper/src/wire.ves`); the
/// fallback is `RecoveryInconsistent`.
mod viol_kind {
    pub(super) const ELECTION_SAFETY: u64 = 0;
    pub(super) const LOG_MATCHING: u64 = 1;
    pub(super) const COMMITTED_DIVERGENCE: u64 = 2;
    pub(super) const COMPACTED_ENTRY_CHANGED: u64 = 3;
    pub(super) const RECOVERY_LOST_STATE: u64 = 4;
}

// ---------------------------------------------------------------- encoding

#[derive(Default)]
struct Enc {
    w: Vec<u64>,
    t: Vec<u8>,
}

enum GItem<'a> {
    Enter(&'a GlobalChor),
    Exit(&'a GlobalChor),
}

enum LItem<'a> {
    Enter(&'a LocalType),
    Exit(&'a LocalType),
}

impl Enc {
    fn s(&mut self, s: &str) {
        self.w.push(self.t.len() as u64);
        self.w.push(s.len() as u64);
        self.t.extend_from_slice(s.as_bytes());
    }

    fn roles(&mut self, roles: &[String]) {
        self.w.push(roles.len() as u64);
        for r in roles {
            self.s(r);
        }
    }

    /// `nroles roles.. ntree tree..`.
    fn chor(&mut self, chor: &Choreography) {
        self.roles(chor.roles());
        self.global(chor.body());
    }

    /// `ntree tree..`, in postorder.
    fn global(&mut self, g: &GlobalChor) {
        let at = self.w.len();
        self.w.push(0);
        let mut stack = vec![GItem::Enter(g)];
        while let Some(item) = stack.pop() {
            match item {
                GItem::Enter(g) => {
                    stack.push(GItem::Exit(g));
                    match g {
                        GlobalChor::Comm { branches, .. } => {
                            stack.extend(branches.iter().rev().map(|b| GItem::Enter(&b.next)))
                        }
                        GlobalChor::Local { next, .. } => stack.push(GItem::Enter(next)),
                        GlobalChor::Rec { body, .. } => stack.push(GItem::Enter(body)),
                        GlobalChor::Var(_) | GlobalChor::End => {}
                    }
                }
                GItem::Exit(g) => match g {
                    GlobalChor::End => self.w.push(gtag::END),
                    GlobalChor::Var(v) => {
                        self.w.push(gtag::VAR);
                        self.s(v);
                    }
                    GlobalChor::Rec { var, .. } => {
                        self.w.push(gtag::REC);
                        self.s(var);
                    }
                    GlobalChor::Local { role, action, .. } => {
                        self.w.push(gtag::LOCAL);
                        self.w.push(u64::from(role.0));
                        self.s(action);
                    }
                    GlobalChor::Comm { from, to, branches } => {
                        self.w.push(gtag::COMM);
                        self.w.push(u64::from(from.0));
                        self.w.push(u64::from(to.0));
                        self.w.push(branches.len() as u64);
                        for b in branches {
                            self.s(&b.label);
                            self.s(&b.payload);
                        }
                    }
                },
            }
        }
        self.w[at] = (self.w.len() - at - 1) as u64;
    }

    /// `len local..`, in postorder.
    fn local(&mut self, l: &LocalType) {
        let at = self.w.len();
        self.w.push(0);
        let mut stack = vec![LItem::Enter(l)];
        while let Some(item) = stack.pop() {
            match item {
                LItem::Enter(l) => {
                    stack.push(LItem::Exit(l));
                    match l {
                        LocalType::Send { next, .. }
                        | LocalType::Recv { next, .. }
                        | LocalType::Action { next, .. } => stack.push(LItem::Enter(next)),
                        LocalType::Rec { body, .. } => stack.push(LItem::Enter(body)),
                        LocalType::Select { branches, .. } | LocalType::Offer { branches, .. } => {
                            stack.extend(branches.iter().rev().map(|b| LItem::Enter(&b.next)))
                        }
                        LocalType::Var(_) | LocalType::End => {}
                    }
                }
                LItem::Exit(l) => match l {
                    LocalType::End => self.w.push(ltag::END),
                    LocalType::Var(v) => {
                        self.w.push(ltag::VAR);
                        self.s(v);
                    }
                    LocalType::Rec { var, .. } => {
                        self.w.push(ltag::REC);
                        self.s(var);
                    }
                    LocalType::Action { name, .. } => {
                        self.w.push(ltag::ACTION);
                        self.s(name);
                    }
                    LocalType::Send {
                        peer,
                        label,
                        payload,
                        ..
                    }
                    | LocalType::Recv {
                        peer,
                        label,
                        payload,
                        ..
                    } => {
                        let send = matches!(l, LocalType::Send { .. });
                        self.w.push(if send { ltag::SEND } else { ltag::RECV });
                        self.w.push(u64::from(peer.0));
                        self.s(label);
                        self.s(payload);
                    }
                    LocalType::Select { peer, branches } | LocalType::Offer { peer, branches } => {
                        let select = matches!(l, LocalType::Select { .. });
                        self.w.push(if select { ltag::SELECT } else { ltag::OFFER });
                        self.w.push(u64::from(peer.0));
                        self.w.push(branches.len() as u64);
                        for b in branches {
                            self.s(&b.label);
                            self.s(&b.payload);
                        }
                    }
                },
            }
        }
        self.w[at] = (self.w.len() - at - 1) as u64;
    }
}

// ---------------------------------------------------------------- decoding

/// The result words of one call, with the symbol table they refer to.
struct Out<'a> {
    w: &'a [u64],
    pos: usize,
    off: &'a [u64],
    len: &'a [u64],
    txt: &'a [u8],
}

impl<'a> Out<'a> {
    fn from_slices(w: &'a [u64], off: &'a [u64], len: &'a [u64], txt: &'a [u8]) -> Self {
        Self {
            w,
            pos: 0,
            off,
            len,
            txt,
        }
    }

    fn new(c: &'a binding::CRef<'a>) -> Self {
        Self::from_slices(
            c.out().as_slice(),
            c.sy_off().as_slice(),
            c.sy_len().as_slice(),
            c.sy_txt().as_slice(),
        )
    }

    fn word(&mut self) -> u64 {
        let x = self.w.get(self.pos).copied().unwrap_or(0);
        self.pos += 1;
        x
    }

    fn usize(&mut self) -> usize {
        self.word() as usize
    }

    fn role(&mut self) -> RoleId {
        RoleId(self.word() as u16)
    }

    fn text(&self, y: u64) -> String {
        let y = y as usize;
        let (Some(&o), Some(&n)) = (self.off.get(y), self.len.get(y)) else {
            return String::new();
        };
        let bytes = &self.txt[o as usize..(o + n) as usize];
        String::from_utf8_lossy(bytes).into_owned()
    }

    fn string(&mut self) -> String {
        let y = self.word();
        self.text(y)
    }

    fn strings(&mut self, n: usize) -> Vec<String> {
        (0..n).map(|_| self.string()).collect()
    }

    /// A global tree of the parser's output, up to the end of the words.
    fn global(&mut self) -> GlobalChor {
        let mut vs: Vec<GlobalChor> = Vec::new();
        while self.pos < self.w.len() {
            let g = match self.word() {
                gtag::END => GlobalChor::End,
                gtag::VAR => GlobalChor::Var(self.string()),
                gtag::REC => {
                    let var = self.string();
                    let body = Box::new(vs.pop().unwrap_or(GlobalChor::End));
                    GlobalChor::Rec { var, body }
                }
                gtag::LOCAL => {
                    let role = self.role();
                    let action = self.string();
                    let next = Box::new(vs.pop().unwrap_or(GlobalChor::End));
                    GlobalChor::Local { role, action, next }
                }
                // `gtag::COMM`
                _ => {
                    let from = self.role();
                    let to = self.role();
                    let n = self.usize();
                    let nexts = vs.split_off(vs.len().saturating_sub(n));
                    let branches = nexts
                        .into_iter()
                        .map(|next| GBranch {
                            label: self.string(),
                            payload: self.string(),
                            next,
                        })
                        .collect();
                    GlobalChor::Comm { from, to, branches }
                }
            };
            vs.push(g);
        }
        vs.pop().unwrap_or(GlobalChor::End)
    }

    /// A local type of `len` words.
    fn local(&mut self, len: usize) -> LocalType {
        let end = self.pos + len;
        let mut vs: Vec<LocalType> = Vec::new();
        while self.pos < end {
            let tag = self.word();
            let l = match tag {
                ltag::END => LocalType::End,
                ltag::VAR => LocalType::Var(self.string()),
                ltag::REC => LocalType::Rec {
                    var: self.string(),
                    body: Box::new(vs.pop().unwrap_or(LocalType::End)),
                },
                ltag::ACTION => LocalType::Action {
                    name: self.string(),
                    next: Box::new(vs.pop().unwrap_or(LocalType::End)),
                },
                ltag::SEND | ltag::RECV => {
                    let peer = self.role();
                    let label = self.string();
                    let payload = self.string();
                    let next = Box::new(vs.pop().unwrap_or(LocalType::End));
                    if tag == ltag::SEND {
                        LocalType::Send {
                            peer,
                            label,
                            payload,
                            next,
                        }
                    } else {
                        LocalType::Recv {
                            peer,
                            label,
                            payload,
                            next,
                        }
                    }
                }
                // `ltag::SELECT` or `ltag::OFFER`
                _ => {
                    let peer = self.role();
                    let n = self.usize();
                    let nexts = vs.split_off(vs.len().saturating_sub(n));
                    let branches = nexts
                        .into_iter()
                        .map(|next| LBranch {
                            label: self.string(),
                            payload: self.string(),
                            next,
                        })
                        .collect();
                    if tag == ltag::SELECT {
                        LocalType::Select { peer, branches }
                    } else {
                        LocalType::Offer { peer, branches }
                    }
                }
            };
            vs.push(l);
        }
        vs.pop().unwrap_or(LocalType::End)
    }

    fn well_formed(&mut self) -> WellFormedError {
        match self.word() {
            wf::NO_ROLES => WellFormedError::NoRoles,
            wf::TOO_MANY_ROLES => WellFormedError::TooManyRoles {
                count: self.usize(),
            },
            wf::DUPLICATE_ROLE => WellFormedError::DuplicateRole {
                name: self.string(),
            },
            wf::BAD_IDENTIFIER => WellFormedError::BadIdentifier {
                ident: self.string(),
            },
            wf::UNKNOWN_ROLE => WellFormedError::UnknownRole { role: self.role() },
            wf::SELF_COMMUNICATION => WellFormedError::SelfCommunication {
                role: self.string(),
            },
            wf::EMPTY_CHOICE => WellFormedError::EmptyChoice {
                from: self.string(),
                to: self.string(),
            },
            wf::DUPLICATE_LABEL => WellFormedError::DuplicateLabel {
                from: self.string(),
                to: self.string(),
                label: self.string(),
            },
            wf::SHADOWED_RECURSION_VARIABLE => {
                WellFormedError::ShadowedRecursionVariable { var: self.string() }
            }
            wf::UNBOUND_RECURSION_VARIABLE => {
                WellFormedError::UnboundRecursionVariable { var: self.string() }
            }
            wf::UNGUARDED_RECURSION => WellFormedError::UnguardedRecursion { var: self.string() },
            wf::UNUSED_ROLE => WellFormedError::UnusedRole {
                name: self.string(),
            },
            wf::TOO_LARGE => WellFormedError::TooLarge {
                nodes: self.usize(),
            },
            _ => WellFormedError::TooDeep {
                depth: self.usize(),
            },
        }
    }

    fn projection(&mut self) -> ProjectionError {
        if self.word() == mf::UNMERGEABLE {
            let role = self.string();
            let decider = self.string();
            let notified = self.string();
            let n = self.usize();
            let path = self.strings(n);
            ProjectionError::Unmergeable(Box::new(Unmergeable {
                role,
                decider,
                notified,
                path,
                left_label: self.string(),
                right_label: self.string(),
                left: self.string(),
                right: self.string(),
            }))
        } else {
            ProjectionError::PayloadMismatch(Box::new(PayloadMismatch {
                role: self.string(),
                peer: self.string(),
                label: self.string(),
                left: self.string(),
                right: self.string(),
            }))
        }
    }
}

// ---------------------------------------------------------------- entry points

/// The texts of `ParseErrorKind::UnexpectedToken::expected`, by the index
/// the library reports (`vesper/src/parse.ves`).
const EXPECTED: [&str; 16] = [
    "role name",
    "type name",
    "`,` or `]`",
    "message label",
    "`(`",
    "`)`",
    "`}`",
    "`{`",
    "recursion variable",
    "`;`",
    "local action name",
    "choice arm or `}`",
    "`:` or `{`",
    "`->` or `:`",
    "`roles`",
    "`,` or `;`",
];

fn expected(i: u64) -> &'static str {
    EXPECTED.get(i as usize).copied().unwrap_or("token")
}

pub(crate) fn parse_choreography(src: &str) -> Result<Choreography, ParseError> {
    let c = binding::parse(src);
    let r = c.as_ref();
    let mut o = Out::new(&r);
    if o.word() == OUT_OK {
        let n = o.usize();
        let roles = o.strings(n);
        let body = o.global();
        return Ok(Choreography::from_checked_parts(roles, body));
    }
    let line = o.word() as u32;
    let col = o.word() as u32;
    let kind = match o.word() {
        perr::TOO_LONG => ParseErrorKind::TooLong { bytes: o.usize() },
        perr::UNEXPECTED_CHAR => ParseErrorKind::UnexpectedChar(
            char::from_u32(o.word() as u32).unwrap_or(char::REPLACEMENT_CHARACTER),
        ),
        perr::UNEXPECTED_TOKEN => {
            let e = expected(o.word());
            ParseErrorKind::UnexpectedToken {
                expected: e,
                found: o.string(),
            }
        }
        perr::UNEXPECTED_EOF => ParseErrorKind::UnexpectedEof {
            expected: expected(o.word()),
        },
        perr::UNKNOWN_ROLE => ParseErrorKind::UnknownRole(o.string()),
        perr::IDENTIFIER_TOO_LONG => ParseErrorKind::IdentifierTooLong,
        perr::UNREACHABLE => ParseErrorKind::Unreachable,
        perr::TOO_DEEP => ParseErrorKind::TooDeep,
        perr::TOO_LARGE => ParseErrorKind::TooLarge,
        _ => ParseErrorKind::Invalid(o.well_formed()),
    };
    Err(ParseError { line, col, kind })
}

pub(crate) fn validate(chor: &Choreography) -> Result<(), WellFormedError> {
    let mut e = Enc::default();
    e.chor(chor);
    let c = binding::check_chor(&e.w, &e.t);
    let r = c.as_ref();
    let mut o = Out::new(&r);
    if o.word() == OUT_OK {
        Ok(())
    } else {
        Err(o.well_formed())
    }
}

/// Projects one role (`Some`) or every role (`None`).
pub(crate) fn project(
    chor: &Choreography,
    role: Option<RoleId>,
) -> Result<Vec<LocalType>, ProjectionError> {
    let mut e = Enc::default();
    e.chor(chor);
    let c = binding::project(&e.w, &e.t, role.map_or(NONE, |r| u64::from(r.0)));
    let r = c.as_ref();
    let mut o = Out::new(&r);
    if o.word() != OUT_OK {
        return Err(o.projection());
    }
    let n = o.usize();
    Ok((0..n)
        .map(|_| {
            let len = o.usize();
            o.local(len)
        })
        .collect())
}

pub(crate) fn are_dual(a: RoleId, s_a: &LocalType, b: RoleId, s_b: &LocalType) -> bool {
    let mut e = Enc::default();
    e.local(s_a);
    e.local(s_b);
    binding::dual(&e.w, &e.t, u64::from(a.0), u64::from(b.0))
}

/// `explore` when `locals` is `None`, else `explore_locals`.
pub(crate) fn explore(
    chor: &Choreography,
    locals: Option<&[LocalType]>,
    limits: ExploreLimits,
) -> Result<ExploreReport, ExploreError> {
    let mut e = Enc::default();
    let n = match locals {
        None => {
            e.chor(chor);
            NONE
        }
        Some(ls) => {
            e.roles(chor.roles());
            for l in ls {
                e.local(l);
            }
            ls.len() as u64
        }
    };
    let c = binding::explore(
        &e.w,
        &e.t,
        n,
        limits.max_states as u64,
        limits.max_queue as u64,
    );
    let r = c.as_ref();
    let mut o = Out::new(&r);
    if o.word() == OUT_OK {
        return Ok(ExploreReport {
            states: o.usize(),
            completed: o.usize(),
            queue_bound_hit: o.word() != 0,
        });
    }
    Err(match o.word() {
        xerr::PROJECTION => ExploreError::Projection(o.projection()),
        xerr::DEADLOCK => {
            let n = o.usize();
            ExploreError::Deadlock {
                waiting: (0..n).map(|_| (o.string(), o.string())).collect(),
            }
        }
        xerr::UNEXPECTED_MESSAGE => {
            let role = o.string();
            let peer = o.string();
            let n = o.usize();
            let expected = o.strings(n);
            ExploreError::UnexpectedMessage {
                role,
                peer,
                expected,
                found: o.string(),
            }
        }
        xerr::ORPHANS => {
            let n = o.usize();
            ExploreError::Orphans {
                messages: (0..n)
                    .map(|_| (o.string(), o.string(), o.string()))
                    .collect(),
            }
        }
        _ => ExploreError::StateBudgetExceeded { states: o.usize() },
    })
}

// ---------------------------------------------------------------------------
// Part 2 representation adapters (simnet, session, wire/checker, raft, replog)

pub(crate) fn encode_chor(chor: &Choreography) -> (Vec<u64>, Vec<u8>) {
    let mut e = Enc::default();
    e.chor(chor);
    (e.w, e.t)
}

pub(crate) fn encode_chor_with_local(
    chor: &Choreography,
    local: &LocalType,
) -> (Vec<u64>, Vec<u8>) {
    let mut e = Enc::default();
    e.chor(chor);
    e.local(local);
    (e.w, e.t)
}

pub(crate) fn mon_projection_error(
    r: &binding::vesper__chorus__session__MonRef<'_>,
) -> ProjectionError {
    let mut o = Out::from_slices(
        r.err_words().as_slice(),
        r.sy_off().as_slice(),
        r.sy_len().as_slice(),
        r.sy_txt().as_slice(),
    );
    o.projection()
}

pub(crate) fn mon_decode_local(r: &binding::vesper__chorus__session__MonRef<'_>) -> LocalType {
    let ew = r.err_words().as_slice();
    let mut o = Out::from_slices(
        ew,
        r.sy_off().as_slice(),
        r.sy_len().as_slice(),
        r.sy_txt().as_slice(),
    );
    o.local(ew.len())
}

pub(crate) fn mon_decode_err_a(r: &binding::vesper__chorus__session__MonRef<'_>) -> String {
    String::from_utf8_lossy(r.err_a().as_slice()).into_owned()
}

pub(crate) fn mon_decode_err_b(r: &binding::vesper__chorus__session__MonRef<'_>) -> String {
    String::from_utf8_lossy(r.err_b().as_slice()).into_owned()
}

pub(crate) fn wire_err_to_raft(e: binding::vesper__chorus__wire__WireErr) -> WireError {
    match e {
        binding::vesper__chorus__wire__WireErr::Length { expected, found } => WireError::Length {
            expected: expected as usize,
            found: found as usize,
        },
        binding::vesper__chorus__wire__WireErr::TooManyEntries(n) => WireError::TooManyEntries(n),
        binding::vesper__chorus__wire__WireErr::BadFlag(b) => WireError::BadFlag(b),
    }
}

pub(crate) fn checker_violation(
    r: &binding::vesper__chorus__wire__CheckerCoreRef<'_>,
) -> Option<(u64, Violation)> {
    if !r.has_violation() {
        return None;
    }
    let v = match r.v_kind() {
        viol_kind::ELECTION_SAFETY => Violation::ElectionSafety {
            term: r.v_a(),
            first: r.v_b() as u32,
            second: r.v_c() as u32,
        },
        viol_kind::LOG_MATCHING => Violation::LogMatching {
            a: r.v_a() as u32,
            b: r.v_b() as u32,
            index: r.v_c() as usize,
        },
        viol_kind::COMMITTED_DIVERGENCE => Violation::CommittedDivergence {
            node: r.v_a() as u32,
            index: r.v_b() as usize,
        },
        viol_kind::COMPACTED_ENTRY_CHANGED => Violation::CompactedEntryChanged {
            node: r.v_a() as u32,
            index: r.v_b() as usize,
        },
        viol_kind::RECOVERY_LOST_STATE => Violation::RecoveryLostState {
            node: r.v_a() as u32,
        },
        _ => Violation::RecoveryInconsistent {
            node: r.v_a() as u32,
        },
    };
    Some((r.v_time(), v))
}

pub(crate) fn checker_leaders(
    r: &binding::vesper__chorus__wire__CheckerCoreRef<'_>,
) -> BTreeMap<u64, u32> {
    let mut map = BTreeMap::new();
    let terms = r.leader_terms().as_slice();
    let nodes = r.leader_nodes().as_slice();
    for (&t, &n) in terms.iter().zip(nodes.iter()) {
        map.insert(t, n as u32);
    }
    map
}
