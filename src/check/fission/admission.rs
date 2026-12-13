//! Static admission for a closed Pulse worker. The solver searches for
//! a violation with unsigned, double-width multiplication. A timeout,
//! missing solver or malformed answer cannot produce a certificate.
use super::{ESCROW_MEM, World, limit};
use std::io::Write;
use std::process::{Command, Stdio};
use vesper_fiber_abi::escrow::PulseWorkerShard;

pub const POOL_OPTION: &str = "--escrow-pool";
const SOLVER_ENV: &str = "BITWUZLA";
const SOLVER: &str = "bitwuzla";
const PROVED: &[u8] = b"unsat";
const COUNTEREXAMPLE: &[u8] = b"sat";

#[derive(Debug, Clone, Copy)]
pub struct Admission {
    fibers: u64,
    peak: u64,
    capacity: u64,
}

impl Admission {
    pub fn for_worker(
        world: &World,
        worker: &str,
        fibers: u64,
        capacity: u64,
    ) -> Result<Self, String> {
        let function = world
            .functions
            .get(worker)
            .ok_or_else(|| format!("unknown Pulse worker '{worker}'"))?;
        let inferred = world.fission.grades.get(worker).map_or(0, |g| g.escrow_mem);
        let peak = inferred.max(limit(&function.effects, ESCROW_MEM).unwrap_or_default());
        Self::prove(fibers, peak, capacity)
    }

    /// Prove a closed worker's EscrowMem bound before linking its image.
    pub fn prove(fibers: u64, peak: u64, capacity: u64) -> Result<Self, String> {
        if fibers == 0 {
            return Err("max_concurrent_fibers must be positive".into());
        }
        let bytes = fibers
            .checked_mul(peak)
            .ok_or("EscrowMem product overflows u64")?;
        let bits = u64::BITS;
        let query = format!(
            "(set-logic QF_UFBV)
             (assert (bvugt (bvmul ((_ zero_extend {bits}) (_ bv{fibers} {bits}))
                                     ((_ zero_extend {bits}) (_ bv{peak} {bits})))
                            ((_ zero_extend {bits}) (_ bv{capacity} {bits}))))
             (check-sat)
             (exit)\n"
        );
        let binary = std::env::var_os(SOLVER_ENV).unwrap_or_else(|| SOLVER.into());
        let mut child = Command::new(binary)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| format!("cannot start Bitwuzla for escrow admission: {e}"))?;
        let sent = child
            .stdin
            .take()
            .expect("piped input")
            .write_all(query.as_bytes());
        let output = child
            .wait_with_output()
            .map_err(|e| format!("Bitwuzla: {e}"))?;
        sent.map_err(|e| format!("cannot submit escrow proof: {e}"))?;
        let answer = output.stdout.trim_ascii();
        if !output.status.success() {
            return Err(format!(
                "Bitwuzla failed: {}",
                String::from_utf8_lossy(&output.stderr)
            ));
        }
        if answer == COUNTEREXAMPLE || bytes > capacity {
            return Err(format!(
                "EscrowMem requires {bytes} bytes, pool capacity is {capacity}"
            ));
        }
        if answer != PROVED {
            return Err("Bitwuzla did not prove escrow admission".into());
        }
        Ok(Self {
            fibers,
            peak,
            capacity,
        })
    }

    pub(crate) fn peak(self) -> u64 {
        self.peak
    }

    /// Zero-grade entries have no escrow prologue or reaper ring.
    pub fn allocate(self) -> Result<Option<PulseWorkerShard>, String> {
        if self.peak == 0 {
            return Ok(None);
        }
        self.allocate_frame(0, 1).map(Some)
    }

    /// The solver caps quarantined payload bytes. Ticket storage and the
    /// two-word dispatch record are private per-cell overhead, like padding.
    pub(crate) fn allocate_frame(
        self,
        frame: usize,
        tickets: usize,
    ) -> Result<PulseWorkerShard, String> {
        let host =
            |n| usize::try_from(n).map_err(|_| "escrow admission exceeds host address space");
        let fibers = host(self.fibers)?;
        let payload = host(self.peak)?;
        let width = frame.max(payload);
        let budget = width
            .checked_mul(fibers)
            .ok_or("escrow frame size overflow")?;
        let capacity = host(self.capacity)?;
        if payload.checked_mul(fibers).is_none_or(|n| n > capacity) {
            return Err("escrow payload exceeds pool capacity".into());
        }
        PulseWorkerShard::admit_batch(width, fibers, budget, tickets)
            .ok_or_else(|| "cannot preallocate escrow shard".into())
    }
}
