//! Whole-buffer qualification against the independent streaming decoders.
//! Compare complete packets/elements, byte offsets and the first typed error.

use std::fmt::Debug;
use std::hint::black_box;

use vesper_bench::{BenchCase, Invocation, RunConfig, run_abba};
use vesper_chrono::ete::{ASYNC_LEN, EteDecoder, EteElementAt, EteError};
use vesper_chrono::ipt::{PSB_BYTES, PtDecoder, PtError, PtPacketAt};
use vesper_chrono::trace;

const ASYNC: [u8; ASYNC_LEN] = [0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0x80];
// PSBEND, MODE.Exec, TIP.PGE with a full IP, compressed TIP, TNT, TSC, CYC.
const PT_STATE: &[u8] = &[
    0x02, 0x23, 0x99, 1, 0xd1, 0, 1, 2, 3, 4, 5, 6, 7, 0x2d, 1, 2, 0x1e, 0x19, 1, 2, 3, 4, 5, 6, 7,
    0x07, 0x02,
];
// Trace Info and Trace On, VMID and context, long and short addresses,
// an exact-match reference, atoms, then full and partial timestamps.
const ETE_STATE: &[u8] = &[
    0x01, 3, 1, 2, 0x04, 0x81, 0xf2, 0xab, 1, 2, 3, 4, 0x9d, 0, 1, 2, 3, 4, 5, 6, 7, 0x95, 0x91, 1,
    0x91, 0xda, 0xf7, 0x02, 0x81, 0x82, 0x83, 0x84, 0x85, 0x86, 0x87, 0x88, 0x89, 0x03, 1, 2,
];

type Decode<T, E> = fn(&[u8], bool) -> Result<Vec<T>, E>;

struct Codec<T, E> {
    sync: &'static [u8],
    state: &'static [u8],
    // Accepted pairs in the Rust iterator corpus, in suffix order below.
    accepted_headers: [usize; 4],
    rust: Decode<T, E>,
    vesper: Decode<T, E>,
}

const PT: Codec<PtPacketAt, PtError> = Codec {
    sync: &PSB_BYTES,
    state: PT_STATE,
    // An unbroken 0xff suffix cannot terminate a CYC packet.
    accepted_headers: [30_932, 43_922, 49_372, 0],
    rust: |bytes, resync| {
        if resync {
            PtDecoder::sync(bytes)?.collect()
        } else {
            PtDecoder::new(bytes).collect()
        }
    },
    vesper: |bytes, resync| {
        if resync {
            trace::decode_packets(bytes, true)
        } else {
            vesper_chrono::ipt::decode_packets(bytes)
        }
    },
};

const ETE: Codec<EteElementAt, EteError> = Codec {
    sync: &ASYNC,
    state: ETE_STATE,
    // Sixteen zero bytes cannot finish an A-Sync.
    accepted_headers: [7_347, 11_546, 0, 11_510],
    rust: |bytes, resync| {
        if resync {
            EteDecoder::sync(bytes)?.collect()
        } else {
            EteDecoder::new(bytes).collect()
        }
    },
    vesper: |bytes, resync| {
        if resync {
            trace::decode_elements(bytes, true)
        } else {
            vesper_chrono::ete::decode_elements(bytes)
        }
    },
};

impl<T: PartialEq + Debug, E: PartialEq + Debug> Codec<T, E> {
    fn compare(&self, bytes: &[u8], resync: bool) -> bool {
        let expected = (self.rust)(bytes, resync);
        let actual = (self.vesper)(bytes, resync);
        assert_eq!(actual, expected, "resync={resync} {bytes:02x?}");
        expected.is_ok()
    }

