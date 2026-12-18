use super::{CancelPoint, Exit, NativeTask, TaskRecord};

impl NativeTask {
    pub(super) fn take_cancel(&mut self, requested: bool, at: CancelPoint) -> bool {
        if (requested || self.scope_cancelled()) && self.cancel.is_none() {
            self.cancel = Some(at);
            true
        } else {
            false
        }
    }

    pub(super) fn record_exit(&mut self, e: &Exit) {
        if let Some(scope) = &self.scope {
            let mut scope = scope.borrow_mut();
            if let Some(lease) = self.escrow.take() {
                let shard = scope.shard.as_ref().expect("admitted worker");
                shard.finish(lease, e.status, self.cancel.is_some());
            }
            scope.live.remove(&e.fiber_id);
            scope.records.push(TaskRecord {
                fiber_id: e.fiber_id,
                status: e.status,
                result: e.result,
                cancelled: self.cancel,
                parks: e.parks,
            });
        }
    }
}
