use super::lookup::lookup;
use super::text::Text;

use language_tags::LanguageTag;
use serde::de::{self, Deserializer, MapAccess};
use serde::ser::{SerializeMap, Serializer};
use serde::{Deserialize, Serialize};
use std::fmt;
use std::marker::PhantomData;
use std::sync::LazyLock;

/// Values keyed by BCP 47 language tag: a dialogue's texts ([`LangTexts`]), or anything else
/// given per language, such as an actor's name, so that every one follows the same rules.
///
/// Its tags are canonical (RFC 5646 §4.5: `iw` is kept as `he`, `en-us` as `en-US`), so two
/// spellings of one language are one key. Each language appears once, there is at least one,
/// and they are kept sorted by tag: iterating, and so evaluating every text, always goes in the
/// same order, serializing writes what was read in that order, and the value used when no
/// language fits ([`LangMap::get_or_fallback`]) does not depend on the order they were written in.
#[derive(Debug, PartialEq, Clone)]
pub struct LangMap<T>(Vec<(LanguageTag, T)>);

/// The language a value is shown in when there is none for the language asked for: English
/// (`en`), the one a reader is most likely to read. See [`LangMap::get_or_fallback`].
pub fn fallback_language() -> &'static LanguageTag {
    static FALLBACK: LazyLock<LanguageTag> =
        LazyLock::new(|| LanguageTag::parse("en").expect("`en` is a language tag"));
    &FALLBACK
}

/// Texts keyed by language tag: a [`LangMap`] of [`Text`]s.
pub type LangTexts = LangMap<Text>;

