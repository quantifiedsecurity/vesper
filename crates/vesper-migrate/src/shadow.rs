//! Differential shadow harness (design §29.3, `@differential_shadow`).
//!
//! Runs a legacy implementation and its replacement over the same generated
//! inputs and reports the first input on which their outcomes differ, where an
//! outcome is either a returned value or a panic. Inputs come from a seeded
//! SplitMix64 stream plus caller-supplied boundary cases, so every report is
//! reproducible from `(seed, case index)`.
//!
//! Limits, stated in every [`ShadowReport`]:
//!
//! * finite differential testing is not an equivalence proof;
//! * [`run`] executes the legacy side in-process as a Rust closure with no
//!   isolation ([`Isolation::Unavailable`]);
//! * [`run_isolated`] (design §29.1 item 5, §13.4) runs the whole loop in a
//!   contained child process and executes each legacy call with an
//!   [`IsolationDomain`]'s regions (the Vesper-owned buffers) write-protected
//!   by PKU (`WRPKRU`) or POE (`POR_EL0`). A stray legacy write is a typed
//!   [`IsolationFailure`]. Both isolated entry points fail closed on setup errors. Protection keys are per-thread rights inside one address
//!   space: legacy code that rewrites PKRU itself is not contained.
//!
//! A legacy C function is driven through a Rust closure over a C-ABI shim;
//! this crate compiles no C.

use std::fmt;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::time::Duration;

use vesper_ffi::isolation::{
    self, ChildExit, IsolationDomain, Mechanism, Revoke, Unavailable, UnavailableReason,
};

/// Deterministic SplitMix64 input source.
#[derive(Debug, Clone)]
pub struct SplitMix64 {
    state: u64,
}

impl SplitMix64 {
    pub fn new(seed: u64) -> Self {
        Self { state: seed }
    }
    #[cfg(feature = "vesper-port")]
    pub fn next_u64(&mut self) -> u64 {
        let mut state_buf = [self.state];
        let v = crate::binding::migrate_splitmix64_next_u64(&mut state_buf);
        self.state = state_buf[0];
        v
    }
    #[cfg(not(feature = "vesper-port"))]
    pub fn next_u64(&mut self) -> u64 {
        // Wrapping arithmetic is the SplitMix64 definition.
        self.state = self.state.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.state;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }
    /// Uniform in `0..=max` (bias is irrelevant for test generation).
    #[cfg(feature = "vesper-port")]
    pub fn below_or_eq(&mut self, max: u64) -> u64 {
        let mut state_buf = [self.state];
        let v = crate::binding::migrate_splitmix64_below_or_eq(&mut state_buf, max);
        self.state = state_buf[0];
        v
    }
    /// Uniform in `0..=max` (bias is irrelevant for test generation).
    #[cfg(not(feature = "vesper-port"))]
    pub fn below_or_eq(&mut self, max: u64) -> u64 {
        match max.checked_add(1) {
            Some(n) => self.next_u64() % n,
            None => self.next_u64(),
        }
    }
    /// A byte vector of length `0..=max_len`. One draw in four copies a
    /// caller-provided prefix (for example a valid header magic) so the
    /// generator reaches past early rejections.
    #[cfg(feature = "vesper-port")]
    pub fn bytes(&mut self, max_len: usize, prefix: &[u8]) -> Vec<u8> {
        let mut state_buf = [self.state];
        let mut out = vec![0u8; max_len];
        let len = crate::binding::migrate_splitmix64_bytes(
            &mut state_buf,
            max_len as u64,
            prefix,
            &mut out,
        ) as usize;
        self.state = state_buf[0];
        out.truncate(len);
        out
    }

    /// A byte vector of length `0..=max_len`. One draw in four copies a
    /// caller-provided prefix (for example a valid header magic) so the
    /// generator reaches past early rejections.
    #[cfg(not(feature = "vesper-port"))]
    pub fn bytes(&mut self, max_len: usize, prefix: &[u8]) -> Vec<u8> {
        let len = usize::try_from(self.below_or_eq(max_len as u64)).unwrap_or(max_len);
        let mut out = Vec::with_capacity(len);
        let keep_prefix = self.next_u64().is_multiple_of(4);
        for i in 0..len {
            let b = match prefix.get(i) {
                Some(p) if keep_prefix => *p,
                _ => (self.next_u64() >> 56) as u8,
            };
            out.push(b);
        }
        out
    }
}

