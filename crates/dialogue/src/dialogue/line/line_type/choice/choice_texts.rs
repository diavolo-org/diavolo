use super::super::ItemKey;
use crate::dialogue::texts::{Markup, Texts};

use indexmap::IndexMap;
use indexmap::map::{Iter, Keys, Values};
use serde::de::value::SeqAccessDeserializer;
use serde::ser::{SerializeMap, SerializeSeq};
use serde::{Deserialize, Serialize, de};
use std::fmt;

/// Item key → texts, in declaration order. Never empty.
///
/// In YAML it is written either as a sequence (keys become `"0"`, `"1"`, ...)
/// or as a map with explicit keys.
///
/// When serializing, keys that are exactly the sequence `"0"`, `"1"`, ... are
/// written back as a sequence, so a map written as `{"0": .., "1": ..}` is
/// normalized to the sequence form. Both forms mean the same thing.
#[derive(Debug, PartialEq, Clone)]
pub struct ChoiceTexts(IndexMap<ItemKey, Texts<Markup>>);

/// Returned when trying to build a [`ChoiceTexts`] with no choices.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EmptyChoiceTextsError;

impl fmt::Display for EmptyChoiceTextsError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("choice texts cannot be empty")
    }
}

impl std::error::Error for EmptyChoiceTextsError {}

impl ChoiceTexts {
    /// Builds choice texts from `(key, texts)` pairs. Fails if there are none.
    /// If a key appears more than once, the later texts replace the earlier ones.
    pub fn new(
        iter: impl IntoIterator<Item = (ItemKey, Texts<Markup>)>,
    ) -> Result<Self, EmptyChoiceTextsError> {
        Self::try_from(iter.into_iter().collect::<IndexMap<_, _>>())
    }

    /// Maps every texts entry, keeping keys and order (and therefore non-emptiness).
    pub fn try_map_texts<E>(
        &self,
        mut f: impl FnMut(&ItemKey, &Texts<Markup>) -> Result<Texts<Markup>, E>,
    ) -> Result<Self, E> {
        self.0
            .iter()
            .map(|(key, texts)| Ok((key.clone(), f(key, texts)?)))
            .collect::<Result<IndexMap<_, _>, E>>()
            .map(ChoiceTexts)
    }

    pub fn len(&self) -> usize {
        self.0.len()
    }

    /// Always `false`: a `ChoiceTexts` holds at least one choice.
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn get<Q>(&self, key: &Q) -> Option<&Texts<Markup>>
    where
        Q: ?Sized + std::hash::Hash + indexmap::Equivalent<ItemKey>,
    {
        self.0.get(key)
    }

    pub fn contains_key<Q>(&self, key: &Q) -> bool
    where
        Q: ?Sized + std::hash::Hash + indexmap::Equivalent<ItemKey>,
    {
        self.0.contains_key(key)
    }

    pub fn keys(&self) -> Keys<'_, ItemKey, Texts<Markup>> {
        self.0.keys()
    }

    pub fn values(&self) -> Values<'_, ItemKey, Texts<Markup>> {
        self.0.values()
    }

    pub fn iter(&self) -> Iter<'_, ItemKey, Texts<Markup>> {
        self.0.iter()
    }

    /// Whether the keys are exactly `"0"`, `"1"`, ... in order.
    fn is_seq(&self) -> bool {
        self.keys()
            .enumerate()
            .all(|(i, key)| is_canonical_index(key.as_str(), i))
    }
}

/// `true` if `s` is the canonical decimal form of `i` (no sign, no leading zeros).
fn is_canonical_index(s: &str, i: usize) -> bool {
    let canonical = s == "0" || !s.starts_with('0');
    canonical && s.bytes().all(|b| b.is_ascii_digit()) && s.parse::<usize>() == Ok(i)
}

impl TryFrom<IndexMap<ItemKey, Texts<Markup>>> for ChoiceTexts {
    type Error = EmptyChoiceTextsError;

    fn try_from(inner: IndexMap<ItemKey, Texts<Markup>>) -> Result<Self, Self::Error> {
        if inner.is_empty() {
            Err(EmptyChoiceTextsError)
        } else {
            Ok(ChoiceTexts(inner))
        }
    }
}

impl<'a> IntoIterator for &'a ChoiceTexts {
    type Item = (&'a ItemKey, &'a Texts<Markup>);
    type IntoIter = Iter<'a, ItemKey, Texts<Markup>>;

    fn into_iter(self) -> Self::IntoIter {
        self.iter()
    }
}

impl Serialize for ChoiceTexts {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: serde::Serializer,
    {
        if self.is_seq() {
            let mut seq = serializer.serialize_seq(Some(self.len()))?;
            for texts in self.values() {
                seq.serialize_element(texts)?;
            }
            seq.end()
        } else {
            let mut map = serializer.serialize_map(Some(self.len()))?;
            for (key, texts) in self {
                map.serialize_entry(key, texts)?;
            }
            map.end()
        }
    }
}

