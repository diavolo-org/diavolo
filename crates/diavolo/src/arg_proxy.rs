//! The JS view of a `mut` list, map or record arg: a proxy whose traps read and change the arg's
//! value in [`Data`], so that writing into it (`inventory.potion -= 1`, `player.bag.potion = 2`)
//! is checked against the arg's type and reported as a change of the arg, as an assignment of
//! the whole arg is.
//!
//! - A map or a record at any depth can be written into: a value of a key or a field is
//!   checked against its type, and `delete` removes a key of a map or an optional field of a
//!   record.
//! - A list is changed only as a whole (`quests = [...quests, quest]`): writing an element or
//!   its `length` (`push` included) throws. A map or a record in a list can be written into.
//! - `Object.defineProperty`, `Object.freeze` and `Object.setPrototypeOf` throw: a value is
//!   changed only by assignment.
//!
//! The proxies hold no value, only a path from the arg: there is one per path, so reading the
//! same value twice gives the same object, and it always shows the arg's current value there.

use super::arg_value::{ArgValue, PathError, Step, ValueError, path_string, type_at};
use super::args_state::ArgError;
use super::data::Data;
use dialogue::{Ident, ParamType, TypeScope};

use boa_engine::object::builtins::JsArray;
use boa_engine::{
    Context, JsNativeError, JsObject, JsResult, JsString, JsValue, NativeFunction, js_string,
};
use std::cell::RefCell;
use std::rc::Rc;

/// The arg a proxy belongs to.
struct Arg {
    data: Rc<RefCell<Data>>,
    key: String,
    ty: ParamType,
    types: TypeScope,
}

/// What a proxy views: a path in an arg, to a value of `ty`.
struct View {
    arg: Rc<Arg>,
    path: Vec<Step>,
    ty: ParamType,
    /// What the names in `ty` refer to.
    types: TypeScope,
}

/// What a proxy views, by the type of the value at its path.
enum Kind<'a> {
    List,
    Map(&'a ParamType),
    /// The record type, and what the names in its fields' types refer to.
    Record(&'a dialogue::RecordType, &'a TypeScope),
}

/// The proxy of the `mut` arg `key` of type `ty`, a list, a map or a record. Its proxies (it
/// and those of the values in it) are kept in `cache`, one per path.
pub(crate) fn arg_proxy(
    data: Rc<RefCell<Data>>,
    key: &str,
    ty: &ParamType,
    types: TypeScope,
    cache: &JsObject,
    context: &mut Context,
) -> JsResult<JsObject> {
    let arg = Rc::new(Arg {
        data,
        key: key.to_owned(),
        ty: ty.clone(),
        types,
    });
    proxy_at(&arg, Vec::new(), cache, context)
}

/// The proxy of the value at `path` in `arg`, made once and then taken from `cache`.
fn proxy_at(
    arg: &Rc<Arg>,
    path: Vec<Step>,
    cache: &JsObject,
    context: &mut Context,
) -> JsResult<JsObject> {
    let cache_key = JsString::from(path_string(&path).as_str());
    if let Some(proxy) = cache.get(cache_key.clone(), context)?.as_object() {
        return Ok(proxy);
    }
    let (ty, types) = type_at(&arg.ty, &path, &arg.types)
        .map(|(ty, types)| (ty.clone(), types.clone()))
        .expect("a proxy is made only for a path its type has");
    // A list's proxy has an array as target, so that `Array.isArray` holds and array methods
    // are found; a map's or a record's has an object with no prototype.
    let target: JsObject = match ty {
        ParamType::List(_) => JsArray::new(context)?.into(),
        _ => JsObject::with_null_proto(),
    };
    let view = Rc::new(View {
        arg: arg.clone(),
        path,
        ty,
        types,
    });
    let handler = JsObject::with_null_proto();
    let traps: [(&str, Trap); 9] = [
        ("get", get),
        ("set", set),
        ("has", has),
        ("deleteProperty", delete_property),
        ("ownKeys", own_keys),
        ("getOwnPropertyDescriptor", get_own_property_descriptor),
        ("defineProperty", refuse),
        ("preventExtensions", refuse),
        ("setPrototypeOf", refuse),
    ];
    for (name, trap) in traps {
        let view = view.clone();
        // SAFETY: the closure captures only `Rc<View>`, which holds no GC-managed value;
        // the cache of proxies is a traced capture.
        let function = unsafe {
            NativeFunction::from_closure_with_captures(
                move |_this, args, cache: &JsObject, context| trap(&view, args, cache, context),
                cache.clone(),
            )
        };
        handler.set(
            js_string!(name),
            function.to_js_function(context.realm()),
            true,
            context,
        )?;
    }
    let proxy = context
        .intrinsics()
        .constructors()
        .proxy()
        .constructor()
        .construct(&[target.into(), handler.into()], None, context)?;
    cache.set(cache_key, proxy.clone(), true, context)?;
    Ok(proxy)
}

