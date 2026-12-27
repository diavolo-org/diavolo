use super::CallArgs;
use crate::dialogue::events::EventName;
use crate::dialogue::qualified::Qualified;

/// The event an `emit` or an `await` line sends (the value of its key) and the values it gives
/// the event's params (`args`, as a `call`'s). [`Line`](crate::Line) reads and writes the keys.
#[derive(Debug, PartialEq, Clone)]
pub struct EventCall {
    pub event: Qualified<EventName>,
    pub args: CallArgs,
}