impl<'de> Deserialize<'de> for ChoiceTexts {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        struct Visitor;
        impl<'de> de::Visitor<'de> for Visitor {
            type Value = ChoiceTexts;

            fn expecting(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
                formatter.write_str("a non-empty map or sequence of choice texts")
            }

            fn visit_seq<A>(self, seq: A) -> Result<Self::Value, A::Error>
            where
                A: de::SeqAccess<'de>,
            {
                let inner = Vec::<Texts<Markup>>::deserialize(SeqAccessDeserializer::new(seq))?
                    .into_iter()
                    .enumerate()
                    .map(|(i, texts)| (ItemKey::from_index(i), texts))
                    .collect::<IndexMap<_, _>>();
                ChoiceTexts::try_from(inner).map_err(de::Error::custom)
            }

            fn visit_map<A>(self, mut map: A) -> Result<Self::Value, A::Error>
            where
                A: de::MapAccess<'de>,
            {
                let mut inner = IndexMap::with_capacity(map.size_hint().unwrap_or(0));
                // A key is read as any YAML scalar's text, as a JSON object's key is a string
                // whatever it looks like: `0: a` is the key `"0"`.
                while let Some(key) = map.next_key::<String>()? {
                    let key = ItemKey::try_from(key).map_err(de::Error::custom)?;
                    if inner.contains_key(&key) {
                        return Err(de::Error::custom(format!("duplicate item key: {key}")));
                    }
                    let texts = map.next_value::<Texts<Markup>>()?;
                    inner.insert(key, texts);
                }
                ChoiceTexts::try_from(inner).map_err(de::Error::custom)
            }
        }

        deserializer.deserialize_any(Visitor)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn roundtrip(raw: &str) -> String {
        let deserialized: ChoiceTexts = serde_yaml::from_str(raw).unwrap();
        serde_yaml::to_string(&deserialized).unwrap()
    }

    #[test]
    fn serde_choice_texts_map() {
        let raw = r#"
foo:
  en: Foo
bar:
  en: Bar
"#
        .trim_start();
        assert_eq!(raw, roundtrip(raw));
    }

    #[test]
    fn serde_choice_texts_seq() {
        let raw = r#"
- en: Foo
- en: Bar
"#
        .trim_start();
        assert_eq!(raw, roundtrip(raw));
    }

    #[test]
    fn serde_choice_texts_index_keyed_map_is_written_as_seq() {
        let raw = r#"
'0':
  en: Foo
'1':
  en: Bar
"#
        .trim_start();
        let expected = r#"
- en: Foo
- en: Bar
"#
        .trim_start();
        assert_eq!(expected, roundtrip(raw));
    }

    #[test]
    fn deserialize_choice_texts_rejects_non_canonical_index_keys() {
        for raw in ["'00': Foo\n", "'+1': Foo\n", "'01': Foo\n"] {
            let error = serde_yaml::from_str::<ChoiceTexts>(raw).unwrap_err();
            assert!(
                error
                    .to_string()
                    .contains("is neither an identifier nor an index"),
                "{raw}: {error}"
            );
        }
    }

    #[test]
    fn deserialize_choice_texts_integer_keys() {
        let raw = r#"
0:
  en: Foo
1:
  en: Bar
"#;
        let choice_texts: ChoiceTexts = serde_yaml::from_str(raw).unwrap();
        assert!(choice_texts.contains_key("0"));
        assert!(choice_texts.contains_key("1"));
    }

    #[test]
    fn deserialize_choice_texts_empty_map_error() {
        let result: Result<ChoiceTexts, _> = serde_yaml::from_str("{}");
        assert!(result.is_err());
    }

    #[test]
    fn deserialize_choice_texts_empty_seq_error() {
        let result: Result<ChoiceTexts, _> = serde_yaml::from_str("[]");
        assert!(result.is_err());
    }

    #[test]
    fn deserialize_choice_texts_duplicate_key_error() {
        let raw = r#"
foo:
  en: Foo
foo:
  en: Bar
"#;
        let err = serde_yaml::from_str::<ChoiceTexts>(raw).unwrap_err();
        assert!(err.to_string().contains("duplicate"), "{err}");
    }

    #[test]
    fn new_rejects_empty() {
        assert_eq!(ChoiceTexts::new([]), Err(EmptyChoiceTextsError));
    }

    #[test]
    fn get_by_str() {
        let choice_texts: ChoiceTexts = serde_yaml::from_str("foo: Foo").unwrap();
        assert!(choice_texts.get("foo").is_some());
        assert!(choice_texts.get("bar").is_none());
    }
}
