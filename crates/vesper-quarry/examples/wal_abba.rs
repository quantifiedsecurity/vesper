//! ABBA benchmark of the write-ahead log scan (`wal::scan`, whose frame walk is
//! the Vesper `scan_frames` since #3914): scan a log of 4,096 frames per
//! pass. One binary holds one build, so the arms are two builds of this
//! example (the Rust arm from a revision before the port, with this file and
//! the `bench_wal_*` hooks copied in):
//!
//! ```sh
//! wal_abba driver RUST_BIN PORT_BIN
//! ```
//!
//! `window N` prints the nanoseconds of N passes after one warm-up pass and
//! the digest of the scanned records. `driver A B` runs epochs of windows in
//! the order A B B A, checks that both arms scanned the same records, pairs
//! each epoch's totals and reports the median B/A with its 95% interval.
use std::process::Command;
use std::time::Instant;

const FRAMES: usize = 4096;
const PASSES: usize = 100;
const EPOCHS: usize = 15;

fn window(passes: usize) -> (u128, u64) {
    let image = vesper_quarry::wal::bench_wal_image(FRAMES as u64);
    let digest = vesper_quarry::wal::bench_wal_scan(&image);
    let start = Instant::now();
    for _ in 0..passes {
        std::hint::black_box(vesper_quarry::wal::bench_wal_scan(std::hint::black_box(
            &image,
        )));
    }
    (start.elapsed().as_nanos(), digest)
}

fn run(bin: &str) -> (u64, String) {
    let out = Command::new(bin)
        .args(["window", &PASSES.to_string()])
        .output()
        .expect("run arm");
    assert!(out.status.success(), "{bin} failed");
    let text = String::from_utf8_lossy(&out.stdout).to_string();
    let (ns, digest) = text.trim().split_once(' ').expect("`ns digest`");
    (ns.parse().unwrap(), digest.to_string())
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    match args.get(1).map(String::as_str) {
        Some("window") => {
            let (ns, digest) = window(args[2].parse().unwrap());
            println!("{ns} {digest}");
        }
        Some("driver") => {
            let (a, b) = (&args[2], &args[3]);
            let mut pairs = Vec::new();
            let mut ratios = Vec::new();
            for epoch in 0..EPOCHS {
                let (a1, da) = run(a);
                let (b1, db) = run(b);
                let (b2, _) = run(b);
                let (a2, _) = run(a);
                assert_eq!(da, db, "the arms scanned different records");
                let per_frame = |t: u64| t as f64 / (2 * PASSES * FRAMES) as f64;
                println!(
                    "epoch {epoch}: A {:.0} ns/frame, B {:.0} ns/frame, B/A {:.3}",
                    per_frame(a1 + a2),
                    per_frame(b1 + b2),
                    (b1 + b2) as f64 / (a1 + a2) as f64
                );
                ratios.push((b1 + b2) as f64 / (a1 + a2) as f64);
                pairs.push(
                    vesper_bench::PairedSample::new(a1 + a2, b1 + b2, 2 * PASSES as u64).unwrap(),
                );
            }
            ratios.sort_by(f64::total_cmp);
            let analysis = vesper_bench::analyze_pairs(&pairs, 10_000).unwrap();
            println!(
                "median B/A {:.3}x (min {:.3}x, max {:.3}x); 2x gate: {:?}",
                ratios[EPOCHS / 2],
                ratios[0],
                ratios[EPOCHS - 1],
                analysis.decision
            );
            if let Some(interval) = analysis.interval {
                println!(
                    "95% median interval of B/A: {:.3}x..{:.3}x",
                    ratios[interval.lower_rank - 1],
                    ratios[interval.upper_rank - 1]
                );
            }
        }
        _ => {
            eprintln!("usage: wal_abba window N | driver RUST_BIN PORT_BIN");
            std::process::exit(2);
        }
    }
}