/// Isolation actually used for the legacy side.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Isolation {
    Unavailable {
        reason: &'static str,
    },
    /// Every legacy call ran with the domain's regions write-protected by
    /// this mechanism, inside a contained child process.
    Hardware {
        mechanism: Mechanism,
    },
}

/// The legacy side broke isolation, or the contained child died.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IsolationFailure<I> {
    /// The case in progress (`None` if the child died before any case).
    pub case: Option<u64>,
    pub input: Option<I>,
    pub exit: ChildExit,
}

impl<I> IsolationFailure<I> {
    /// A hardware protection-key fault: the legacy side wrote (or touched)
    /// Vesper-owned memory.
    pub fn is_protection_violation(&self) -> bool {
        matches!(
            self.exit,
            ChildExit::Fault {
                protection_key: true,
                ..
            }
        )
    }
}

/// The observed result of running one side on one input.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Outcome<O> {
    Returned(O),
    Panicked(String),
}

/// The first input on which the two sides disagree.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Divergence<I, O> {
    /// 0-based case index (boundary cases first, then generated ones).
    pub case: u64,
    pub input: I,
    pub legacy: Outcome<O>,
    pub replacement: Outcome<O>,
}

/// Harness configuration.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ShadowConfig {
    pub seed: u64,
    /// Generated cases after the boundary cases.
    pub cases: u64,
}

impl Default for ShadowConfig {
    fn default() -> Self {
        Self {
            seed: 0x5eed_f00d,
            cases: 10_000,
        }
    }
}

/// What a shadow run established.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShadowReport<I, O> {
    pub seed: u64,
    pub cases_run: u64,
    pub divergence: Option<Divergence<I, O>>,
    pub isolation: Isolation,
    /// Set by [`run_isolated`] when the legacy side faulted or the child died.
    pub isolation_failure: Option<IsolationFailure<I>>,
    /// Isolation could not start or its result frame was invalid.
    pub isolation_error: Option<isolation::CallError>,
}

impl<I, O> ShadowReport<I, O> {
    pub const LIMITATION: &'static str =
        "finite differential testing over generated inputs is not an equivalence proof";
    pub fn agreed(&self) -> bool {
        let has_divergence = self.divergence.is_some();
        let has_isolation_failure =
            self.isolation_failure.is_some() || self.isolation_error.is_some();
        #[cfg(feature = "vesper-port")]
        {
            crate::binding::migrate_shadow_report_agreed(has_divergence, has_isolation_failure)
        }
        #[cfg(not(feature = "vesper-port"))]
        {
            !has_divergence && !has_isolation_failure
        }
    }
}

impl<I: fmt::Debug, O: fmt::Debug> fmt::Display for ShadowReport<I, O> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if let Some(error) = &self.isolation_error {
            write!(f, "isolation failure: {error:?}; ")?;
        }
        if let Some(v) = &self.isolation_failure {
            write!(
                f,
                "isolation failure at case {:?} (seed {:#x}): input {:?}: {:?}; ",
                v.case, self.seed, v.input, v.exit
            )?;
        }
        match &self.divergence {
            None => write!(
                f,
                "no divergence in {} cases (seed {:#x})",
                self.cases_run, self.seed
            )?,
            Some(d) => write!(
                f,
                "divergence at case {} (seed {:#x}): input {:?}: legacy {:?}, replacement {:?}",
                d.case, self.seed, d.input, d.legacy, d.replacement
            )?,
        }
        match self.isolation {
            Isolation::Unavailable { reason } => write!(f, "; isolation unavailable: {reason}")?,
            Isolation::Hardware { mechanism } => write!(
                f,
                "; legacy side ran with Vesper buffers write-protected ({mechanism:?}, same address space)"
            )?,
        }
        write!(f, "; {}", Self::LIMITATION)
    }
}

