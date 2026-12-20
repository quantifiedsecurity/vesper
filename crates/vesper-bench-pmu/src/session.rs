//! Shared RDPMC and KPC window authority. The host supplies clock and hardware reads.
use crate::{COUNTER_PAIR, Unavailable, UnavailableReason};

type Counts = [u64; COUNTER_PAIR];

#[cfg(vesper_port)]
pub(super) use NativeSession as Session;
#[cfg(not(vesper_port))]
pub(super) use RustSession as Session;

#[derive(Debug, PartialEq, Eq)]
pub(super) struct Ticket {
    origin: u64,
    generation: u64,
    pub(super) counts: Counts,
}

#[cfg(any(test, not(vesper_port)))]
pub(super) struct RustSession {
    origin: u64,
    owner: u64,
    generation: u64,
    active: Option<u64>,
}

#[cfg(any(test, not(vesper_port)))]
impl RustSession {
    pub(super) fn new(origin: u64, owner: u64) -> Self {
        Self {
            origin,
            owner,
            generation: 0,
            active: None,
        }
    }

    pub(super) fn begin<T>(
        &mut self,
        owner: u64,
        operation: &'static str,
        read: impl FnOnce() -> Result<(T, Counts), Unavailable>,
    ) -> Result<(T, Ticket), Unavailable> {
        if self.owner != owner {
            return Err(Unavailable::new(
                UnavailableReason::WrongProcessOrThread,
                operation,
            ));
        }
        if self.active.is_some() {
            return Err(Unavailable::new(
                UnavailableReason::InvalidState,
                "before_window",
            ));
        }
        let generation = self
            .generation
            .checked_add(1)
            .ok_or_else(|| Unavailable::new(UnavailableReason::Exhausted, "window generation"))?;
        let (start, counts) = read()?;
        self.generation = generation;
        self.active = Some(generation);
        Ok((
            start,
            Ticket {
                origin: self.origin,
                generation,
                counts,
            },
        ))
    }

    pub(super) fn take(&mut self, owner: Option<u64>, ticket: &Ticket) -> Result<(), Unavailable> {
        if owner.is_some_and(|id| id != self.owner) {
            return Err(Unavailable::new(
                UnavailableReason::WrongProcessOrThread,
                "owning process/thread",
            ));
        }
        if ticket.origin != self.origin || self.active != Some(ticket.generation) {
            return Err(Unavailable::new(
                UnavailableReason::ForeignOrStaleToken,
                "after_window",
            ));
        }
        self.active = None;
        Ok(())
    }
}

#[cfg(vesper_port)]
use crate::binding;

#[cfg(vesper_port)]
pub(super) struct NativeSession(binding::repr::WindowState);

#[cfg(vesper_port)]
impl NativeSession {
    pub(super) fn new(origin: u64, owner: u64) -> Self {
        Self(binding::repr::WindowState::from_value(
            &binding::WindowState {
                origin,
                owner,
                generation: 0,
                active: false,
            },
        ))
    }

    fn check(status: u32, operation: &'static str) -> Result<(), Unavailable> {
        const WRONG_OWNER: u32 = 1;
        const ACTIVE: u32 = 2;
        const EXHAUSTED: u32 = 3;
        const STALE: u32 = 4;
        let (reason, op) = match status {
            0 => return Ok(()),
            WRONG_OWNER => (UnavailableReason::WrongProcessOrThread, operation),
            ACTIVE => (UnavailableReason::InvalidState, "before_window"),
            EXHAUSTED => (UnavailableReason::Exhausted, "window generation"),
            STALE => (UnavailableReason::ForeignOrStaleToken, "after_window"),
            _ => (UnavailableReason::InvalidMetadata, operation),
        };
        Err(Unavailable::new(reason, op))
    }

    pub(super) fn begin<T>(
        &mut self,
        owner: u64,
        operation: &'static str,
        read: impl FnOnce() -> Result<(T, Counts), Unavailable>,
    ) -> Result<(T, Ticket), Unavailable> {
        Self::check(binding::pmu_begin_status(&self.0, owner), operation)?;
        let (start, [cycles, instructions]) = read()?;
        // Instant stays on the host. The Vesper token uses a relative time base.
        let token = binding::pmu_before(&mut self.0, owner, 0, true, cycles, instructions);
        Self::check(token.status.get(), operation)?;
        Ok((
            start,
            Ticket {
                origin: token.origin,
                generation: token.generation,
                counts: [token.cycles, token.instructions],
            },
        ))
    }

    pub(super) fn take(&mut self, owner: Option<u64>, ticket: &Ticket) -> Result<(), Unavailable> {
        // KPC checks the thread only at entry. RDPMC rechecks process and thread.
        let owner = owner.unwrap_or(self.0.owner);
        let [cycles, instructions] = ticket.counts;
        let token = binding::repr::WindowToken::from_value(&binding::WindowToken {
            status: 0,
            origin: ticket.origin,
            generation: ticket.generation,
            cycles,
            instructions,
            start: 0,
        });
        Self::check(
            binding::pmu_take_window(&mut self.0, &token, owner),
            "owning process/thread",
        )
    }
}

