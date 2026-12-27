//! Deserializing helpers that read only what the schema allows, where serde alone reads more.

use indexmap::IndexMap;
use serde::de::{self, Deserialize, DeserializeSeed, Deserializer, MapAccess, SeqAccess};
use std::fmt;
use std::hash::Hash;
use std::marker::PhantomData;

/// For an optional field (`#[serde(default, deserialize_with = "strict::some")]`): a key that
/// is written must have a value, so `key: null` (in YAML also `key:` and `key: ~`) is an error,
/// as the schema says, rather than the same as leaving the key out.
pub(crate) fn some<'de, D, T>(deserializer: D) -> Result<Option<T>, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de>,
{
    not_null(deserializer).map(Some)
}

/// A `T` that is not null. Reading a `T` alone is not enough: from YAML, an empty value (`key:`)
/// or null may be read as a struct with no fields.
pub(crate) fn not_null<'de, D, T>(deserializer: D) -> Result<T, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de>,
{
    Option::<T>::deserialize(deserializer)?.ok_or_else(|| {
        de::Error::custom("a key that is written must have a value: leave the key out instead")
    })
}

/// [`some`] for a map under the key `place`, each of its values included: `potion:` with no value
/// is an error too, as the schema says, and `instead` tells what to write.
pub(crate) fn some_map<'de, D, K, V>(
    deserializer: D,
    place: &str,
    instead: &str,
) -> Result<Option<IndexMap<K, V>>, D::Error>
where
    D: Deserializer<'de>,
    K: Deserialize<'de> + Eq + Hash + fmt::Display,
    V: Deserialize<'de>,
{
    let map: IndexMap<K, Option<V>> = not_null(deserializer)?;
    map.into_iter()
        .map(|(key, value)| match value {
            Some(value) => Ok((key, value)),
            None => Err(de::Error::custom(format!(
                "'{place}.{key}' must have a value: {instead}"
            ))),
        })
        .collect::<Result<_, _>>()
        .map(Some)
}

/// [`not_null`] as a seed, for a value read by hand with `MapAccess::next_value_seed`.
pub(crate) struct NotNull<T>(PhantomData<T>);

impl<T> NotNull<T> {
    pub(crate) fn new() -> Self {
        Self(PhantomData)
    }
}

impl<'de, T: Deserialize<'de>> DeserializeSeed<'de> for NotNull<T> {
    type Value = T;

    fn deserialize<D: Deserializer<'de>>(self, deserializer: D) -> Result<T, D::Error> {
        not_null(deserializer)
    }
}

/// A string, and only a string.
///
/// `String::deserialize` from YAML takes any scalar as its text: `1` as `"1"`, `true` as
/// `"true"`, `~` as `"~"`. The schema takes only a string, so this does too, and says what it
/// found instead. Use it for every string value read from a dialogue file; a map key, which is
/// a string in JSON whatever YAML makes of it, may be read with `String::deserialize`.
pub(crate) fn string<'de, D>(deserializer: D) -> Result<String, D::Error>
where
    D: Deserializer<'de>,
{
    StringOf(None).deserialize(deserializer)
}

/// [`string`] for an optional field, as [`some`].
pub(crate) fn some_string<'de, D>(deserializer: D) -> Result<Option<String>, D::Error>
where
    D: Deserializer<'de>,
{
    string(deserializer).map(Some)
}

/// [`string`] as a seed, naming in its error the key whose value it reads, if given.
#[derive(Debug, Clone, Copy)]
pub(crate) struct StringOf<'a>(pub(crate) Option<&'a str>);

impl StringOf<'_> {
    /// The error for `found`, a scalar if `quotable`: quoting it in YAML makes it a string.
    fn not_a_string<E: de::Error>(self, found: impl fmt::Display, quotable: bool) -> E {
        let hint = if quotable {
            "; to use it as a string, quote it"
        } else {
            ""
        };
        match self.0 {
            Some(key) => E::custom(format!("'{key}' must be a string, but it is {found}{hint}")),
            None => E::custom(format!("expected a string, but it is {found}{hint}")),
        }
    }
}

impl<'de> DeserializeSeed<'de> for StringOf<'_> {
    type Value = String;

    fn deserialize<D: Deserializer<'de>>(self, deserializer: D) -> Result<String, D::Error> {
        deserializer.deserialize_any(self)
    }
}

impl<'de> de::Visitor<'de> for StringOf<'_> {
    type Value = String;

    fn expecting(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        formatter.write_str("a string")
    }

    fn visit_str<E: de::Error>(self, v: &str) -> Result<String, E> {
        Ok(v.to_owned())
    }

    fn visit_string<E: de::Error>(self, v: String) -> Result<String, E> {
        Ok(v)
    }

    fn visit_bool<E: de::Error>(self, v: bool) -> Result<String, E> {
        Err(self.not_a_string(format_args!("the boolean {v}"), true))
    }

    fn visit_i64<E: de::Error>(self, v: i64) -> Result<String, E> {
        Err(self.not_a_string(format_args!("the number {v}"), true))
    }

    fn visit_u64<E: de::Error>(self, v: u64) -> Result<String, E> {
        Err(self.not_a_string(format_args!("the number {v}"), true))
    }

    fn visit_f64<E: de::Error>(self, v: f64) -> Result<String, E> {
        Err(self.not_a_string(format_args!("the number {v}"), true))
    }

    fn visit_unit<E: de::Error>(self) -> Result<String, E> {
        Err(self.not_a_string("null", true))
    }

    fn visit_none<E: de::Error>(self) -> Result<String, E> {
        self.visit_unit()
    }

    fn visit_seq<A: SeqAccess<'de>>(self, _: A) -> Result<String, A::Error> {
        Err(self.not_a_string("a list", false))
    }

    fn visit_map<A: MapAccess<'de>>(self, _: A) -> Result<String, A::Error> {
        Err(self.not_a_string("a map", false))
    }
}
