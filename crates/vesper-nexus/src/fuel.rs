//! Deterministic fuel accounting and quantum scheduling (§30.1 item 4).
//!
//! Wasmtime meters guest instructions with fuel. A tenant gets a total budget
//! and a quantum; the guest yields back to the host each time it burns one
//! quantum (`Store::fuel_async_yield_interval`) and traps with out-of-fuel once
//! the budget is gone. Which tenant runs next is a [`QuantumScheduler`]
//! decision. The trait mirrors SimPulse's `next_task`/`yield_task`/`finish`
//! shape; [`crate::pulse::SimPulseScheduler`] drives it from a SimPulse run
//! queue.
//!
//! Nothing here reads a real clock. Epoch ticks are advanced by the scheduler
//! loop itself (one tick per round), so epoch deadlines are deterministic too.

use crate::table::TenantId;
use std::fmt;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FuelError {
    FuelExhausted { requested: u64, remaining: u64 },
    ZeroQuantum,
}
impl fmt::Display for FuelError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::FuelExhausted {
                requested,
                remaining,
            } => write!(
                f,
                "fuel exhausted: requested {requested}, remaining {remaining}"
            ),
            Self::ZeroQuantum => write!(f, "fuel quantum must be nonzero"),
        }
    }
}
impl std::error::Error for FuelError {}

/// Host-side fuel meter (the §30.5 `FuelAccountant`), used for host-charged
/// work such as host calls; guest instruction fuel is metered by Wasmtime.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FuelAccountant {
    remaining: u64,
    consumed: u64,
}
impl FuelAccountant {
    pub const fn new(budget: u64) -> Self {
        Self {
            remaining: budget,
            consumed: 0,
        }
    }
    pub const fn remaining(&self) -> u64 {
        self.remaining
    }
    pub const fn consumed(&self) -> u64 {
        self.consumed
    }
    /// Charge `cost`. An over-budget charge drains the meter and fails, so a
    /// guest cannot retry with smaller charges to squeeze in extra work.
    #[cfg(vesper_port)]
    #[inline]
    pub fn charge(&mut self, cost: u64) -> Result<(), FuelError> {
        let r = crate::binding::fuel_charge(self.remaining, self.consumed, cost);
        self.remaining = r.remaining;
        self.consumed = r.consumed;
        if r.ok.get() {
            Ok(())
        } else {
            Err(FuelError::FuelExhausted {
                requested: cost,
                remaining: r.exhausted_remaining,
            })
        }
    }

    #[cfg(any(not(vesper_port), test))]
    #[inline]
    fn charge_rust(&mut self, cost: u64) -> Result<(), FuelError> {
        if cost > self.remaining {
            let remaining = self.remaining;
            self.consumed += remaining;
            self.remaining = 0;
            return Err(FuelError::FuelExhausted {
                requested: cost,
                remaining,
            });
        }
        self.remaining -= cost;
        self.consumed += cost;
        Ok(())
    }
}

/// A tenant's scheduling parameters.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TenantQuantum {
    pub tenant: TenantId,
    /// Fuel per slice before the guest is preempted.
    pub quantum: u64,
    /// Total fuel before the guest traps out of fuel.
    pub budget: u64,
}

/// SimPulse-style run queue for preemptible plugin calls.
///
/// `Token` is whatever the scheduler uses to name a runnable job (a SimPulse
/// `RunToken`, an index). Each slot index passed to [`Self::admit`] is stable
/// for the job's lifetime.
pub trait QuantumScheduler {
    type Token;
    /// A job became runnable.
    fn admit(&mut self, job: usize, tenant: TenantId);
    /// Pick the next job to run for one quantum, or `None` when idle.
    fn next_job(&mut self) -> Option<(Self::Token, usize)>;
    /// The job exhausted its quantum and was preempted; it stays runnable.
    fn preempted(&mut self, token: Self::Token);
    /// The job returned or trapped; it leaves the queue.
    fn finished(&mut self, token: Self::Token);
}

/// FIFO round robin: a preempted job goes to the back of the queue.
#[cfg(vesper_port)]
#[derive(Debug)]
pub struct RoundRobin {
    queue: crate::binding::RunnableQueue,
}
#[cfg(vesper_port)]
impl RoundRobin {
    pub fn with_capacity(n: usize) -> Self {
        assert!(
            n <= isize::MAX as usize / size_of::<usize>(),
            "capacity overflow"
        );
        Self {
            queue: crate::binding::runnable_queue(n as u64),
        }
    }
}
#[cfg(vesper_port)]
impl QuantumScheduler for RoundRobin {
    type Token = usize;
    fn admit(&mut self, job: usize, tenant: TenantId) {
        crate::binding::runnable_admit(&mut self.queue, job as u64, tenant);
    }
    fn next_job(&mut self) -> Option<(usize, usize)> {
        crate::binding::runnable_next(&mut self.queue).map(|job| (job as usize, job as usize))
    }
    fn preempted(&mut self, token: usize) {
        crate::binding::runnable_preempt(&mut self.queue, token as u64);
    }
    fn finished(&mut self, _token: usize) {}
}