    fn qualify(&self) {
        const LEAD_IN: &[u8] = &[0x82, 0x02, 0x82, 0, 0, 0x55];
        const CONTINUATION_BYTES: usize = 16;
        let mut count = 0;
        // Leave out the sync marker entirely. Strict decoding reports the
        // offending leading packet; scan mode reports a missing marker.
        for header in u16::MIN..=u16::MAX {
            let raw = header.to_le_bytes();
            self.compare(&raw, false);
            assert!(!self.compare(&raw, true));
            count += 2;
        }
        // Hit the same packet headers with and without prior decoding state.
        // The tails distinguish missing bytes, terminating zero fields and
        // unterminated continuation or overflowing cycle-count fields.
        let layouts = [
            (&[][..], &[][..]),
            (self.state, self.state),
            (self.state, &[0; CONTINUATION_BYTES][..]),
            (self.state, &[0xff; CONTINUATION_BYTES][..]),
        ];
        for ((history, tail), expected) in layouts.into_iter().zip(self.accepted_headers) {
            let mut bytes = [LEAD_IN, self.sync, history].concat();
            let header_at = bytes.len();
            bytes.extend_from_slice(&u16::MIN.to_le_bytes());
            let tail_at = bytes.len();
            bytes.extend_from_slice(tail);
            let mut successes = 0;
            for header in u16::MIN..=u16::MAX {
                bytes[header_at..tail_at].copy_from_slice(&header.to_le_bytes());
                let strict = self.compare(&bytes[LEAD_IN.len()..], false);
                let scanned = self.compare(&bytes, true);
                assert_eq!(
                    strict, scanned,
                    "resynchronization changed verdict for {header:#x}"
                );
                successes += usize::from(strict);
                count += 2;
            }
            assert_eq!(
                successes, expected,
                "accepted header count for suffix {tail:02x?}"
            );
        }

        // A damaged first sync may expose a later sync. Exercise that case
        // and state transitions spanning two synchronized regions.
        let mut bytes = [self.sync, self.state, self.sync, self.state].concat();
        for resync in [false, true] {
            assert!(self.compare(&bytes, resync));
            count += 1;
            for cut in 0..bytes.len() {
                self.compare(&bytes[..cut], resync);
                count += 1;
                for bit in 0..u8::BITS {
                    bytes[cut] ^= 1 << bit;
                    self.compare(&bytes, resync);
                    count += 1;
                    bytes[cut] ^= 1 << bit;
                }
            }
        }
        println!("flip-gate differential differences=0 cases={count}");
    }

    fn time(&self, workload: &str) {
        const RECORDS: usize = 128;
        let bytes = [self.sync, self.state.repeat(RECORDS).as_slice()].concat();
        let expected = (self.rust)(&bytes, false).unwrap();
        assert!(expected.len() >= RECORDS);
        let arm = |decode| DecodeArm {
            decode,
            bytes: &bytes,
            expected: &expected,
        };
        let config = RunConfig {
            epochs: 30,
            warmup_epochs: 2,
            operations_per_window: 8,
            max_total_calls: 100_000,
            max_elapsed_nanos: 600_000_000_000,
            layout_seed: 1,
        };
        let report = run_abba(config, &mut arm(self.rust), &mut arm(self.vesper)).unwrap();
        let pairs = report
            .pairs()
            .iter()
            .map(|pair| format!("{}:{}", pair.baseline_total(), pair.candidate_total()))
            .collect::<Vec<_>>();
        println!("flip-gate pairs {workload} {}", pairs.join(" "));
    }
}

struct DecodeArm<'a, T, E> {
    decode: Decode<T, E>,
    bytes: &'a [u8],
    expected: &'a [T],
}

impl<T: PartialEq + Debug, E> BenchCase for DecodeArm<'_, T, E> {
    type Input = ();
    type Output = Vec<T>;
    type Error = E;

    fn setup(&mut self, _: Invocation) -> Result<(), E> {
        Ok(())
    }

    fn run(&mut self, (): ()) -> Result<Vec<T>, E> {
        (self.decode)(black_box(self.bytes), false)
    }

    fn teardown(&mut self, actual: Vec<T>) -> Result<(), E> {
        assert_eq!(actual, self.expected);
        Ok(())
    }
}

#[test]
fn pt_matches_streaming_decoder() {
    PT.qualify();
}

#[test]
fn ete_matches_streaming_decoder() {
    ETE.qualify();
}

#[test]
#[ignore = "release timing"]
fn abba_pt() {
    PT.time("pt");
}

#[test]
#[ignore = "release timing"]
fn abba_ete() {
    ETE.time("ete");
}
