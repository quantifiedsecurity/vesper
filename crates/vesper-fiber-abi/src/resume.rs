use super::{CancelPoint, Event, NativeTask, OP_READ, OP_YIELD, State};

impl NativeTask {
    pub(super) fn validate_resume(
        &mut self,
        state: &State,
        mut event: Event,
    ) -> Result<(Event, bool), &'static str> {
        let mut requested = false;
        while let Event::Cancelled(inner) = event {
            requested = true;
            event = *inner;
        }
        let point = match (state, &event) {
            (State::Fresh(_), Event::Start) => CancelPoint::BeforeStart,
            (State::Fresh(_), _) => return Err("resumed before start"),
            (State::Parked(_), Event::Start) => return Err("started twice"),
            (State::Parked(k), Event::Yield) if k.request().op == OP_YIELD => {
                CancelPoint::AfterYield
            }
            (State::Parked(k), Event::Io(_)) if k.request().op == OP_READ => CancelPoint::DuringIo,
            (_, Event::Yield) => return Err("yield delivered to a read"),
            (_, Event::Io(_)) => return Err("I/O delivered to a yield"),
            (_, Event::Cancelled(_)) => unreachable!("unwrapped above"),
        };
        Ok((event, self.take_cancel(requested, point)))
    }
}