fn observe<I, O>(f: &mut impl FnMut(&I) -> O, input: &I) -> Outcome<O> {
    match catch_unwind(AssertUnwindSafe(|| f(input))) {
        Ok(v) => Outcome::Returned(v),
        Err(payload) => Outcome::Panicked(
            payload
                .downcast_ref::<&str>()
                .map(|s| (*s).to_owned())
                .or_else(|| payload.downcast_ref::<String>().cloned())
                .unwrap_or_else(|| "non-string panic payload".into()),
        ),
    }
}

/// Run `legacy` and `replacement` on every boundary case, then on
/// `config.cases` inputs drawn by `generate`, stopping at the first
/// divergence.
pub fn run<I: Clone, O: PartialEq>(
    config: ShadowConfig,
    boundary: impl IntoIterator<Item = I>,
    mut generate: impl FnMut(&mut SplitMix64) -> I,
    mut legacy: impl FnMut(&I) -> O,
    mut replacement: impl FnMut(&I) -> O,
) -> ShadowReport<I, O> {
    let mut rng = SplitMix64::new(config.seed);
    let mut case = 0u64;
    let isolation = Isolation::Unavailable {
        reason: "legacy code ran in-process; MPK/PKRU and POR_EL0 domains were not exercised",
    };
    let mut check = |input: I, case: u64| -> Option<Divergence<I, O>> {
        let l = observe(&mut legacy, &input);
        let r = observe(&mut replacement, &input);
        (l != r).then(|| Divergence {
            case,
            input,
            legacy: l,
            replacement: r,
        })
    };
    for input in boundary {
        if let Some(d) = check(input, case) {
            return ShadowReport {
                seed: config.seed,
                cases_run: case + 1,
                divergence: Some(d),
                isolation,
                isolation_failure: None,
                isolation_error: None,
            };
        }
        case += 1;
    }
    for _ in 0..config.cases {
        let input = generate(&mut rng);
        if let Some(d) = check(input, case) {
            return ShadowReport {
                seed: config.seed,
                cases_run: case + 1,
                divergence: Some(d),
                isolation,
                isolation_failure: None,
                isolation_error: None,
            };
        }
        case += 1;
    }
    ShadowReport {
        seed: config.seed,
        cases_run: case,
        divergence: None,
        isolation,
        isolation_failure: None,
        isolation_error: None,
    }
}

fn unavailable_text(u: &Unavailable) -> &'static str {
    let reason_kind = match u.reason {
        UnavailableReason::UnsupportedTarget => 0u8,
        UnavailableReason::CpuLacksFeature => 1,
        UnavailableReason::KernelLacksSupport => 2,
        UnavailableReason::KeysExhausted => 3,
        UnavailableReason::Os(_) => 4,
    };
    #[cfg(feature = "vesper-port")]
    let id = crate::binding::migrate_shadow_unavailable_reason_id(reason_kind);
    #[cfg(not(feature = "vesper-port"))]
    let id = reason_kind;
    match id {
        0 => "hardware isolation needs Linux x86_64 (PKU) or Linux AArch64 (POE)",
        1 => "this CPU lacks PKU/POE",
        2 => "the kernel does not enable protection keys",
        3 => "no free protection key",
        _ => "protection keys failed with an OS error",
    }
}

// The progress prefix consists of consecutive Started records. A terminal
// word is either Done or Diverged followed by one bounded result frame.
const START: u64 = 0;
const DIVERGED: u64 = 1;
const DONE: u64 = 2;
const COMPLETE: u8 = 0;
const MISMATCH: u8 = 1;
const FAILED: u8 = 2;
const PROGRESS_TAG_BITS: u32 = 2;
const MAX_OUTCOME_BYTES: usize = 1 << 20;