#[cfg(all(test, vesper_port))]
mod tests {
    use super::*;
    use std::hint::black_box;

    fn compare_attempt(
        initial: binding::WindowState,
        caller: u64,
        fail: bool,
        finish: Option<u64>,
        foreign: bool,
        stale: bool,
    ) {
        let binding::WindowState {
            origin,
            owner,
            generation,
            active,
        } = initial;
        let mut rust = RustSession::new(origin, owner);
        rust.generation = generation;
        rust.active = active.then_some(generation);
        let mut native = NativeSession(binding::repr::WindowState::from_value(&initial));
        let read = |called: &mut bool| {
            assert!(!*called);
            *called = true;
            if fail {
                Err(Unavailable {
                    reason: UnavailableReason::OsError,
                    operation: "sample",
                    os_error: Some(5),
                })
            } else {
                Ok((17, [1, u64::MAX]))
            }
        };
        let mut a = false;
        let mut b = false;
        let op = if finish.is_some() {
            "owning process/thread"
        } else {
            "owning thread"
        };
        let expected = rust.begin(caller, op, || read(&mut a));
        let actual = native.begin(caller, op, || read(&mut b));
        assert_eq!(expected, actual);
        assert_eq!(a, b);
        let state = |r: &RustSession, v: &NativeSession| {
            assert_eq!(
                (r.origin, r.owner, r.generation, r.active.is_some()),
                (v.0.origin, v.0.owner, v.0.generation, v.0.active.get())
            );
        };
        state(&rust, &native);
        let ticket = Ticket {
            origin: if foreign { !origin } else { origin },
            generation: if stale {
                !rust.generation
            } else {
                rust.generation
            },
            counts: [0, 0],
        };
        // A failed second read must not restore authority. Try the same token twice.
        for _ in 0..2 {
            assert_eq!(rust.take(finish, &ticket), native.take(finish, &ticket));
            state(&rust, &native);
        }
    }

    fn compare_endings(initial: binding::WindowState, caller: u64, fail: bool) -> usize {
        let owner = initial.owner;
        let mut cases = 0;
        for finish in [None, Some(owner), Some(!owner)] {
            for foreign in [false, true] {
                for stale in [false, true] {
                    compare_attempt(initial, caller, fail, finish, foreign, stale);
                    cases += 1;
                }
            }
        }
        cases
    }

    #[test]
    fn authority_and_read_order_match() {
        let mut cases = 0;
        for origin in [0, 1, u64::MAX] {
            for owner in [0, 1, u64::MAX] {
                for generation in [0, 1, u64::MAX - 1, u64::MAX] {
                    for active in [false, true] {
                        for caller in [owner, !owner] {
                            for fail in [false, true] {
                                let initial = binding::WindowState {
                                    origin,
                                    owner,
                                    generation,
                                    active,
                                };
                                cases += compare_endings(initial, caller, fail);
                            }
                        }
                    }
                }
            }
        }
        assert_eq!(cases, 3456);
        println!("\nflip-gate differential differences=0 cases={cases}");
    }

    #[test]
    #[ignore = "release ABBA timing excluding counter reads and clock calls"]
    fn abba_session() {
        use std::time::Instant;
        const ROUNDS: usize = 30;
        const SAMPLES: u64 = 200_000;
        const WARMUP: u64 = 10_000;
        fn arm<const NATIVE: bool>(samples: u64) -> u128 {
            let owner = black_box(1);
            let mut rust = RustSession::new(1, owner);
            let mut native = NativeSession::new(1, owner);
            let start = Instant::now();
            for i in 0..samples {
                let caller = black_box(owner);
                let read = || Ok(((), black_box([i, i])));
                let op = "owning process/thread";
                let (_, ticket) = if NATIVE {
                    native.begin(caller, op, read)
                } else {
                    rust.begin(caller, op, read)
                }
                .unwrap();
                let ticket = black_box(ticket);
                if NATIVE {
                    native.take(Some(caller), &ticket)
                } else {
                    rust.take(Some(caller), &ticket)
                }
                .unwrap();
            }
            start.elapsed().as_nanos()
        }
        arm::<false>(WARMUP);
        arm::<true>(WARMUP);
        let mut pairs = Vec::new();
        for _ in 0..ROUNDS {
            let a = arm::<false>(SAMPLES);
            let b = arm::<true>(SAMPLES);
            let c = arm::<true>(SAMPLES);
            let d = arm::<false>(SAMPLES);
            pairs.push(format!("{}:{}", a + d, b + c));
        }
        println!("\nflip-gate pairs session {}", pairs.join(" "));
    }
}