#[cfg(not(vesper_port))]
pub use reference::RoundRobin;

#[cfg(any(not(vesper_port), test))]
mod reference {
    use super::*;

    /// FIFO scheduler for targets without the native port and the differential oracle.
    #[derive(Debug)]
    pub struct RoundRobin {
        queue: std::collections::VecDeque<usize>,
    }
    impl RoundRobin {
        pub fn with_capacity(n: usize) -> Self {
            Self {
                queue: std::collections::VecDeque::with_capacity(n),
            }
        }
    }
    impl QuantumScheduler for RoundRobin {
        type Token = usize;
        fn admit(&mut self, job: usize, _tenant: TenantId) {
            self.queue.push_back(job);
        }
        fn next_job(&mut self) -> Option<(usize, usize)> {
            self.queue.pop_front().map(|j| (j, j))
        }
        fn preempted(&mut self, token: usize) {
            self.queue.push_back(token);
        }
        fn finished(&mut self, _token: usize) {}
    }
}

/// One entry of the deterministic schedule trace.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SliceEvent {
    /// Tenant ran one full quantum and was preempted.
    Preempted { tenant: TenantId, slice: u32 },
    /// Tenant's call completed in this slice.
    Completed { tenant: TenantId, slice: u32 },
    /// Tenant's call trapped in this slice (out of fuel, epoch, guest trap).
    Trapped { tenant: TenantId, slice: u32 },
}

