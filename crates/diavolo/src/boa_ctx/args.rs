//! The args as globals of the dialogue's JavaScript.

use super::{BoaCtx, ScriptError, arg_value, copy_cache};
use crate::args_state::ArgsState;
use crate::data::Data;

use boa_engine::{JsObject, JsValue, NativeFunction};
use std::cell::RefCell;
use std::rc::Rc;

impl BoaCtx {
    /// Defines each of `args` as a global accessor property whose getter reads the value from
    /// `data`, so values set since are seen by JS. There is no setter: a `set` line is the only
    /// way a dialogue changes an arg, whatever an expression manages to call.
    ///
    /// The getters lock `data`, so JS must never be evaluated while `data` is locked (the
    /// `lines`/`self`/`prev`/`next` getters rely on the same rule).
    pub(crate) fn define_args(
        &mut self,
        args: &ArgsState,
        data: &Rc<RefCell<Data>>,
    ) -> Result<(), ScriptError> {
        for name in args.names() {
            let getter = arg_getter(data.clone(), name.to_owned());
            Self::define_property(&mut self.context, name, getter)?;
        }
        Ok(())
    }
}

/// The getter of an arg, which gives a copy: a list, a map or a record is frozen (see
/// [`arg_value::to_js`]), and its copy is kept until the value changes, so that reading the arg
/// twice gives the same object.
fn arg_getter(data: Rc<RefCell<Data>>, name: String) -> NativeFunction {
    // SAFETY: `Data` holds no GC-managed value, and the cached copy is a traced capture.
    unsafe {
        NativeFunction::from_closure_with_captures(
            move |_this, _args, cache: &JsObject, context| {
                let data = data.borrow();
                let Some((value, revision)) = data.args.with_revision(&name) else {
                    return Ok(JsValue::undefined());
                };
                if !value.is_compound() {
                    return arg_value::to_js(value, context);
                }
                copy_cache::get_or_make(cache, &name, revision, context, |context| {
                    arg_value::to_js(value, context)
                })
            },
            JsObject::with_null_proto(),
        )
    }
}
