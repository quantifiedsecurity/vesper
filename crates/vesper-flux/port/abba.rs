//! Manual ABBA timing for the differential tests: Vesper and the Rust
//! reference run in the order V R R V so drift cancels, and the median of the
//! per-sample sums is reported.
use std::time::Duration;

/// Samples per measurement.
const SAMPLES: usize = 7;

fn median(mut times: Vec<Duration>) -> Duration {
    times.sort();
    times[times.len() / 2]
}

/// Each closure runs its own timed section and returns how long it took.
/// Prints and returns Vesper's median over the reference's median.
pub(crate) fn compare(
    name: &str,
    mut vesper: impl FnMut() -> Duration,
    mut reference: impl FnMut() -> Duration,
) -> f64 {
    let (mut v, mut r) = (Vec::new(), Vec::new());
    for _ in 0..SAMPLES {
        let first = vesper();
        let second = reference();
        let third = reference();
        let fourth = vesper();
        v.push(first + fourth);
        r.push(second + third);
    }
    let (v, r) = (median(v), median(r));
    let ratio = v.as_secs_f64() / r.as_secs_f64();
    println!("{name}: vesper {v:?}, rust {r:?}, {ratio:.3}x");
    ratio
}
