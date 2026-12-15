use crate::clock::Timestamp;

#[derive(Debug)]
pub(crate) struct SelectionState {
    pub visited_at: Timestamp,
}