/// Per-tenant accounting at the end of a scheduled run.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TenantUsage {
    pub tenant: TenantId,
    pub slices: u32,
    pub fuel_consumed: u64,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(vesper_port)]
    #[test]
    fn round_robin_matches_fifo_across_growth_and_zero_admission() {
        const TENANT: TenantId = 42;
        #[derive(Clone, Copy)]
        enum Action {
            AdmitZero,
            AdmitNext,
            AdmitMax,
            Preempt,
            Finish,
        }
        const ACTIONS: [Action; 5] = [
            Action::AdmitZero,
            Action::AdmitNext,
            Action::AdmitMax,
            Action::Preempt,
            Action::Finish,
        ];
        const DEPTH: u32 = 6;
        let mut cases = 0;
        for capacity in [0, 1, 3, 16] {
            for mut sequence in 0..ACTIONS.len().pow(DEPTH) {
                let mut rust = reference::RoundRobin::with_capacity(capacity);
                let mut port = RoundRobin::with_capacity(capacity);
                for step in 0..DEPTH {
                    let action = ACTIONS[sequence % ACTIONS.len()];
                    sequence /= ACTIONS.len();
                    let job = match action {
                        Action::AdmitZero => 0,
                        Action::AdmitNext => step as usize + 1,
                        Action::AdmitMax => usize::MAX,
                        Action::Preempt | Action::Finish => {
                            let expected = rust.next_job();
                            let actual = port.next_job();
                            assert_eq!(actual, expected);
                            if let Some((token, _)) = expected {
                                if matches!(action, Action::Preempt) {
                                    rust.preempted(token);
                                    port.preempted(token);
                                } else {
                                    rust.finished(token);
                                    port.finished(token);
                                }
                            }
                            continue;
                        }
                    };
                    rust.admit(job, TENANT);
                    port.admit(job, TENANT);
                }
                while let Some((token, job)) = rust.next_job() {
                    assert_eq!(port.next_job(), Some((token, job)));
                    rust.finished(token);
                    port.finished(token);
                }
                assert_eq!(port.next_job(), None);
                cases += 1;
            }
        }
        println!("flip-gate differential differences=0 cases={cases}");
    }

    #[cfg(vesper_port)]
    #[test]
    #[ignore = "release ABBA for the runnable queue"]
    fn abba_runnable_queue() {
        use std::hint::black_box;
        use std::time::Instant;
        const JOBS: usize = 256;
        const SLICES: usize = 8192;
        const PAIRS: usize = 30;
        fn run(mut queue: impl QuantumScheduler<Token = usize>) -> usize {
            for job in 0..JOBS {
                queue.admit(black_box(job), 0);
            }
            for _ in 0..SLICES {
                let (token, job) = queue.next_job().unwrap();
                black_box(job);
                queue.preempted(token);
            }
            queue.next_job().unwrap().1
        }
        let rust = || run(reference::RoundRobin::with_capacity(JOBS));
        let port = || run(RoundRobin::with_capacity(JOBS));
        assert_eq!(rust(), port());
        let time = |run: fn() -> usize| {
            let start = Instant::now();
            black_box(run());
            start.elapsed().as_nanos()
        };
        let mut pairs = Vec::with_capacity(PAIRS);
        for _ in 0..PAIRS {
            let first = time(rust);
            let candidate = time(port) + time(port);
            let reference = first + time(rust);
            pairs.push(format!("{reference}:{candidate}"));
        }
        println!("flip-gate pairs runnable_queue {}", pairs.join(" "));
    }

    #[test]
    fn charge_drains_on_overrun() {
        let mut f = FuelAccountant::new(10);
        f.charge(4).unwrap();
        assert_eq!(
            f.charge(7),
            Err(FuelError::FuelExhausted {
                requested: 7,
                remaining: 6
            })
        );
        assert_eq!((f.remaining(), f.consumed()), (0, 10));
        assert!(f.charge(1).is_err());
        f.charge(0).unwrap();
    }

    #[test]
    fn charge_matches_rust() {
        let cases: &[(u64, &[u64])] = &[
            (0, &[0, 1, u64::MAX]),
            (10, &[0, 4, 6, 1]),
            (10, &[4, 7, 0, 1]),
            (100, &[10, 25, 65, 1]),
            (100, &[100, 0, 1]),
            (1_000_000, &[500_000, 500_001, 0]),
        ];
        for &(budget, costs) in cases {
            let mut port = FuelAccountant::new(budget);
            let mut rust = FuelAccountant::new(budget);
            for &cost in costs {
                let port_res = port.charge(cost);
                let rust_res = rust.charge_rust(cost);
                assert_eq!(port_res, rust_res, "budget={budget}, cost={cost}");
                assert_eq!(port.remaining(), rust.remaining());
                assert_eq!(port.consumed(), rust.consumed());
            }
        }
    }

    #[cfg(vesper_port)]
    #[test]
    #[ignore = "ABBA speed benchmark; run with --ignored --nocapture"]
    fn abba_fuel_charge() {
        use std::hint::black_box;
        use std::time::Instant;

        const WARMUP_ITERS: usize = 1_000;
        const BENCH_ITERS: usize = 500_000;
        const ROUNDS: usize = 5;
        const INITIAL_BUDGET: u64 = 1_000_000_000;
        const STEP_COST: u64 = 7;

        let run_port = |iters: usize| -> u64 {
            let mut f = FuelAccountant::new(INITIAL_BUDGET);
            for _ in 0..iters {
                let _ = black_box(f.charge(black_box(STEP_COST)));
            }
            f.remaining()
        };
        let run_rust = |iters: usize| -> u64 {
            let mut f = FuelAccountant::new(INITIAL_BUDGET);
            for _ in 0..iters {
                let _ = black_box(f.charge_rust(black_box(STEP_COST)));
            }
            f.remaining()
        };

        black_box(run_port(WARMUP_ITERS));
        black_box(run_rust(WARMUP_ITERS));

        let mut ratios = Vec::with_capacity(ROUNDS);
        for _ in 0..ROUNDS {
            let t0 = Instant::now();
            black_box(run_port(BENCH_ITERS));
            let a1 = t0.elapsed().as_nanos() as f64;

            let t1 = Instant::now();
            black_box(run_rust(BENCH_ITERS));
            let b1 = t1.elapsed().as_nanos() as f64;

            let t2 = Instant::now();
            black_box(run_rust(BENCH_ITERS));
            let b2 = t2.elapsed().as_nanos() as f64;

            let t3 = Instant::now();
            black_box(run_port(BENCH_ITERS));
            let a2 = t3.elapsed().as_nanos() as f64;

            ratios.push((a1 + a2) / (b1 + b2));
        }
        ratios.sort_by(|x, y| x.total_cmp(y));
        let median = ratios[ROUNDS / 2];
        println!(
            "abba_fuel_charge: median={median:.3}x [{:.3}, {:.3}]",
            ratios[0],
            ratios[ROUNDS - 1]
        );
    }

    #[test]
    fn round_robin_requeues_preempted_jobs() {
        let mut rr = RoundRobin::with_capacity(2);
        rr.admit(0, 1);
        rr.admit(1, 2);
        let (t, j) = rr.next_job().unwrap();
        assert_eq!(j, 0);
        rr.preempted(t);
        assert_eq!(rr.next_job().unwrap().1, 1);
        assert_eq!(rr.next_job().unwrap().1, 0);
        assert!(rr.next_job().is_none());
    }
}
