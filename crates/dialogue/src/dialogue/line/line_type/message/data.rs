use serde::de::{self, DeserializeSeed, MapAccess, SeqAccess};
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use serde_json::{Map, Number, Value};
use std::fmt;
use std::sync::Arc;

/// The host's own data about a message (`options.data`): an object of whatever the host wants,
/// such as the voice to play. The dialogue neither reads nor evaluates it.
///
/// Cheap to clone: the object is shared.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MessageData(Arc<Map<String, Value>>);

impl MessageData {
    /// The value under `key`, `None` if there is none.
    pub fn get(&self, key: &str) -> Option<&Value> {
        self.0.get(key)
    }

    /// The whole object.
    pub fn as_map(&self) -> &Map<String, Value> {
        &self.0
    }
}

impl From<Map<String, Value>> for MessageData {
    fn from(map: Map<String, Value>) -> Self {
        Self(Arc::new(map))
    }
}

impl Serialize for MessageData {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        self.0.serialize(serializer)
    }
}

/// Written by hand, as `Value`'s own takes the last of the values of a key written twice, and
/// null for a number JSON has no room for (`.nan`): both are errors here.
impl<'de> Deserialize<'de> for MessageData {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct ObjectVisitor;

        impl<'de> de::Visitor<'de> for ObjectVisitor {
            type Value = MessageData;

            fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
                f.write_str("a map of the host's data")
            }

            fn visit_map<A: MapAccess<'de>>(self, map: A) -> Result<MessageData, A::Error> {
                read_map(map).map(MessageData::from)
            }
        }

        deserializer.deserialize_map(ObjectVisitor)
    }
}

fn read_map<'de, A: MapAccess<'de>>(mut map: A) -> Result<Map<String, Value>, A::Error> {
    let mut object = Map::new();
    while let Some(key) = map.next_key::<String>()? {
        if object.contains_key(&key) {
            return Err(de::Error::custom(format!("duplicate key '{key}' in data")));
        }
        let value = map.next_value_seed(JsonValue)?;
        object.insert(key, value);
    }
    Ok(object)
}

/// Reads any JSON value inside the data.
struct JsonValue;

impl<'de> DeserializeSeed<'de> for JsonValue {
    type Value = Value;

    fn deserialize<D: Deserializer<'de>>(self, deserializer: D) -> Result<Value, D::Error> {
        deserializer.deserialize_any(self)
    }
}

impl<'de> de::Visitor<'de> for JsonValue {
    type Value = Value;

    fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str("a value JSON has")
    }

    fn visit_unit<E: de::Error>(self) -> Result<Value, E> {
        Ok(Value::Null)
    }

    fn visit_none<E: de::Error>(self) -> Result<Value, E> {
        Ok(Value::Null)
    }

    fn visit_some<D: Deserializer<'de>>(self, deserializer: D) -> Result<Value, D::Error> {
        self.deserialize(deserializer)
    }

    fn visit_bool<E: de::Error>(self, v: bool) -> Result<Value, E> {
        Ok(v.into())
    }

    fn visit_i64<E: de::Error>(self, v: i64) -> Result<Value, E> {
        Ok(v.into())
    }

    fn visit_u64<E: de::Error>(self, v: u64) -> Result<Value, E> {
        Ok(v.into())
    }

    fn visit_f64<E: de::Error>(self, v: f64) -> Result<Value, E> {
        Number::from_f64(v)
            .map(Value::Number)
            .ok_or_else(|| E::custom(format!("data has {v}, which is not a number JSON has")))
    }

    fn visit_str<E: de::Error>(self, v: &str) -> Result<Value, E> {
        Ok(v.into())
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Value, A::Error> {
        let mut values = Vec::new();
        while let Some(value) = seq.next_element_seed(JsonValue)? {
            values.push(value);
        }
        Ok(Value::Array(values))
    }

    fn visit_map<A: MapAccess<'de>>(self, map: A) -> Result<Value, A::Error> {
        read_map(map).map(Value::Object)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn parse(yaml: &str) -> Result<MessageData, String> {
        serde_yaml::from_str(yaml).map_err(|error| error.to_string())
    }

    #[test]
    fn any_json_is_kept() {
        let yaml = "voice: intro_01\nvolume: 0.8\nlayer: -2\ntags: [a, { b: true }]\nnothing: null\nraw: ${x}\n";
        let data = parse(yaml).unwrap();
        assert_eq!(data.get("voice"), Some(&json!("intro_01")));
        assert_eq!(data.get("other"), None);
        assert_eq!(
            Value::Object(data.as_map().clone()),
            json!({
                "voice": "intro_01", "volume": 0.8, "layer": -2,
                "tags": ["a", { "b": true }], "nothing": null, "raw": "${x}"
            })
        );
        let written = serde_yaml::to_string(&data).unwrap();
        assert_eq!(parse(&written).unwrap(), data);
    }

    #[test]
    fn what_json_cannot_hold_is_an_error() {
        for (yaml, expected) in [
            ("voice", "a map of the host's data"),
            ("[a]", "a map of the host's data"),
            ("a: 1\na: 2", "duplicate key 'a'"),
            ("a: { b: 1, b: 2 }", "duplicate key 'b'"),
            ("a: .nan", "not a number JSON has"),
            ("a: [.inf]", "not a number JSON has"),
        ] {
            let error = parse(yaml).unwrap_err();
            assert!(error.contains(expected), "{yaml}: {error}");
        }
    }
}
