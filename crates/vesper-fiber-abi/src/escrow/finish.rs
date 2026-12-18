use super::{NativeLease, SharedWorker, policy};

impl SharedWorker {
    /// A return with outstanding tickets still owes compensation. Failure,
    /// cancellation and owner loss always transfer the lease to the ring.
    pub fn finish(&self, lease: NativeLease, status: u64, cancelled: bool) {
        let mut shard = self.0.borrow_mut();
        if policy::can_claim(
            status == crate::abi::exit::COMPLETE,
            cancelled,
            lease.0.state.slot.remaining.get(),
        ) {
            shard.pool.claim(lease.0);
        } else {
            shard.detach(lease);
        }
    }
}
