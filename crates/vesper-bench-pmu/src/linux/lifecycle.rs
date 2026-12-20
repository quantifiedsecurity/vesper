//! Linux perf admission policy. Rejections precede all counter and ioctl calls.
use super::{State, Unavailable, UnavailableReason};

type Owner = (libc::pid_t, libc::pid_t);

#[derive(Clone, Copy)]
pub(super) struct Authority {
    pub owner: Owner,
    pub origin: u64,
    pub state: State,
    pub generation: u64,
    // None indicates the fixed pair. An extended set may have zero opened groups.
    pub groups: Option<usize>,
}

#[derive(Clone, Copy)]
pub(super) struct Claim {
    pub owner: Owner,
    pub origin: u64,
    pub generation: u64,
    pub samples: usize,
}

impl Authority {
    fn error(self, reason: UnavailableReason) -> Unavailable {
        let extended = self.groups.is_some();
        let operation = match reason {
            UnavailableReason::WrongProcessOrThread => "owning process/thread",
            UnavailableReason::InvalidState if extended => "extended before_window",
            UnavailableReason::InvalidState => "before_window",
            UnavailableReason::Exhausted if extended => "extended window generation",
            UnavailableReason::Exhausted => "window generation",
            _ if extended => "extended after_window",
            _ => "after_window",
        };
        Unavailable::new(reason, operation)
    }

    #[cfg(not(vesper_port))]
    pub(super) fn begin(self, caller: Owner) -> Result<u64, Unavailable> {
        self.rust_begin(caller)
    }

    #[cfg(not(vesper_port))]
    pub(super) fn end(self, caller: Owner, claim: Claim) -> Result<(), Unavailable> {
        self.rust_end(caller, claim)
    }

    #[cfg(any(test, not(vesper_port)))]
    pub(super) fn rust_begin(self, caller: Owner) -> Result<u64, Unavailable> {
        if caller != self.owner {
            return Err(self.error(UnavailableReason::WrongProcessOrThread));
        }
        if self.state != State::Disabled {
            return Err(self.error(UnavailableReason::InvalidState));
        }
        self.generation
            .checked_add(1)
            .ok_or_else(|| self.error(UnavailableReason::Exhausted))
    }

    #[cfg(any(test, not(vesper_port)))]
    pub(super) fn rust_end(self, caller: Owner, claim: Claim) -> Result<(), Unavailable> {
        if caller != self.owner {
            return Err(self.error(UnavailableReason::WrongProcessOrThread));
        }
        if claim.origin != self.origin
            || claim.owner != self.owner
            || self.state != State::Active(claim.generation)
            || self.groups.is_some_and(|n| n != claim.samples)
        {
            return Err(self.error(UnavailableReason::ForeignOrStaleToken));
        }
        Ok(())
    }
}

#[cfg(vesper_port)]
mod native {
    use super::*;
    use crate::binding;

    fn pack((pid, tid): Owner) -> u64 {
        (u64::from(pid as u32) << u32::BITS) | u64::from(tid as u32)
    }

    impl Authority {
        fn window(self) -> binding::repr::WindowState {
            let active = match self.state {
                State::Active(n) => Some(n),
                _ => None,
            };
            binding::repr::WindowState::from_value(&binding::WindowState {
                origin: self.origin,
                owner: pack(self.owner),
                generation: active.unwrap_or(self.generation),
                active: active.is_some(),
            })
        }

        fn check(self, status: u32) -> Result<(), Unavailable> {
            const WRONG_OWNER: u32 = 1;
            const ACTIVE: u32 = 2;
            const EXHAUSTED: u32 = 3;
            const STALE: u32 = 4;
            let reason = match status {
                0 => return Ok(()),
                WRONG_OWNER => UnavailableReason::WrongProcessOrThread,
                ACTIVE => UnavailableReason::InvalidState,
                EXHAUSTED => UnavailableReason::Exhausted,
                STALE => UnavailableReason::ForeignOrStaleToken,
                _ => UnavailableReason::InvalidMetadata,
            };
            Err(self.error(reason))
        }

        pub(in crate::linux) fn begin(self, caller: Owner) -> Result<u64, Unavailable> {
            let plan = binding::pmu_group_begin(
                &self.window(),
                pack(caller),
                self.state == State::Poisoned,
            );
            self.check(plan.status.get())?;
            Ok(plan.generation)
        }

        pub(in crate::linux) fn end(self, caller: Owner, claim: Claim) -> Result<(), Unavailable> {
            self.check(binding::pmu_group_end_status(
                &self.window(),
                pack(caller),
                claim.origin,
                pack(claim.owner),
                claim.generation,
                self.groups.unwrap_or(claim.samples) as u64,
                claim.samples as u64,
            ))
        }
    }
}

#[cfg(all(test, vesper_port))]
mod tests {
    use super::*;
    use std::{hint::black_box, time::Instant};

    fn compare(authority: Authority, caller: Owner) -> usize {
        assert_eq!(authority.begin(caller), authority.rust_begin(caller));
        let mut cases = 1;
        for owner in [authority.owner, (0, 1), (1, 0)] {
            for origin in [authority.origin, !authority.origin] {
                for generation in [authority.generation, !authority.generation] {
                    for samples in [0, 1, 2, usize::MAX] {
                        let claim = Claim {
                            owner,
                            origin,
                            generation,
                            samples,
                        };
                        assert_eq!(
                            authority.end(caller, claim),
                            authority.rust_end(caller, claim)
                        );
                        cases += 1;
                    }
                }
            }
        }
        cases
    }

    #[test]
    fn lifecycle_parity() {
        let mut cases = 0;
        for generation in [0, 1, u64::MAX - 1, u64::MAX] {
            for state in [State::Disabled, State::Active(generation), State::Poisoned] {
                for groups in [None, Some(0), Some(1), Some(2), Some(usize::MAX)] {
                    for owner in [(1, 1), (i32::MAX, i32::MIN), (-1, -1)] {
                        let authority = Authority {
                            owner,
                            origin: u64::MAX,
                            state,
                            generation,
                            groups,
                        };
                        for caller in [owner, (owner.0, !owner.1), (!owner.0, owner.1)] {
                            cases += compare(authority, caller);
                        }
                    }
                }
            }
        }
        assert_eq!(cases, 26_460);
        println!("\nflip-gate differential differences=0 cases={cases}");
    }

    #[test]
    #[ignore = "admission timing excludes syscalls"]
    fn abba_lifecycle() {
        const ROUNDS: usize = 30;
        const SAMPLES: u64 = 200_000;
        const WARMUP: u64 = 10_000;
        fn arm<const VESPER: bool>(samples: u64) -> u128 {
            let start = Instant::now();
            for i in 0..samples {
                let owner = (1, 2);
                let mut authority = black_box(Authority {
                    owner,
                    origin: 3,
                    state: State::Disabled,
                    generation: i,
                    groups: Some(2),
                });
                let caller = black_box(owner);
                let generation = if VESPER {
                    authority.begin(caller)
                } else {
                    authority.rust_begin(caller)
                }
                .unwrap();
                authority.state = State::Active(generation);
                authority.generation = generation;
                let claim = black_box(Claim {
                    owner,
                    origin: 3,
                    generation,
                    samples: 2,
                });
                if VESPER {
                    authority.end(caller, claim)
                } else {
                    authority.rust_end(caller, claim)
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
        println!("\nflip-gate pairs lifecycle {}", pairs.join(" "));
    }
}
