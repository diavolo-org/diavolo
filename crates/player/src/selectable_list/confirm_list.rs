#[derive(Debug, Clone, PartialEq)]
pub struct ConfirmList {
    pub yes: String,
    pub no: String,
}

impl Default for ConfirmList {
    fn default() -> Self {
        Self {
            yes: "Yes".to_string(),
            no: "No".to_string(),
        }
    }
}

impl ConfirmList {
    /// Whether the item at `selected_idx` is "yes" (0); any other index is "no".
    pub fn is_approved(&self, selected_idx: usize) -> bool {
        selected_idx == 0
    }
}
