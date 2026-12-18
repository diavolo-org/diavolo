pub(crate) mod call;
pub(crate) mod choice;
pub(crate) mod confirm;
pub(crate) mod eval;
pub(crate) mod goto;
pub(crate) mod message;
pub(crate) mod optional_message;
pub(crate) mod r#return;
pub(crate) mod selection;

pub(crate) use call::CallVisit;
pub(crate) use choice::ChoiceVisit;
pub(crate) use confirm::ConfirmVisit;
pub(crate) use eval::EvalVisit;
pub(crate) use goto::GotoVisit;
pub(crate) use message::MessageState;
pub(crate) use r#return::ReturnVisit;
pub(crate) use selection::SelectionVisit;
pub use selection::TotalRange;

use crate::visiting_states::{LineStates, VisitingCounting};

/// One visit to a line: what happened on it, kept in the `VisitingCounting` variant for its
/// line type.
pub(crate) trait Visit: Sized {
    /// This type's visits, if `vc` is the variant that holds them.
    fn visits_mut(vc: &mut VisitingCounting) -> Option<&mut LineStates<Self>>;
    /// When the line was visited. Read it through this method, not a field.
    fn visited_at(&self) -> crate::clock::Timestamp;
}

/// Implements `Visit` for a type kept in the given `VisitingCounting` variant.
/// Invoke it in the type's own module, so `visited_at` may stay a private field.
/// `visited_at = |s| expr` reads the visit time from elsewhere than a `visited_at` field.
macro_rules! impl_visit {
    ($ty:ty, $variant:ident) => {
        $crate::visit::impl_visit!($ty, $variant, visited_at = |s| s.visited_at);
    };
    ($ty:ty, $variant:ident, visited_at = |$s:ident| $visited_at:expr) => {
        impl $crate::visit::Visit for $ty {
            fn visits_mut(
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
pub(crate) use impl_visit;
