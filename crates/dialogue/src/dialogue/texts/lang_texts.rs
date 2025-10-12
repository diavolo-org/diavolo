use super::lookup::lookup;
use super::text::Text;

use language_tags::LanguageTag;
use serde::de::{self, Deserializer, MapAccess};
use serde::ser::{SerializeMap, Serializer};
use serde::{Deserialize, Serialize};
use std::fmt;

/// Texts keyed by BCP 47 language tag.
///
/// Its tags are canonical (RFC 5646 §4.5: `iw` is kept as `he`, `en-us` as `en-US`), so two
/// spellings of one language are one key. Each language appears once, there is at least one,
/// and they are kept sorted by tag: iterating, and so evaluating every text, always goes in the
/// same order, and serializing writes what was read in that order.
#[derive(Debug, PartialEq, Clone)]
pub struct LangTexts(Vec<(LanguageTag, Text)>);

/// Why a [`LangTexts`] could not be made.
#[derive(Debug, PartialEq, Clone)]
pub enum LangTextsError {
    /// No language was given.
    Empty,
    /// The tag has no canonical form.
    NotCanonicalizable { tag: String, reason: String },
    /// Two tags name the same language once canonicalized.
    Duplicate {
        first: String,
        second: String,
        canonical: String,
    },
}

impl fmt::Display for LangTextsError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            LangTextsError::Empty => f.write_str("texts must have at least one language"),
            LangTextsError::NotCanonicalizable { tag, reason } => {
                write!(f, "language tag `{tag}` cannot be canonicalized: {reason}")
            }
            LangTextsError::Duplicate {
                first,
                second,
                canonical,
            } if first == second => write!(f, "language `{canonical}` is given twice"),
            LangTextsError::Duplicate {
                first,
                second,
                canonical,
            } => write!(
                f,
                "language tags `{first}` and `{second}` are both `{canonical}`: give it once"
            ),
        }
    }
}

impl std::error::Error for LangTextsError {}

impl LangTexts {
    /// Makes texts from `(tag, text)` pairs, canonicalizing each tag. Fails if there are none,
    /// if a tag cannot be canonicalized, or if two tags name the same language.
    pub fn new(
        texts: impl IntoIterator<Item = (LanguageTag, Text)>,
    ) -> Result<Self, LangTextsError> {
        let mut entries: Vec<(LanguageTag, Text, LanguageTag)> = Vec::new();
        for (written, text) in texts {
            let canonical =
                written
                    .canonicalize()
                    .map_err(|e| LangTextsError::NotCanonicalizable {
                        tag: written.to_string(),
                        reason: e.to_string(),
                    })?;
            if let Some((_, _, first)) = entries.iter().find(|(tag, _, _)| *tag == canonical) {
                return Err(LangTextsError::Duplicate {
                    first: first.to_string(),
                    second: written.to_string(),
                    canonical: canonical.to_string(),
                });
            }
            entries.push((canonical, text, written));
        }
        if entries.is_empty() {
            return Err(LangTextsError::Empty);
        }
        entries.sort_by(|a, b| a.0.as_str().cmp(b.0.as_str()));
        Ok(LangTexts(
            entries
                .into_iter()
                .map(|(tag, text, _)| (tag, text))
                .collect(),
        ))
    }

    /// The text for `lang`, found as RFC 4647 Lookup does ([`lookup`]): `lang` is
    /// canonicalized, so `iw` finds `he`, and a less specific tag is tried when there is no
    /// text for it, so `en-US` finds `en`. Never the other way: `en` does not find `en-US`.
    pub fn get(&self, lang: &LanguageTag) -> Option<&Text> {
        lookup(self.iter(), lang)
    }

    /// The language first in tag order, and its text: there is always one.
    pub fn first(&self) -> (&LanguageTag, &Text) {
        let (tag, text) = &self.0[0];
        (tag, text)
    }

