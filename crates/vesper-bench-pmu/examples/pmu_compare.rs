//! Linux x86-64 comparison oracle for vesper/rdpmc/compare.
//! Each record contains the checksum, cycles and instructions as decimal integers.
#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
mod linux {
    use vesper_bench::{
        Arm, BodyStatus, ClockStatus, Invocation, WindowCompletion, WindowObserver,
    };
    use vesper_bench_pmu::{CounterDelta, PerfGroup, RdpmcCounters, Unavailable};

    #[link(name = "z")]
    unsafe extern "C" {
        fn crc32_z(seed: u64, bytes: *const u8, size: usize) -> u64;
    }
    use std::time::Instant;

    const BYTES: usize = 8 * 1024 * 1024;
    const FILL: u8 = 83;
    const EXPECTED: u64 = 3_897_872_461;
    const SEED: u64 = 0;

    fn checksum(bytes: &[u8]) -> u64 {
        // SAFETY: On Linux x86-64 zlib accepts an unsigned long seed, a
        // read-only pointer to exactly bytes.len() initialized octets and size_t.
        unsafe { crc32_z(SEED, bytes.as_ptr(), bytes.len()) }
    }

    fn measure(
        mut observer: impl WindowObserver<Observation = CounterDelta, Error = Unavailable>,
        bytes: &[u8],
    ) -> Result<(), Unavailable> {
        let invocation = Invocation {
            arm: Arm::Baseline,
            epoch: 0,
            window: 0,
            operation: 0,
            warmup: false,
            layout_offset_bytes: 0,
        };
        let token = observer.before_window(invocation, 1)?;
        let started = Instant::now();
        let value = checksum(bytes);
        let elapsed = u64::try_from(started.elapsed().as_nanos()).expect("one window fits u64 ns");
        let completion = WindowCompletion {
            invocation,
            planned_operations: 1,
            attempted_operations: 1,
            successful_operations: 1,
            body: BodyStatus::Completed,
            clock: ClockStatus::Measured(elapsed),
        };
        let delta = observer.after_window(token, completion)?;
        assert_eq!(value, EXPECTED);
        println!("{} {} {}", value, delta.cycles(), delta.instructions());
        Ok(())
    }
    pub fn run() -> Result<(), Unavailable> {
        let bytes = vec![FILL; BYTES];
        assert_eq!(checksum(&bytes), EXPECTED);
        measure(PerfGroup::open()?, &bytes)?;
        measure(RdpmcCounters::open()?, &bytes)
    }
}

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
fn main() -> Result<(), vesper_bench_pmu::Unavailable> {
    linux::run()
}

#[cfg(not(all(target_os = "linux", target_arch = "x86_64")))]
fn main() {
    eprintln!("PMU comparison requires Linux x86-64");
    std::process::exit(1);
}
