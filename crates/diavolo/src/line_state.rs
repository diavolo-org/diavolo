pub(crate) mod call;
pub(crate) mod choice;
pub(crate) mod confirm;
pub(crate) mod eval;
pub(crate) mod goto;
pub(crate) mod message;
pub(crate) mod optional_message;
pub(crate) mod r#return;
pub(crate) mod selection;

pub(crate) use call::CallState;
pub(crate) use choice::ChoiceState;
pub(crate) use confirm::ConfirmState;
pub(crate) use eval::EvalState;
pub(crate) use goto::GotoState;
pub(crate) use message::MessageState;
pub(crate) use r#return::ReturnState;
pub(crate) use selection::SelectionState;
pub use selection::TotalRange;

use crate::visiting_states::{LineStates, VisitingCounting};

/// The state of one visit to a line, kept in the `VisitingCounting` variant for its line type.
pub(crate) trait LineState: Sized {
    /// This type's visits, if `vc` is the variant that holds them.
    fn states(vc: &VisitingCounting) -> Option<&LineStates<Self>>;
    /// This type's visits, if `vc` is the variant that holds them.
    fn states_mut(vc: &mut VisitingCounting) -> Option<&mut LineStates<Self>>;
    /// When the line was visited. Read it through this method, not a field.
    fn visited_at(&self) -> crate::clock::Timestamp;
}

/// Implements `LineState` for a type kept in the given `VisitingCounting` variant.
/// Invoke it in the type's own module, so `visited_at` may stay a private field.
/// `visited_at = |s| expr` reads the visit time from elsewhere than a `visited_at` field.
macro_rules! impl_line_state {
    ($ty:ty, $variant:ident) => {
        $crate::line_state::impl_line_state!($ty, $variant, visited_at = |s| s.visited_at);
    };
    ($ty:ty, $variant:ident, visited_at = |$s:ident| $visited_at:expr) => {
        impl $crate::line_state::LineState for $ty {
            fn states(
                vc: &$crate::visiting_states::VisitingCounting,
            ) -> Option<&$crate::visiting_states::LineStates<Self>> {
                match vc {
                    $crate::visiting_states::VisitingCounting::$variant(s) => Some(s),
                    _ => None,
                }
            }

            fn states_mut(
                vc: &mut $crate::visiting_states::VisitingCounting,
            ) -> Option<&mut $crate::visiting_states::LineStates<Self>> {
                match vc {
                    $crate::visiting_states::VisitingCounting::$variant(s) => Some(s),
                    _ => None,
                }
            }

            fn visited_at(&self) -> $crate::clock::Timestamp {
                let $s = self;
                $visited_at
            }
        }
    };
}
pub(crate) use impl_line_state;
