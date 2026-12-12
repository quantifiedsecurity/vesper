//! Self-checking real-provider probe. Unavailable prints its structured reason
//! and exits 2. Broken reads or failed cleanup are probe failures.
use std::{convert::Infallible, hint::black_box};
use vesper_bench::{BenchCase, Invocation, ObservedRunError, RunConfig, run_abba_observed};
use vesper_bench_pmu::{PerfGroup, Unavailable, UnavailableReason};

const UNAVAILABLE: i32 = 2;
const WINDOWS_PER_EPOCH: usize = 4;
const MIX_ROUNDS: u64 = 2048;
const MIX_MULTIPLIER: u64 = 6364136223846793005;

fn provider_error(error: Unavailable) -> ! {
    use UnavailableReason::*;
    eprintln!("{error}");
    std::process::exit(match error.reason {
        UnsupportedPlatform | PermissionDenied | OsError | NoHardwarePmu | NotFullyScheduled
        | NoEvents => UNAVAILABLE,
        _ => 1,
    })
}

struct Work;
impl BenchCase for Work {
    type Input = u64;
    type Output = u64;
    type Error = Infallible;
    fn setup(&mut self, invocation: Invocation) -> Result<u64, Infallible> {
        Ok(invocation.operation as u64 + 1)
    }
    fn run(&mut self, mut value: u64) -> Result<u64, Infallible> {
        for i in 0..MIX_ROUNDS {
            value = black_box(value.wrapping_mul(MIX_MULTIPLIER).wrapping_add(i));
        }
        Ok(value)
    }
}
fn main() {
    let mut group = match PerfGroup::open() {
        Ok(group) => group,
        Err(error) => provider_error(error),
    };
    let config = RunConfig {
        epochs: 2,
        warmup_epochs: 1,
        operations_per_window: 8,
        ..RunConfig::default()
    };
    match run_abba_observed(config, &mut Work, &mut Work, &mut group) {
        Ok(run) => {
            assert_eq!(
                run.observations().len(),
                (config.epochs + config.warmup_epochs) * WINDOWS_PER_EPOCH
            );
            for window in run.observations() {
                let counter = &window.observation;
                assert!(counter.cycles() > 0 && counter.instructions() > 0);
                assert!(counter.enabled_nanos() > 0);
                assert_eq!(counter.enabled_nanos(), counter.running_nanos());
                assert_eq!(
                    window.completion.successful_operations,
                    config.operations_per_window
                );
                println!(
                    "{} {:?} warmup={} cycles={} instructions={} enabled_ns={} running_ns={}",
                    counter.provider(),
                    window.invocation.arm,
                    window.invocation.warmup,
                    counter.cycles(),
                    counter.instructions(),
                    counter.enabled_nanos(),
                    counter.running_nanos()
                );
            }
        }
        Err(ObservedRunError::Observer {
            error,
            cleanup_errors: 0,
            ..
        }) => provider_error(error.error),
        Err(error) => {
            eprintln!("{error}");
            std::process::exit(1);
        }
    }
}