type Trap = fn(&View, &[JsValue], &JsObject, &mut Context) -> JsResult<JsValue>;

impl View {
    fn kind(&self) -> Kind<'_> {
        match &self.ty {
            ParamType::List(_) => Kind::List,
            ParamType::Map(inner) => Kind::Map(inner),
            ParamType::Record(name) => {
                let (record, types) = self
                    .types
                    .record(name)
                    .expect("a dialogue declares its record types");
                Kind::Record(record, types)
            }
            _ => unreachable!("a proxy views a list, a map or a record"),
        }
    }

    /// The step to `name` from the value viewed: an index of a list, else a key.
    fn step(&self, name: &str) -> Option<Step> {
        match self.ty {
            ParamType::List(_) => {
                let index: usize = name.parse().ok()?;
                // Only the canonical form: `"01"` is no index.
                (index.to_string() == name).then_some(Step::Index(index))
            }
            _ => Some(Step::Key(name.to_owned())),
        }
    }

    /// The path to `step` from the value viewed.
    fn path_to(&self, step: Step) -> Vec<Step> {
        let mut path = self.path.clone();
        path.push(step);
        path
    }

    /// What the value viewed has under `name`: `None` if nothing, else the value if it is a
    /// scalar, or `Err` with its path if it is a list, a map or a record (given as a proxy).
    fn child(&self, name: &str) -> Option<Result<ArgValue, Vec<Step>>> {
        let step = self.step(name)?;
        let data = self.arg.data.borrow();
        let value = data.args.value_at(&self.arg.key, &self.path)?;
        let child = value.at(std::slice::from_ref(&step))?;
        Some(if child.is_compound() {
            Err(self.path_to(step))
        } else {
            Ok(child.clone())
        })
    }

    /// The names of the values in the value viewed: its indices or keys, in order.
    fn names(&self) -> Vec<String> {
        let data = self.arg.data.borrow();
        match data.args.value_at(&self.arg.key, &self.path) {
            Some(ArgValue::List(values)) => (0..values.len()).map(|i| i.to_string()).collect(),
            Some(ArgValue::Object(values)) => values.keys().cloned().collect(),
            _ => Vec::new(),
        }
    }

    /// The number of elements of the list viewed, 0 if it is gone.
    fn length(&self) -> usize {
        let data = self.arg.data.borrow();
        match data.args.value_at(&self.arg.key, &self.path) {
            Some(ArgValue::List(values)) => values.len(),
            _ => 0,
        }
    }

    /// The JS value of `name` in the value viewed, `None` if it has none.
    fn js_child(
        &self,
        name: &str,
        cache: &JsObject,
        context: &mut Context,
    ) -> JsResult<Option<JsValue>> {
        match self.child(name) {
            None => Ok(None),
            Some(Ok(scalar)) => scalar.to_js(context).map(Some),
            Some(Err(path)) => Ok(Some(proxy_at(&self.arg, path, cache, context)?.into())),
        }
    }

    /// A `TypeError` about the arg, for a write the type does not allow.
    fn type_error(&self, error: PathError) -> boa_engine::JsError {
        let error = ArgError::TypeMismatch {
            key: self.arg.key.clone(),
            error,
        };
        JsNativeError::typ().with_message(error.to_string()).into()
    }

    /// A `TypeError` saying that the value viewed is changed only by assigning the arg.
    fn assign_whole(&self, what: &str) -> boa_engine::JsError {
        let at = match self.path.as_slice() {
            [] => String::new(),
            path => format!(" at {}", path_string(path)),
        };
        JsNativeError::typ()
            .with_message(format!(
                "arg '{}'{at} cannot be changed by {what}: assign the arg a new value instead",
                self.arg.key
            ))
            .into()
    }
}

/// The name a trap is given: a string key. A symbol is `None`.
fn string_key(args: &[JsValue]) -> Option<String> {
    args.get(1)?
        .as_string()
        .map(|name| name.to_std_string_escaped())
}

fn target(args: &[JsValue]) -> JsObject {
    args.first()
        .and_then(JsValue::as_object)
        .expect("a trap is given its target")
}

fn get(
    view: &View,
    args: &[JsValue],
    cache: &JsObject,
    context: &mut Context,
) -> JsResult<JsValue> {
    if let Some(name) = string_key(args) {
        if matches!(view.kind(), Kind::List) && name == "length" {
            return Ok(view.length().into());
        }
        if let Some(value) = view.js_child(&name, cache, context)? {
            return Ok(value);
        }
    }
    // Anything else is the target's: what its prototype has (`Array.prototype.map`,
    // `Symbol.iterator`), else `undefined`.
    let key = args
        .get(1)
        .cloned()
        .unwrap_or_default()
        .to_property_key(context)?;
    target(args).get(key, context)
}