    /// Every language and its text, sorted by tag.
    pub fn iter(&self) -> impl Iterator<Item = (&LanguageTag, &Text)> + Clone {
        self.0.iter().map(|(tag, text)| (tag, text))
    }

    /// How many languages there are: at least one.
    pub fn len(&self) -> usize {
        self.0.len()
    }

    /// Always `false`: there is at least one language.
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

impl Serialize for LangTexts {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut map = serializer.serialize_map(Some(self.0.len()))?;
        for (tag, text) in &self.0 {
            map.serialize_entry(tag.as_str(), text)?;
        }
        map.end()
    }
}

impl<'de> Deserialize<'de> for LangTexts {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct Visitor;

        impl<'de> de::Visitor<'de> for Visitor {
            type Value = LangTexts;

            fn expecting(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
                formatter.write_str("a map of language tags to texts")
            }

            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
                let mut entries = Vec::with_capacity(map.size_hint().unwrap_or(0));
                while let Some(key) = map.next_key::<String>()? {
                    let tag = LanguageTag::parse(&key).map_err(|e| {
                        de::Error::custom(format_args!("language tag `{key}`: {e}"))
                    })?;
                    entries.push((tag, map.next_value::<Text>()?));
                }
                LangTexts::new(entries).map_err(de::Error::custom)
            }
        }

        deserializer.deserialize_map(Visitor)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tag(s: &str) -> LanguageTag {
        LanguageTag::parse(s).unwrap()
    }

    fn lang_texts(yaml: &str) -> Result<LangTexts, serde_yaml::Error> {
        serde_yaml::from_str(yaml)
    }

    #[test]
    fn tags_are_canonical_and_sorted() {
        let texts = lang_texts("ja: やあ\niw: שלום\nen-us: hi\n").unwrap();
        let tags: Vec<_> = texts.iter().map(|(tag, _)| tag.as_str()).collect();
        assert_eq!(tags, ["en-US", "he", "ja"]);
        assert_eq!(
            serde_yaml::to_string(&texts).unwrap(),
            "en-US: hi\nhe: שלום\nja: やあ\n"
        );
    }

    #[test]
    fn get_canonicalizes_the_tag() {
        let texts = lang_texts("he: שלום\n").unwrap();
        let shalom = Some(&Text::literal("שלום").unwrap());
        assert_eq!(texts.get(&tag("iw")), shalom);
        assert_eq!(texts.get(&tag("he")), shalom);
        assert_eq!(texts.get(&tag("iw-IL")), shalom);
        assert_eq!(texts.get(&tag("en")), None);
    }

    #[test]
    fn first_is_first_in_tag_order() {
        let texts = lang_texts("ja: やあ\nen: hi\n").unwrap();
        let (tag, text) = texts.first();
        assert_eq!(tag.as_str(), "en");
        assert_eq!(text, &Text::literal("hi").unwrap());
    }

    #[test]
    fn round_trips() {
        let texts = lang_texts("iw: a\nen-us: b\n").unwrap();
        let yaml = serde_yaml::to_string(&texts).unwrap();
        assert_eq!(lang_texts(&yaml).unwrap(), texts);
    }

    #[test]
    fn errors_say_why() {
        for (yaml, expected) in [
            ("{}", "at least one language"),
            ("en-us: a\nen-US: b\n", "language `en-US` is given twice"),
            ("iw: a\nhe: b\n", "`iw` and `he` are both `he`"),
            ("not a lang!!: hi\n", "language tag `not a lang!!`"),
        ] {
            let error = lang_texts(yaml).unwrap_err().to_string();
            assert!(error.contains(expected), "{yaml:?}: {error}");
        }
    }

    #[test]
    fn new_rejects_duplicates() {
        let hi = Text::literal("hi").unwrap();
        assert!(matches!(
            LangTexts::new([(tag("en"), hi.clone()), (tag("EN"), hi)]),
            Err(LangTextsError::Duplicate { .. })
        ));
        assert_eq!(LangTexts::new([]), Err(LangTextsError::Empty));
    }
}