/// Run one seeded stream in a contained child with legacy writes revoked.
/// The parent regenerates the input only. It never calls either side.
/// The two differing outcomes must fit in one serialized reply frame.
/// Call [`run`] explicitly for unprotected execution.
pub fn run_isolated<I: Clone, O: PartialEq + serde::Serialize + serde::de::DeserializeOwned>(
    config: ShadowConfig,
    boundary: Vec<I>,
    mut generate: impl FnMut(&mut SplitMix64) -> I,
    mut legacy: impl FnMut(&I) -> O,
    mut replacement: impl FnMut(&I) -> O,
    domain: Result<&IsolationDomain, &Unavailable>,
    timeout: Duration,
) -> ShadowReport<I, O> {
    use crate::binding::migrate_shadow_encode_progress as progress;
    use isolation::CallError;
    let mut report = ShadowReport {
        seed: config.seed,
        cases_run: 0,
        divergence: None,
        isolation_failure: None,
        isolation_error: None,
        isolation: Isolation::Unavailable {
            reason: "child could not start",
        },
    };
    let domain = match domain {
        Ok(d) => d,
        Err(u) => {
            report.isolation = Isolation::Unavailable {
                reason: unavailable_text(u),
            };
            report.isolation_error = Some(CallError::Setup(u.clone().into()));
            return report;
        }
    };
    let boundary_len = boundary.len() as u64;
    let Some(total) = boundary_len
        .checked_add(config.cases)
        .filter(|&n| n <= u64::MAX >> PROGRESS_TAG_BITS)
    else {
        report.isolation_error = Some(CallError::InvalidReply);
        return report;
    };
    let contained = isolation::contain(timeout, |tx| {
        let mut rng = SplitMix64::new(config.seed);
        for case in 0..total {
            let input = boundary
                .get(case as usize)
                .cloned()
                .unwrap_or_else(|| generate(&mut rng));
            tx.send(progress(case, START));
            let l = domain.with_revoked(Revoke::Write, || observe(&mut legacy, &input));
            let r = observe(&mut replacement, &input);
            if l != r {
                tx.send(progress(case, DIVERGED));
                if let Ok(bytes) = postcard::to_allocvec(&(l, r)) {
                    tx.send_frame(&bytes, MAX_OUTCOME_BYTES);
                }
                return;
            }
        }
        tx.send(progress(total, DONE));
    });
    let mut child = match contained {
        Ok(c) => c,
        Err(e) => {
            report.isolation_error = Some(CallError::Setup(e));
            return report;
        }
    };
    report.isolation = Isolation::Hardware {
        mechanism: domain.mechanism(),
    };
    let mut started = [0];
    let status = crate::binding::migrate_shadow_validate_progress(
        &child.messages,
        total,
        child.exit == ChildExit::Returned,
        &mut started,
    );
    report.cases_run = started[0];
    let mut input_at = |case: u64| {
        if let Some(b) = boundary.get(case as usize) {
            return b.clone();
        }
        let mut rng = SplitMix64::new(config.seed);
        for _ in boundary_len..case {
            let _ = generate(&mut rng);
        }
        generate(&mut rng)
    };
    let case = report.cases_run.checked_sub(1);
    if status == FAILED {
        report.isolation_failure = Some(IsolationFailure {
            case,
            input: case.map(input_at),
            exit: child.exit,
        });
        return report;
    }
    if status == COMPLETE {
        return report;
    }
    let Some(k) =
        case.filter(|_| status == MISMATCH && report.cases_run < child.messages.len() as u64)
    else {
        report.isolation_error = Some(CallError::InvalidReply);
        return report;
    };
    child.messages.drain(..=report.cases_run as usize);
    match decode_outcomes(child) {
        Ok((legacy, replacement)) if legacy != replacement => {
            report.divergence = Some(Divergence {
                case: k,
                input: input_at(k),
                legacy,
                replacement,
            });
        }
        _ => report.isolation_error = Some(CallError::InvalidReply),
    }
    report
}

fn decode_outcomes<O: serde::de::DeserializeOwned>(
    child: isolation::Contained,
) -> Result<(Outcome<O>, Outcome<O>), isolation::CallError> {
    let bytes = isolation::decode_reply(child, MAX_OUTCOME_BYTES)?;
    match postcard::take_from_bytes(&bytes) {
        Ok((pair, [])) => Ok(pair),
        _ => Err(isolation::CallError::InvalidReply),
    }
}

/// Exact return bits followed by the full inout buffer after a call.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BufferOutcome {
    pub result: u64,
    pub bytes: Vec<u8>,
}

const PREFIX: usize = size_of::<u64>();

