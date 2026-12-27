//! A value kept as it was read, to be read again once the type it is meant to be is known: a
//! line's `options`, written before the key that says which kind of line it is.
//!
//! Unlike a JSON value, it keeps a map's entries as written, duplicates included, so the type
//! it is read as finds a key written twice just as when reading the file directly; and it
//! keeps numbers that JSON has no room for, such as YAML's `.nan`.

use serde::de::value::{MapDeserializer, SeqDeserializer};
use serde::de::{self, Deserialize, Deserializer, IntoDeserializer, MapAccess, SeqAccess};
use std::fmt;
use std::marker::PhantomData;

#[derive(Debug, Clone, PartialEq)]
pub(super) enum Buffered {
    Unit,
    Bool(bool),
    U64(u64),
    I64(i64),
    F64(f64),
    String(String),
    Seq(Vec<Buffered>),
    /// The entries in the order written, a key written twice twice.
    Map(Vec<(Buffered, Buffered)>),
}

impl<'de> Deserialize<'de> for Buffered {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct Visitor;

        impl<'de> de::Visitor<'de> for Visitor {
            type Value = Buffered;

            fn expecting(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
                formatter.write_str("any value")
            }

            fn visit_bool<E: de::Error>(self, v: bool) -> Result<Buffered, E> {
                Ok(Buffered::Bool(v))
            }

            fn visit_i64<E: de::Error>(self, v: i64) -> Result<Buffered, E> {
                Ok(Buffered::I64(v))
            }

            fn visit_u64<E: de::Error>(self, v: u64) -> Result<Buffered, E> {
                Ok(Buffered::U64(v))
            }

            fn visit_f64<E: de::Error>(self, v: f64) -> Result<Buffered, E> {
                Ok(Buffered::F64(v))
            }

            fn visit_str<E: de::Error>(self, v: &str) -> Result<Buffered, E> {
                Ok(Buffered::String(v.to_owned()))
            }

            fn visit_string<E: de::Error>(self, v: String) -> Result<Buffered, E> {
                Ok(Buffered::String(v))
            }

            fn visit_unit<E: de::Error>(self) -> Result<Buffered, E> {
                Ok(Buffered::Unit)
            }

            fn visit_none<E: de::Error>(self) -> Result<Buffered, E> {
                Ok(Buffered::Unit)
            }

            fn visit_some<D: Deserializer<'de>>(self, d: D) -> Result<Buffered, D::Error> {
                Buffered::deserialize(d)
            }

            fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Buffered, A::Error> {
                let mut items = Vec::with_capacity(seq.size_hint().unwrap_or(0));
                while let Some(item) = seq.next_element()? {
                    items.push(item);
                }
                Ok(Buffered::Seq(items))
            }

            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Buffered, A::Error> {
                let mut entries = Vec::with_capacity(map.size_hint().unwrap_or(0));
                while let Some(entry) = map.next_entry()? {
                    entries.push(entry);
                }
                Ok(Buffered::Map(entries))
            }
        }

        deserializer.deserialize_any(Visitor)
    }
}

/// Reads a [`Buffered`] value as another type, with errors of type `E`.
pub(super) struct BufferedDeserializer<E> {
    value: Buffered,
    error: PhantomData<E>,
}

impl<'de, E: de::Error> IntoDeserializer<'de, E> for Buffered {
    type Deserializer = BufferedDeserializer<E>;

    fn into_deserializer(self) -> Self::Deserializer {
        BufferedDeserializer {
            value: self,
            error: PhantomData,
        }
    }
}

impl<'de, E: de::Error> Deserializer<'de> for BufferedDeserializer<E> {
    type Error = E;

    fn deserialize_any<V: de::Visitor<'de>>(self, visitor: V) -> Result<V::Value, E> {
        match self.value {
            Buffered::Unit => visitor.visit_unit(),
            Buffered::Bool(v) => visitor.visit_bool(v),
            Buffered::U64(v) => visitor.visit_u64(v),
            Buffered::I64(v) => visitor.visit_i64(v),
            Buffered::F64(v) => visitor.visit_f64(v),
            Buffered::String(v) => visitor.visit_string(v),
            Buffered::Seq(items) => {
                let mut seq = SeqDeserializer::new(items.into_iter());
                let value = visitor.visit_seq(&mut seq)?;
                seq.end()?;
                Ok(value)
            }
            Buffered::Map(entries) => {
                let mut map = MapDeserializer::new(entries.into_iter());
                let value = visitor.visit_map(&mut map)?;
                map.end()?;
                Ok(value)
            }
        }
    }

    fn deserialize_option<V: de::Visitor<'de>>(self, visitor: V) -> Result<V::Value, E> {
        match self.value {
            Buffered::Unit => visitor.visit_none(),
            _ => visitor.visit_some(self),
        }
    }

    fn deserialize_newtype_struct<V: de::Visitor<'de>>(
        self,
        _name: &'static str,
        visitor: V,
    ) -> Result<V::Value, E> {
        visitor.visit_newtype_struct(self)
    }

    /// A variant without a value, written as its name: `any` gives a string, which an enum does
    /// not take.
    fn deserialize_enum<V: de::Visitor<'de>>(
        self,
        name: &'static str,
        variants: &'static [&'static str],
        visitor: V,
    ) -> Result<V::Value, E> {
        match self.value {
            Buffered::String(s) => {
                let s: de::value::StringDeserializer<E> = s.into_deserializer();
                s.deserialize_enum(name, variants, visitor)
            }
            _ => self.deserialize_any(visitor),
        }
    }

    serde::forward_to_deserialize_any! {
        bool i8 i16 i32 i64 i128 u8 u16 u32 u64 u128 f32 f64 char str string bytes byte_buf
        unit unit_struct seq tuple tuple_struct map struct identifier ignored_any
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read_again<T: de::DeserializeOwned>(yaml: &str) -> Result<T, serde_yaml::Error> {
        let buffered: Buffered = serde_yaml::from_str(yaml).unwrap();
        T::deserialize(buffered.into_deserializer())
    }

    #[test]
    fn reads_again_as_the_type_asked_for() {
        #[derive(Debug, PartialEq, serde::Deserialize)]
        struct S {
            a: u8,
            b: Option<f32>,
            c: Vec<String>,
            d: Option<bool>,
        }
        let s: S = read_again("a: 1\nb: 1.5\nc: [x, y]\nd: ~\n").unwrap();
        assert_eq!(
            s,
            S {
                a: 1,
                b: Some(1.5),
                c: vec!["x".into(), "y".into()],
                d: None,
            }
        );
    }

    #[test]
    fn keeps_a_key_written_twice() {
        #[derive(Debug, serde::Deserialize)]
        #[allow(dead_code)]
        struct S {
            a: u8,
        }
        let error = read_again::<S>("a: 1\na: 2\n").unwrap_err().to_string();
        assert!(error.contains("duplicate field `a`"), "{error}");
    }

    #[test]
    fn keeps_numbers_json_cannot_hold() {
        let buffered: Buffered = serde_yaml::from_str(".nan").unwrap();
        assert!(matches!(buffered, Buffered::F64(v) if v.is_nan()));
    }
}
