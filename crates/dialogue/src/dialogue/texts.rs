mod lang_map;
mod lookup;
mod markup;
mod text;

pub use lang_map::{LangMap, LangMapError, LangTexts, LangTextsError, fallback_language};
pub use lookup::{lookup, lookup_ranges};
pub use markup::{Markup, MarkupNode, ParseMarkupError};
pub use text::{LiteralText, ParseTextError, TemplateText, Text};

use language_tags::LanguageTag;
use serde::de::{self, value::MapAccessDeserializer};
use serde::{Deserialize, Serialize};
use std::fmt::Display;
use std::marker::PhantomData;
use std::str::FromStr;

/// What is shown where a text is expected: one text for every language, or a text per language.
/// A text is a [`Text`], or a [`Markup`] where it may have tags.
#[derive(Debug, PartialEq, Clone, Serialize)]
#[serde(untagged)]
pub enum Texts<T = Text> {
    /// One text, shown whatever the language (`message: Hello`).
    Universal(T),
    // allow-non-english: shows a multilingual text
    /// A text per language (`message: {en: Hello, ja: こんにちは}`).
    Multilingual(LangMap<T>),
}

/// Written by hand rather than with `#[serde(untagged)]`, which drops why each variant failed
/// and reports only that none matched: one bad language tag would hide which one it was.
/// A string is one text; a map is read as [`LangTexts`], and its error is passed on as is.
impl<'de, T> Deserialize<'de> for Texts<T>
where
    T: Deserialize<'de> + FromStr<Err: Display>,
{
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        struct Visitor<T>(PhantomData<T>);

        impl<'de, T> de::Visitor<'de> for Visitor<T>
        where
            T: Deserialize<'de> + FromStr<Err: Display>,
        {
            type Value = Texts<T>;

            fn expecting(&self, formatter: &mut std::fmt::Formatter) -> std::fmt::Result {
                formatter.write_str("a text, or a map of language tags to texts")
            }

            fn visit_str<E: de::Error>(self, v: &str) -> Result<Self::Value, E> {
                v.parse().map(Texts::Universal).map_err(E::custom)
            }

            fn visit_map<A>(self, map: A) -> Result<Self::Value, A::Error>
            where
                A: de::MapAccess<'de>,
            {
                LangMap::deserialize(MapAccessDeserializer::new(map)).map(Texts::Multilingual)
            }
        }

        deserializer.deserialize_any(Visitor(PhantomData))
    }
}

impl From<Text> for Texts {
    fn from(text: Text) -> Self {
        Texts::Universal(text)
    }
}

impl From<Markup> for Texts<Markup> {
    fn from(markup: Markup) -> Self {
        Texts::Universal(markup)
    }
}

impl<T> From<LangMap<T>> for Texts<T> {
    fn from(lang_texts: LangMap<T>) -> Self {
        Texts::Multilingual(lang_texts)
    }
}

impl<T> Texts<T> {
    /// The text to show for `lang`. There always is one:
    ///
    /// - [`Universal`](Texts::Universal): its text, whatever `lang` is.
    /// - [`Multilingual`](Texts::Multilingual): the text [`LangMap::get_or_fallback`] gives: the
    ///   one found for `lang` (`en-US` finds `en`, `iw` finds `he`); failing that, the English
    ///   one, and without English the text of the language first in tag order, so a missing
    ///   translation shows another language rather than nothing.
    pub fn get(&self, lang: &LanguageTag) -> &T {
        match self {
            Texts::Universal(text) => text,
            Texts::Multilingual(lang_texts) => lang_texts.get_or_fallback(lang),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn texts(yaml: &str) -> Result<Texts, serde_yaml::Error> {
        serde_yaml::from_str(yaml)
    }

    fn tag(s: &str) -> LanguageTag {
        LanguageTag::parse(s).unwrap()
    }

    fn literal(s: &str) -> Text {
        Text::literal(s).unwrap()
    }

    #[test]
    #[expect(clippy::non_ascii_literal, reason = "multilingual texts")]
    fn deserialize() {
        assert_eq!(texts("hi").unwrap(), literal("hi").into());
        let Texts::Multilingual(lang_texts) = texts("en: hi\nja: やあ\n").unwrap() else {
            panic!("expected a map of texts");
        };
        assert_eq!(lang_texts.get(&tag("ja")), Some(&literal("やあ")));
    }

    #[test]
    fn a_single_language_map_is_not_universal() {
        assert!(matches!(texts("en: hi\n").unwrap(), Texts::Multilingual(_)));
    }

    #[test]
    #[expect(clippy::non_ascii_literal, reason = "multilingual texts")]
    fn round_trips() {
        for yaml in ["hi\n", "en-US: hi\nja: やあ\n"] {
            let read = texts(yaml).unwrap();
            let written = serde_yaml::to_string(&read).unwrap();
            assert_eq!(written, yaml);
            assert_eq!(texts(&written).unwrap(), read);
        }
    }

    #[test]
    fn universal_is_got_for_any_language() {
        let texts = texts("hi").unwrap();
        for lang in ["en", "ja", "zh-Hant-TW"] {
            assert_eq!(texts.get(&tag(lang)), &literal("hi"), "{lang}");
        }
    }

    #[test]
    #[expect(clippy::non_ascii_literal, reason = "multilingual texts")]
    fn multilingual_falls_back_to_less_specific_tags() {
        let texts = texts("en: hi\nzh-Hant: 嗨\n").unwrap();
        assert_eq!(texts.get(&tag("en-US")), &literal("hi"));
        assert_eq!(texts.get(&tag("zh-Hant-TW")), &literal("嗨"));
    }

    #[test]
    #[expect(clippy::non_ascii_literal, reason = "multilingual texts")]
    fn multilingual_falls_back_to_english_then_to_the_first_language() {
        // English, though `de` is first in tag order.
        let multilingual = texts("de: hallo\nja: やあ\nen: hi\n").unwrap();
        assert_eq!(multilingual.get(&tag("fr")), &literal("hi"));
        // No English: the first in tag order, though written last.
        let multilingual = texts("ja: やあ\nde: hallo\n").unwrap();
        assert_eq!(multilingual.get(&tag("fr")), &literal("hallo"));
        // `en-US` is not found from `en` by lookup, but is English, so it is the fallback.
        let texts = Texts::from(
            LangTexts::new([(tag("ja"), literal("やあ")), (tag("en-US"), literal("hi"))]).unwrap(),
        );
        assert_eq!(texts.get(&tag("en")), &literal("hi"));
    }

    #[test]
    fn errors_say_why() {
        for (yaml, expected) in [
            (
                "[a, b]",
                "expected a text, or a map of language tags to texts",
            ),
            ("1", "expected a text, or a map of language tags to texts"),
            (
                "not a lang!!: hi\n",
                "a subtag may be eight characters in length at maximum",
            ),
            ("en: [a]\n", "expected a string"),
            ("a`b", "must be written as"),
            ("en: a`b\n", "must be written as"),
        ] {
            let error = texts(yaml).unwrap_err().to_string();
            assert!(error.contains(expected), "{yaml:?}: {error}");
        }
    }
}
