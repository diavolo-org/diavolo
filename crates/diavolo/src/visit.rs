pub(crate) mod call;
pub(crate) mod choice;
pub(crate) mod compute;
pub(crate) mod confirm;
pub(crate) mod event;
pub(crate) mod goto;
pub(crate) mod input;
pub(crate) mod message;
pub(crate) mod optional_message;
pub(crate) mod r#return;
pub(crate) mod selection;
pub(crate) mod set;
pub(crate) mod wait;

pub(crate) use call::CallVisit;
pub(crate) use choice::ChoiceVisit;
pub(crate) use compute::ComputeVisit;
pub(crate) use confirm::ConfirmVisit;
pub(crate) use event::EventVisit;
pub(crate) use goto::GotoVisit;
pub(crate) use input::{EvaluatedInput, InputVisit};
pub(crate) use message::{MessageVisit, ShownMessage};
pub(crate) use r#return::ReturnVisit;
pub(crate) use selection::SelectionVisit;
pub use selection::{SelectionError, TotalRange};
pub(crate) use set::SetVisit;
pub(crate) use wait::WaitVisit;

use crate::visit_log::{LineVisits, VisitsOf};

/// One visit to a line: what happened on it, kept in the `LineVisits` variant for its
/// line type.
pub(crate) trait Visit: Sized {
    /// This type's visits, if `line_visits` is the variant that holds them.
    fn visits_mut(line_visits: &mut LineVisits) -> Option<&mut VisitsOf<Self>>;
    /// When the line was visited. Read it through this method, not a field.
    fn visited_at(&self) -> crate::clock::Timestamp;
}

/// Implements `Visit` for a type kept in the given `LineVisits` variant.
/// Invoke it in the type's own module, so `visited_at` may stay a private field.
/// `visited_at = |s| expr` reads the visit time from elsewhere than a `visited_at` field.
macro_rules! impl_visit {
    ($ty:ty, $variant:ident) => {
        $crate::visit::impl_visit!($ty, $variant, visited_at = |s| s.visited_at);
    };
    ($ty:ty, $variant:ident, visited_at = |$s:ident| $visited_at:expr) => {
        impl $crate::visit::Visit for $ty {
            fn visits_mut(
                line_visits: &mut $crate::visit_log::LineVisits,
            ) -> Option<&mut $crate::visit_log::VisitsOf<Self>> {
                match line_visits {
                    $crate::visit_log::LineVisits::$variant(s) => Some(s),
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