/// Why a [`LangMap`] could not be made.
#[derive(Debug, PartialEq, Clone)]
pub enum LangMapError {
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

/// Why a [`LangTexts`] could not be made.
pub type LangTextsError = LangMapError;

impl fmt::Display for LangMapError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            LangMapError::Empty => f.write_str("at least one language must be given"),
            LangMapError::NotCanonicalizable { tag, reason } => {
                write!(f, "language tag `{tag}` cannot be canonicalized: {reason}")
            }
            LangMapError::Duplicate {
                first,
                second,
                canonical,
            } if first == second => write!(f, "language `{canonical}` is given twice"),
            LangMapError::Duplicate {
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

impl std::error::Error for LangMapError {}

impl<T> LangMap<T> {
    /// Makes a map from `(tag, value)` pairs, canonicalizing each tag. Fails if there are
    /// none, if a tag cannot be canonicalized, or if two tags name the same language.
    pub fn new(values: impl IntoIterator<Item = (LanguageTag, T)>) -> Result<Self, LangMapError> {
        let mut entries: Vec<(LanguageTag, T, LanguageTag)> = Vec::new();
        for (written, value) in values {
            let canonical =
                written
                    .canonicalize()
                    .map_err(|e| LangMapError::NotCanonicalizable {
                        tag: written.to_string(),
                        reason: e.to_string(),
                    })?;
            if let Some((_, _, first)) = entries.iter().find(|(tag, _, _)| *tag == canonical) {
                return Err(LangMapError::Duplicate {
                    first: first.to_string(),
                    second: written.to_string(),
                    canonical: canonical.to_string(),
                });
            }
            entries.push((canonical, value, written));
        }
        if entries.is_empty() {
            return Err(LangMapError::Empty);
        }
        entries.sort_by(|a, b| a.0.as_str().cmp(b.0.as_str()));
        Ok(LangMap(
            entries
                .into_iter()
                .map(|(tag, value, _)| (tag, value))
                .collect(),
        ))
    }

    /// The value for `lang`, found as RFC 4647 Lookup does ([`lookup`]): `lang` is
    /// canonicalized, so `iw` finds `he`, and a less specific tag is tried when there is no
    /// value for it, so `en-US` finds `en`. Never the other way: `en` does not find `en-US`.
    pub fn get(&self, lang: &LanguageTag) -> Option<&T> {
        lookup(self.iter(), lang)
    }

    /// The value to show for `lang`: the one [`LangMap::get`] finds; failing that, the one in
    /// the [fallback language](fallback_language) (English), so that a missing translation
    /// shows the language a reader is most likely to read rather than nothing. As
    /// [`LangMap::get_or_fallback_to`] with that language.
    ///
    /// A dialogue's texts and an actor's name are both shown this way.
    pub fn get_or_fallback(&self, lang: &LanguageTag) -> &T {
        self.get_or_fallback_to(lang, fallback_language())
    }

    /// The value for `lang` as [`LangMap::get`] finds it; failing that, the one for `fallback`
    /// (found the same way, so `en` falls back to `en` but not to `en-US`), then the first in
    /// tag order of `fallback`'s language with any region or script (`en-US` for `en`), and
    /// last the value of the language first in tag order.
    pub fn get_or_fallback_to(&self, lang: &LanguageTag, fallback: &LanguageTag) -> &T {
        self.get(lang)
            .or_else(|| self.get(fallback))
            .or_else(|| {
                self.iter()
                    .find(|(tag, _)| {
                        tag.primary_language()
                            .eq_ignore_ascii_case(fallback.primary_language())
                    })
                    .map(|(_, value)| value)
            })
            .unwrap_or_else(|| self.first().1)
    }

    /// The language first in tag order, and its value: there is always one.
    pub fn first(&self) -> (&LanguageTag, &T) {
        let (tag, value) = &self.0[0];
        (tag, value)
    }

    /// A map of the same languages, each with `f` of its value: for evaluated texts, say.
    /// Fails with the first error `f` gives, in tag order.
    pub fn try_map<U, E>(
        &self,
        mut f: impl FnMut(&LanguageTag, &T) -> Result<U, E>,
    ) -> Result<LangMap<U>, E> {
        self.iter()
            .map(|(tag, value)| Ok((tag.clone(), f(tag, value)?)))
            .collect::<Result<_, E>>()
            .map(LangMap)
    }

    /// Every language and its value, sorted by tag.
    pub fn iter(&self) -> impl Iterator<Item = (&LanguageTag, &T)> + Clone {
        self.0.iter().map(|(tag, value)| (tag, value))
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

impl<T: Serialize> Serialize for LangMap<T> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut map = serializer.serialize_map(Some(self.0.len()))?;
        for (tag, value) in &self.0 {
            map.serialize_entry(tag.as_str(), value)?;
        }
        map.end()
    }
}

/// Reads a map of language tags to values. Its keys are read in the order written, so a
/// language written twice is an error ([`LangMapError::Duplicate`]) rather than one value
/// silently replacing the other.
impl<'de, T: Deserialize<'de>> Deserialize<'de> for LangMap<T> {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct Visitor<T>(PhantomData<T>);

        impl<'de, T: Deserialize<'de>> de::Visitor<'de> for Visitor<T> {
            type Value = LangMap<T>;

            fn expecting(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
                formatter.write_str("a map of language tags to values")
            }

            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
                let mut entries = Vec::with_capacity(map.size_hint().unwrap_or(0));
                while let Some(key) = map.next_key::<String>()? {
                    let tag = LanguageTag::parse(&key).map_err(|e| {
                        de::Error::custom(format_args!("language tag `{key}`: {e}"))
                    })?;
                    entries.push((tag, map.next_value::<T>()?));
                }
                LangMap::new(entries).map_err(de::Error::custom)
            }
        }

        deserializer.deserialize_map(Visitor(PhantomData))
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
    #[expect(clippy::non_ascii_literal, reason = "multilingual texts")]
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
    #[expect(clippy::non_ascii_literal, reason = "multilingual texts")]
    fn get_canonicalizes_the_tag() {
        let texts = lang_texts("he: שלום\n").unwrap();
        let shalom = Some(&Text::literal("שלום").unwrap());
        assert_eq!(texts.get(&tag("iw")), shalom);
        assert_eq!(texts.get(&tag("he")), shalom);
        assert_eq!(texts.get(&tag("iw-IL")), shalom);
        assert_eq!(texts.get(&tag("en")), None);
    }

    #[test]
    #[expect(clippy::non_ascii_literal, reason = "multilingual texts")]
    fn first_is_first_in_tag_order() {
        let texts = lang_texts("ja: やあ\nen: hi\n").unwrap();
        let (tag, text) = texts.first();
        assert_eq!(tag.as_str(), "en");
        assert_eq!(text, &Text::literal("hi").unwrap());
    }

    #[test]
    #[expect(clippy::non_ascii_literal, reason = "multilingual texts")]
    fn get_or_fallback_falls_back_to_english() {
        let texts =
            LangMap::new([(tag("de"), "Hallo"), (tag("en"), "Hi"), (tag("ja"), "やあ")]).unwrap();
        assert_eq!(*texts.get_or_fallback(&tag("ja-JP")), "やあ");
        assert_eq!(*texts.get_or_fallback(&tag("en-US")), "Hi");
        // `de` is first in tag order, but English is shown.
        assert_eq!(*texts.get_or_fallback(&tag("ko")), "Hi");
        assert_eq!(fallback_language().as_str(), "en");
    }

    #[test]
    #[expect(clippy::non_ascii_literal, reason = "multilingual texts")]
    fn try_map_keeps_the_languages() {
        let texts = LangMap::new([(tag("ja"), "やあ"), (tag("en"), "hi")]).unwrap();
        let lengths = texts
            .try_map(|_, text| Ok::<_, ()>(text.chars().count()))
            .unwrap();
        let read: Vec<_> = lengths.iter().map(|(tag, n)| (tag.as_str(), *n)).collect();
        assert_eq!(read, [("en", 2), ("ja", 2)]);
        assert_eq!(
            texts.try_map(|tag, _| Err::<(), _>(tag.clone())),
            Err(tag("en"))
        );
    }

    #[test]
    #[expect(clippy::non_ascii_literal, reason = "multilingual texts")]
    fn get_or_fallback_tries_the_fallback_language_before_the_first() {
        let en = tag("en");
        let names = LangMap::new([
            (tag("de"), "Führer"),
            (tag("en"), "Guide"),
            (tag("ja"), "ガイド"),
        ])
        .unwrap();
        assert_eq!(*names.get_or_fallback_to(&tag("ja-JP"), &en), "ガイド");
        assert_eq!(*names.get_or_fallback_to(&tag("ko"), &en), "Guide");

        // Only a regional English: still English rather than the first by tag.
        let names = LangMap::new([(tag("de"), "Führer"), (tag("en-GB"), "Guide")]).unwrap();
        assert_eq!(*names.get_or_fallback_to(&tag("ko"), &en), "Guide");

        // No English at all: the first by tag.
        let names = LangMap::new([(tag("ja"), "ガイド"), (tag("de"), "Führer")]).unwrap();
        assert_eq!(*names.get_or_fallback_to(&tag("ko"), &en), "Führer");
    }

    #[test]
    #[expect(clippy::non_ascii_literal, reason = "multilingual texts")]
    fn values_of_any_type_are_read_and_written() {
        let names: LangMap<String> = serde_yaml::from_str("ja: ガイド\nen-us: Guide\n").unwrap();
        let read: Vec<_> = names
            .iter()
            .map(|(tag, name)| (tag.as_str(), name.as_str()))
            .collect();
        assert_eq!(read, [("en-US", "Guide"), ("ja", "ガイド")]);
        assert_eq!(
            serde_yaml::to_string(&names).unwrap(),
            "en-US: Guide\nja: ガイド\n"
        );
        assert!(serde_yaml::from_str::<LangMap<u8>>("en: hi\n").is_err());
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
            Err(LangMapError::Duplicate { .. })
        ));
        assert_eq!(LangTexts::new([]), Err(LangMapError::Empty));
    }
}