fn set(
    view: &View,
    args: &[JsValue],
    _cache: &JsObject,
    context: &mut Context,
) -> JsResult<JsValue> {
    let Some(name) = string_key(args) else {
        return Err(view.assign_whole("setting a symbol"));
    };
    let value = args.get(2).cloned().unwrap_or_default();
    let (ty, types) = match view.kind() {
        Kind::List => return Err(view.assign_whole("writing into a list")),
        Kind::Map(inner) => {
            if let Err(error) = Ident::try_from(name.clone()) {
                return Err(view.type_error(PathError::at_path(&view.path, ValueError::Key(error))));
            }
            (inner, &view.types)
        }
        Kind::Record(record, types) => match record.get(&name) {
            Some(field) => (&field.ty, types),
            None => {
                let ParamType::Record(record_name) = &view.ty else {
                    unreachable!("a record's view has a record type")
                };
                return Err(view.type_error(PathError::at_path(
                    &view.path,
                    ValueError::UnknownField {
                        record: record_name.to_string(),
                        field: name,
                    },
                )));
            }
        },
    };
    // Checked before `data` is locked: reading an object may run its getters.
    let new = ArgValue::from_js(&value, ty, types, context)?
        .map_err(|error| view.type_error(error.under(&view.path_to(Step::Key(name.clone())))))?;
    tracing::debug!(
        "Arg '{}' set at {}.{name} to {new}",
        view.arg.key,
        path_string(&view.path)
    );
    view.arg
        .data
        .borrow_mut()
        .args
        .set_in(&view.arg.key, &view.path, &name, Some(new))
        .map_err(|message| JsNativeError::typ().with_message(message))?;
    Ok(true.into())
}

fn delete_property(
    view: &View,
    args: &[JsValue],
    _cache: &JsObject,
    _context: &mut Context,
) -> JsResult<JsValue> {
    let Some(name) = string_key(args) else {
        return Ok(true.into());
    };
    match view.kind() {
        Kind::List => return Err(view.assign_whole("deleting from a list")),
        Kind::Map(_) => {}
        Kind::Record(record, _) => match record.get(&name) {
            None => return Ok(true.into()),
            Some(field) if !field.optional => {
                let ParamType::Record(record_name) = &view.ty else {
                    unreachable!("a record's view has a record type")
                };
                return Err(view.type_error(PathError::at_path(
                    &view.path,
                    ValueError::MissingField {
                        record: record_name.to_string(),
                        field: name,
                    },
                )));
            }
            Some(_) => {}
        },
    }
    view.arg
        .data
        .borrow_mut()
        .args
        .set_in(&view.arg.key, &view.path, &name, None)
        .map_err(|message| JsNativeError::typ().with_message(message))?;
    Ok(true.into())
}

fn has(
    view: &View,
    args: &[JsValue],
    _cache: &JsObject,
    context: &mut Context,
) -> JsResult<JsValue> {
    if let Some(name) = string_key(args)
        && ((matches!(view.kind(), Kind::List) && name == "length") || view.child(&name).is_some())
    {
        return Ok(true.into());
    }
    let key = args
        .get(1)
        .cloned()
        .unwrap_or_default()
        .to_property_key(context)?;
    target(args).has_property(key, context).map(Into::into)
}

fn own_keys(
    view: &View,
    _args: &[JsValue],
    _cache: &JsObject,
    context: &mut Context,
) -> JsResult<JsValue> {
    let mut names: Vec<JsValue> = view
        .names()
        .into_iter()
        .map(|name| JsString::from(name.as_str()).into())
        .collect();
    if matches!(view.kind(), Kind::List) {
        // The target array's own `length`, which a proxy must report.
        names.push(js_string!("length").into());
    }
    Ok(JsArray::from_iter(names, context).into())
}

fn get_own_property_descriptor(
    view: &View,
    args: &[JsValue],
    cache: &JsObject,
    context: &mut Context,
) -> JsResult<JsValue> {
    let Some(name) = string_key(args) else {
        return Ok(JsValue::undefined());
    };
    let is_list = matches!(view.kind(), Kind::List);
    // Configurable, as the target has no such property; a list's elements are not writable.
    let (value, writable, enumerable, configurable) = if is_list && name == "length" {
        // As the target array's own `length`: writable, but not configurable.
        (view.length().into(), true, false, false)
    } else {
        match view.js_child(&name, cache, context)? {
            Some(value) => (value, !is_list, true, true),
            None => return Ok(JsValue::undefined()),
        }
    };
    let descriptor = JsObject::with_object_proto(context.intrinsics());
    descriptor.set(js_string!("value"), value, true, context)?;
    descriptor.set(js_string!("writable"), writable, true, context)?;
    descriptor.set(js_string!("enumerable"), enumerable, true, context)?;
    descriptor.set(js_string!("configurable"), configurable, true, context)?;
    Ok(descriptor.into())
}

/// `defineProperty`, `preventExtensions` and `setPrototypeOf`: a value is changed only by
/// assignment.
fn refuse(
    view: &View,
    _args: &[JsValue],
    _cache: &JsObject,
    _context: &mut Context,
) -> JsResult<JsValue> {
    Err(view.assign_whole("defining, freezing or changing the prototype"))
}