fn compare_buffers(
    case: u64,
    input: Vec<u8>,
    reply: &[u8],
    expected: &[u8],
) -> Result<Option<Divergence<Vec<u8>, BufferOutcome>>, isolation::CallError> {
    if reply.len() != PREFIX + input.len() || reply.len() != expected.len() {
        return Err(isolation::CallError::InvalidReply);
    }
    let outcome = |v: &[u8]| {
        Outcome::Returned(BufferOutcome {
            result: u64::from_le_bytes(v[..PREFIX].try_into().expect("checked result size")),
            bytes: v[PREFIX..].to_vec(),
        })
    };
    Ok((reply != expected).then(|| Divergence {
        case,
        input,
        legacy: outcome(reply),
        replacement: outcome(expected),
    }))
}

/// Strict hardware shadowing for a stateless legacy shim. Each input is
/// copied for the replacement. Its result and mutated bytes are held in a
/// keyed region while the legacy call runs in a fresh contained child.
/// A mismatch is reported from the child reply, without repeating a foreign
/// call in the parent. Setup failures never fall back to unprotected code.
/// See [`isolation::contain`] for the restrictions on the legacy shim.
pub fn run_live(
    config: ShadowConfig,
    boundary: impl IntoIterator<Item = Vec<u8>>,
    mut generate: impl FnMut(&mut SplitMix64) -> Vec<u8>,
    max_bytes: usize,
    timeout: Duration,
    legacy: impl Fn(&mut [u8]) -> u64,
    mut replacement: impl FnMut(&mut [u8]) -> u64,
) -> Result<ShadowReport<Vec<u8>, BufferOutcome>, isolation::CallError> {
    use isolation::{CallError, DomainError, protected_call};
    let capacity =
        max_bytes
            .checked_add(PREFIX)
            .ok_or(CallError::Setup(DomainError::RegionLength {
                requested: max_bytes,
            }))?;
    let mut domain = IsolationDomain::new().map_err(|u| CallError::Setup(u.into()))?;
    let region = domain.add_region(capacity).map_err(CallError::Setup)?;
    let mut rng = SplitMix64::new(config.seed);
    let mut report = ShadowReport {
        seed: config.seed,
        cases_run: 0,
        divergence: None,
        isolation: Isolation::Hardware {
            mechanism: domain.mechanism(),
        },
        isolation_failure: None,
        isolation_error: None,
    };
    for input in boundary
        .into_iter()
        .chain((0..config.cases).map(|_| generate(&mut rng)))
    {
        if input.len() > max_bytes {
            return Err(CallError::Setup(DomainError::RegionLength {
                requested: input.len(),
            }));
        }
        let case = report.cases_run;
        report.cases_run += 1;
        let mut bytes = input.clone();
        let result = replacement(&mut bytes);
        domain
            .write(region, 0, &result.to_le_bytes())
            .map_err(CallError::Setup)?;
        domain
            .write(region, PREFIX, &bytes)
            .map_err(CallError::Setup)?;
        let reply = protected_call(&domain, timeout, capacity, || {
            let mut arg = input.clone();
            let mut reply = legacy(&mut arg).to_le_bytes().to_vec();
            reply.extend_from_slice(&arg);
            reply
        });
        let reply = match reply {
            Ok(bytes) => bytes,
            Err(CallError::Exit(exit)) => {
                report.isolation_failure = Some(IsolationFailure {
                    case: Some(case),
                    input: Some(input),
                    exit,
                });
                break;
            }
            Err(e) => return Err(e),
        };
        let mut expected = vec![0; PREFIX + input.len()];
        domain
            .read(region, 0, &mut expected)
            .map_err(CallError::Setup)?;
        report.divergence = compare_buffers(case, input, &reply, &expected)?;
        if report.divergence.is_some() {
            break;
        }
    }
    Ok(report)
}

/// Greedy shrink of a diverging byte input: delete chunks, then lower bytes,
/// keeping any candidate on which `diverges` still holds. Terminates because
/// every accepted step strictly decreases (length, byte sum) in shortlex
/// order. This is a convenience for reports; ChoiceTape shrinking lives in
/// Crucible.
pub fn shrink_bytes(input: &[u8], mut diverges: impl FnMut(&[u8]) -> bool) -> Vec<u8> {
    let mut best = input.to_vec();
    #[cfg(feature = "vesper-port")]
    let mut chunk = crate::binding::migrate_shadow_shrink_init_chunk(best.len() as u64) as usize;
    #[cfg(not(feature = "vesper-port"))]
    let mut chunk = best.len().div_ceil(2).max(1);
    while chunk > 0 && !best.is_empty() {
        let mut i = 0;
        while i + chunk <= best.len() {
            let mut c = best.clone();
            c.drain(i..i + chunk);
            if diverges(&c) {
                best = c;
            } else {
                i += 1;
            }
        }
        #[cfg(feature = "vesper-port")]
        {
            chunk = crate::binding::migrate_shadow_shrink_halve_chunk(chunk as u64) as usize;
        }
        #[cfg(not(feature = "vesper-port"))]
        {
            chunk /= 2;
        }
    }
    for i in 0..best.len() {
        let (mut lo, mut hi) = (0u8, best[i]);
        while lo < hi {
            #[cfg(feature = "vesper-port")]
            let mid =
                crate::binding::migrate_shadow_shrink_byte_mid(u64::from(lo), u64::from(hi)) as u8;
            #[cfg(not(feature = "vesper-port"))]
            let mid = lo + (hi - lo) / 2;
            let mut c = best.clone();
            c[i] = mid;
            if diverges(&c) {
                best[i] = mid;
                hi = mid;
            } else {
                lo = mid + 1;
            }
        }
    }
    best
}

#[cfg(test)]
mod protocol_tests {
    use super::*;
    use crate::binding::{
        migrate_shadow_encode_progress as progress, migrate_shadow_validate_progress as validate,
    };
    use isolation::{CallError, Contained};

    #[test]
    fn progress_frames_cannot_claim_an_unstarted_or_out_of_range_case() {
        let start = progress(0, START);
        let done = progress(1, DONE);
        let mismatch = progress(0, DIVERGED);
        let mut count = [0];
        for bad in [
            &[][..],
            &[mismatch],
            &[done],
            &[start, done, done],
            &[start, progress(1, DIVERGED)],
            &[start, progress(2, DONE)],
        ] {
            let result = validate(bad, 1, true, &mut count);
            assert!(result != COMPLETE && result != MISMATCH);
        }
        assert_eq!(validate(&[start, done], 1, true, &mut count), COMPLETE);
        assert_eq!(count, [1]);
        assert_eq!(validate(&[start, mismatch], 1, true, &mut count), MISMATCH);
        assert_eq!(validate(&[start, done], 1, false, &mut count), FAILED);
        assert_eq!(count, [1]);
    }

    #[test]
    fn typed_divergence_reply_and_trailing_garbage() {
        let observations = (
            Outcome::Returned(u64::MAX),
            Outcome::Panicked("fixture".into()),
        );
        let mut data = postcard::to_allocvec(&observations).unwrap();
        let frame = |bytes: &[u8]| {
            const WORD: usize = size_of::<u64>();
            let mut messages = vec![bytes.len() as u64];
            for chunk in bytes.chunks(WORD) {
                let mut word = [0; WORD];
                word[..chunk.len()].copy_from_slice(chunk);
                messages.push(u64::from_le_bytes(word));
            }
            Contained {
                messages,
                exit: ChildExit::Returned,
            }
        };
        assert_eq!(decode_outcomes::<u64>(frame(&data)).unwrap(), observations);
        data.push(0);
        assert_eq!(
            decode_outcomes::<u64>(frame(&data)),
            Err(CallError::InvalidReply)
        );
    }

    #[test]
    fn return_word_and_mutations_are_independently_observable() {
        let input = vec![1, 2];
        let mut expected = u64::MAX.to_le_bytes().to_vec();
        expected.extend_from_slice(&input);
        let check = |data: &[u8]| compare_buffers(0, input.clone(), data, &expected);
        assert_eq!(check(&expected), Ok(None));
        for offset in [0, PREFIX, PREFIX + 1] {
            let mut changed = expected.clone();
            changed[offset] ^= 1;
            let mismatch = check(&changed).unwrap().unwrap();
            assert_eq!(mismatch.input, input);
            assert_ne!(mismatch.legacy, mismatch.replacement);
        }
        assert_eq!(check(&expected[..PREFIX]), Err(CallError::InvalidReply));
        assert_eq!(check(&[]), Err(CallError::InvalidReply));
    }
}
