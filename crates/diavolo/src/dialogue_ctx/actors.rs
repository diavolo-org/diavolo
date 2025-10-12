use dialogue::{ActorCount, HiddenChar, LangMap, LangMapError, Name, Owner, ParseNameError};
use language_tags::LanguageTag;
use serde::Deserialize;
use serde_json::error::Category;
use std::sync::Arc;

/// The actors the host gives a run of a dialogue, in the order of their actor IDs.
///
/// There is no actor of the engine's own: a message without an `owner` is spoken by no actor.
#[derive(Debug, Default)]
pub struct Actors(Vec<Actor>);

/// Why the actors the host gives cannot be read.
#[derive(Debug, thiserror::Error)]
pub enum ActorsError {
    /// Not valid JSON: a syntax error, the end of the input too soon, or something after the
    /// array.
    #[error("actors are not valid JSON: {0}")]
    InvalidJson(#[source] serde_json::Error),
    /// Valid JSON, but not an array.
    #[error("actors should be a JSON array of actor definitions: {0}")]
    NotAnArray(#[source] serde_json::Error),
    /// More actors than a dialogue can have (`actor.count` is at most 255).
    #[error("there are {count} actors, but a dialogue has at most {}", u8::MAX)]
    TooMany { count: usize },
    /// One actor cannot be read.
    #[error("actor {id}: {source}")]
    Actor {
        /// The actor ID: its index in the array.
        id: Owner,
        #[source]
        source: ActorError,
    },
}

/// Why one actor definition cannot be read.
#[derive(Debug, thiserror::Error)]
pub enum ActorError {
    /// Not an object of `name` and an optional `data`: a key is missing, unknown (a typo such
    /// as `nmae`), or of the wrong type.
    #[error("{0}")]
    Format(#[source] serde_json::Error),
    /// A name is blank or has whitespace around it, as a dialogue's names may not.
    #[error("{0}")]
    Name(#[source] ParseNameError),
    /// A name holds a character that cannot be seen: a control character, or one that shows as
    /// nothing, such as a bidirectional control that can make the text around it look other
    /// than it is. The characters are those a dialogue's texts may not hold as written
    /// ([`dialogue::find_hidden_in_name`]).
    #[error("name {name:?} holds {found}, which cannot be seen")]
    HiddenChar { name: String, found: HiddenChar },
    /// A key of a name per language is not a language tag.
    #[error("'{tag}' is not a language tag: {reason}")]
    NotALanguageTag { tag: String, reason: String },
    /// The languages of a name per language break the rules a dialogue's texts follow
    /// ([`LangMap`]): there is none, a tag has no canonical form, or two name the same
    /// language (`iw` and `he`).
    #[error("'name': {0}")]
    Languages(#[source] LangMapError),
}

impl Actors {
    /// Reads the actors the host gives: a JSON array of actor definitions, the first being
    /// actor 0. Each is an object with a `name` (a string, or names by language tag) and, if
    /// the host wants, its own `data` (any JSON), which the dialogue does not read.
    ///
    /// The JSON is read as written, not through [`serde_json::Value`], which keeps only the
    /// last of two equal keys: a language given twice in a name is an error. An error's line
    /// and column are where it is in `raw`.
    pub(crate) fn from_json_str(raw: &str) -> Result<Self, ActorsError> {
        let mut deserializer = serde_json::Deserializer::from_str(raw);
        let raw_actors: Vec<RawActor> = serde_path_to_error::deserialize(&mut deserializer)
            .map_err(|error| {
                if error.inner().classify() != Category::Data {
                    return ActorsError::InvalidJson(error.into_inner());
                }
                // A value of the wrong shape inside the array is one actor's, whose ID is its
                // index.
                let id = match error.path().iter().next() {
                    Some(serde_path_to_error::Segment::Seq { index }) => u8::try_from(*index).ok(),
                    _ => None,
                };
                match id {
                    Some(id) => ActorsError::Actor {
                        id: Owner::new(id),
                        source: ActorError::Format(error.into_inner()),
                    },
                    None => ActorsError::NotAnArray(error.into_inner()),
                }
            })?;
        deserializer.end().map_err(ActorsError::InvalidJson)?;
        if raw_actors.len() > usize::from(u8::MAX) {
            return Err(ActorsError::TooMany {
                count: raw_actors.len(),
            });
        }
        let actors = raw_actors
            .into_iter()
            .zip(0..=u8::MAX)
            .map(|(raw, id)| {
                let id = Owner::new(id);
                Actor::new(id, raw).map_err(|source| ActorsError::Actor { id, source })
            })
            .collect::<Result<_, _>>()?;
        Ok(Actors(actors))
    }

    /// How many actors there are, to compare with the dialogue's `actor.count`.
    pub fn count(&self) -> ActorCount {
        ActorCount::new(u8::try_from(self.0.len()).expect("at most u8::MAX actors are read"))
    }

    /// Whether there is no actor.
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// The actor `owner` names, `None` if there is no such actor.
    pub fn get(&self, owner: Owner) -> Option<&Actor> {
        self.0.get(usize::from(owner.get()))
    }

    /// Every actor, in the order of their actor IDs.
    pub fn iter(&self) -> std::slice::Iter<'_, Actor> {
        self.0.iter()
    }
}

impl<'a> IntoIterator for &'a Actors {
    type Item = &'a Actor;
    type IntoIter = std::slice::Iter<'a, Actor>;

    fn into_iter(self) -> Self::IntoIter {
        self.iter()
    }
}

/// An actor the host gives: its actor ID, which a message's `owner` names, its name, and the
/// host's own data about it. Cheap to clone: the name and the data are shared.
#[derive(Debug, PartialEq, Clone)]
pub struct Actor {
    id: Owner,
    name: ActorName,
    data: Option<Arc<serde_json::Value>>,
}

/// An actor definition as written, before its name is checked.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawActor {
    name: RawName,
    #[serde(default)]
    data: Option<serde_json::Value>,
}

/// A name as written: a string, or names by language tag in the order written, keeping a key
/// written twice so that [`LangMap::new`] rejects it.
enum RawName {
    Universal(String),
    Multilingual(Vec<(String, String)>),
}

/// Written by hand rather than with `#[serde(untagged)]`, which drops why each variant failed
/// (and, reading through a buffer, which `serde_path_to_error` cannot see into).
impl<'de> Deserialize<'de> for RawName {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct Visitor;

        impl<'de> serde::de::Visitor<'de> for Visitor {
            type Value = RawName;

            fn expecting(&self, formatter: &mut std::fmt::Formatter) -> std::fmt::Result {
                formatter.write_str("a name, or an object of names by language tag")
            }

            fn visit_str<E: serde::de::Error>(self, name: &str) -> Result<RawName, E> {
                Ok(RawName::Universal(name.to_owned()))
            }

            fn visit_string<E: serde::de::Error>(self, name: String) -> Result<RawName, E> {
                Ok(RawName::Universal(name))
            }

            fn visit_map<A: serde::de::MapAccess<'de>>(
                self,
                mut map: A,
            ) -> Result<RawName, A::Error> {
                let mut names = Vec::with_capacity(map.size_hint().unwrap_or(0));
                while let Some(entry) = map.next_entry::<String, String>()? {
                    names.push(entry);
                }
                Ok(RawName::Multilingual(names))
            }
        }

        deserializer.deserialize_any(Visitor)
    }
}

impl Actor {
    fn new(id: Owner, raw: RawActor) -> Result<Self, ActorError> {
        let RawActor { name, data } = raw;
        Ok(Actor {
            id,
            name: ActorName::new(name)?,
            data: data.map(Arc::new),
        })
    }

    /// The actor ID, which a message's `owner` names.
    pub fn id(&self) -> Owner {
        self.id
    }

    /// The name to show for `lang`. A name per language is found as a message's text is
    /// (`en-US` finds `en`); failing that it is the English one (`en`, or else English of any
    /// region such as `en-GB`), and without English the first by language tag.
    pub fn name(&self, lang: &LanguageTag) -> &str {
        self.name.get(lang)
    }

    /// The host's own data about the actor (`data`), e.g. a portrait to show. The dialogue's
    /// JavaScript reads it as `actors[id].data`.
    pub fn data(&self) -> Option<&serde_json::Value> {
        self.data.as_deref()
    }

    /// The actor as shown in `lang`.
    pub(crate) fn view_actor(&self, lang: &LanguageTag) -> ViewActor {
        ViewActor {
            id: self.id,
            name: self.name.get(lang).clone(),
            data: self.data.clone(),
        }
    }
}

#[derive(Debug, PartialEq, Clone)]
enum ActorName {
    /// One name, shown whatever the language.
    Universal(Arc<str>),
    /// A name per language, by the rules a message's texts follow ([`LangMap`]).
    Multilingual(LangMap<Arc<str>>),
}

impl ActorName {
    fn new(raw: RawName) -> Result<Self, ActorError> {
        match raw {
            RawName::Universal(name) => Ok(ActorName::Universal(check_name(name)?)),
            RawName::Multilingual(names) => {
                let names = names
                    .into_iter()
                    .map(|(written, name)| {
                        let tag = LanguageTag::parse(&written).map_err(|e| {
                            ActorError::NotALanguageTag {
                                tag: written.clone(),
                                reason: e.to_string(),
                            }
                        })?;
                        Ok((tag, check_name(name)?))
                    })
                    .collect::<Result<Vec<_>, ActorError>>()?;
                let names = LangMap::new(names).map_err(ActorError::Languages)?;
                Ok(ActorName::Multilingual(names))
            }
        }
    }

    /// The name for `lang`, as [`Actor::name`] says.
    fn get(&self, lang: &LanguageTag) -> &Arc<str> {
        match self {
            ActorName::Universal(name) => name,
            ActorName::Multilingual(names) => names.get_or_fallback(lang),
        }
    }
}

/// Checks a name as a dialogue's names are checked ([`Name`]), and that it holds no character
/// that cannot be seen.
fn check_name(name: String) -> Result<Arc<str>, ActorError> {
    let name = Name::try_from(name).map_err(ActorError::Name)?;
    if let Some(found) = dialogue::find_hidden_in_name(name.as_str()) {
        return Err(ActorError::HiddenChar {
            name: name.as_str().to_owned(),
            found,
        });
    }
    Ok(Arc::from(name.as_str()))
}

/// The speaker of a shown message: its actor ID, its name in the engine's language and the
/// host's data about it. Cheap to clone: the name and the data are shared with the [`Actor`].
#[derive(Debug, PartialEq, Clone)]
pub struct ViewActor {
    id: Owner,
    name: Arc<str>,
    data: Option<Arc<serde_json::Value>>,
}

impl ViewActor {
    /// The actor ID, which the message's `owner` names: to tell actors apart, e.g. to pick a
    /// portrait, even when they share a name.
    pub fn id(&self) -> Owner {
        self.id
    }

    /// The name, in the engine's language.
    pub fn name(&self) -> &str {
        &self.name
    }

    /// The host's own data about the actor (`data`), as [`Actor::data`].
    pub fn data(&self) -> Option<&serde_json::Value> {
        self.data.as_deref()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tag(s: &str) -> LanguageTag {
        LanguageTag::parse(s).unwrap()
    }

    fn actors(value: serde_json::Value) -> Actors {
        Actors::from_json_str(&value.to_string()).unwrap()
    }

    fn error(value: serde_json::Value) -> String {
        Actors::from_json_str(&value.to_string())
            .unwrap_err()
            .to_string()
    }

    #[test]
    fn actors_are_read_in_order_of_their_ids() {
        let actors = actors(serde_json::json!([{ "name": "Alice" }, { "name": "Bob" }]));
        assert_eq!(actors.count(), ActorCount::new(2));
        let read: Vec<_> = actors
            .iter()
            .map(|a| (a.id().get(), a.name(&tag("en")).to_owned()))
            .collect();
        assert_eq!(read, [(0, "Alice".into()), (1, "Bob".into())]);
    }

    #[test]
    fn no_actor_by_default() {
        assert_eq!(Actors::default().count(), ActorCount::new(0));
        assert!(Actors::default().is_empty());
    }

    #[test]
    fn universal_name_is_shown_in_any_language() {
        let actors = actors(serde_json::json!([{ "name": "Alice" }]));
        for lang in ["en", "ja", "fr-CA"] {
            assert_eq!(
                actors.get(Owner::new(0)).unwrap().name(&tag(lang)),
                "Alice",
                "{lang}"
            );
        }
    }

    #[test]
    #[expect(clippy::non_ascii_literal, reason = "names per language")]
    fn multilingual_name_is_looked_up_as_texts_are() {
        let actors = actors(serde_json::json!([
            { "name": { "ja": "ガイド", "en": "Guide", "zh-TW": "嚮導" } }
        ]));
        let guide = &actors.get(Owner::new(0)).unwrap();
        assert_eq!(guide.name(&tag("ja")), "ガイド");
        assert_eq!(guide.name(&tag("en-US")), "Guide");
        assert_eq!(guide.name(&tag("zh-TW")), "嚮導");
        // No name for the language: the English one.
        assert_eq!(guide.name(&tag("ko")), "Guide");
        assert_eq!(guide.name(&tag("zh")), "Guide");
    }

    #[test]
    #[expect(clippy::non_ascii_literal, reason = "names per language")]
    fn english_is_the_fallback_rather_than_the_first_by_tag() {
        let actors = actors(serde_json::json!([
            { "name": { "de": "Führer", "ja": "ガイド", "en": "Guide" } },
            { "name": { "de": "Führer", "en-GB": "Guide" } },
            { "name": { "ja": "ガイド", "de": "Führer" } }
        ]));
        let names: Vec<_> = actors.iter().map(|a| a.name(&tag("ko"))).collect();
        assert_eq!(names, ["Guide", "Guide", "Führer"]);
        let shown = actors.get(Owner::new(0)).unwrap().view_actor(&tag("fr"));
        assert_eq!(shown.name(), "Guide");
    }

    #[test]
    #[expect(clippy::non_ascii_literal, reason = "names per language")]
    fn host_data_is_kept_and_shared_with_the_view() {
        let actors = actors(serde_json::json!([
            { "name": "Alice" },
            { "name": { "en": "Guide", "ja": "ガイド" }, "data": { "portrait": "guide.png" } }
        ]));
        assert_eq!(actors.get(Owner::new(0)).unwrap().data(), None);
        let shown = actors.get(Owner::new(1)).unwrap().view_actor(&tag("ja"));
        assert_eq!(shown.id(), Owner::new(1));
        assert_eq!(shown.name(), "ガイド");
        assert_eq!(
            shown.data(),
            Some(&serde_json::json!({ "portrait": "guide.png" }))
        );
        // The view shares the actor's name and data rather than copying them.
        let ActorName::Multilingual(names) = &actors.get(Owner::new(1)).unwrap().name else {
            panic!("a name per language");
        };
        assert!(Arc::ptr_eq(names.get(&tag("ja")).unwrap(), &shown.name));
        assert!(Arc::ptr_eq(
            actors.get(Owner::new(1)).unwrap().data.as_ref().unwrap(),
            shown.data.as_ref().unwrap()
        ));
    }

    #[test]
    fn invalid_actors_are_rejected_with_their_id() {
        for (raw, expected) in [
            (
                "[\n  {\"name\": \"Alice\"},\n  {}\n]",
                "actor 1: missing field `name` at line 3 column 4",
            ),
            (
                r#"[{"name": "Alice", "nmae": "Bob"}]"#,
                "actor 0: unknown field `nmae`, expected `name` or `data` at line 1 column 25",
            ),
            (
                r#"[{"name": 1}]"#,
                "actor 0: invalid type: integer `1`, expected a name, or an object of names by \
                 language tag at line 1 column 11",
            ),
            (
                r#"[{"name": {"en": 1}}]"#,
                "actor 0: invalid type: integer `1`, expected a string at line 1 column 18",
            ),
            (
                r#"[{"name": {}}]"#,
                "actor 0: 'name': at least one language must be given",
            ),
            (
                r#"[{"name": {"en": "Guide", "en": "Guide 2"}}]"#,
                "actor 0: 'name': language `en` is given twice",
            ),
            (
                r#"[{"name": {"iw": "a", "he": "b"}}]"#,
                "actor 0: 'name': language tags `iw` and `he` are both `he`: give it once",
            ),
            (
                r#"[{"name": " "}]"#,
                "actor 0: name must not be empty or whitespace only",
            ),
            (
                r#"[{"name": {"en": "Guide "}}]"#,
                "actor 0: name \"Guide \" must not start or end with whitespace",
            ),
            (
                r#"[{"name": "Ali\u202Ece"}]"#,
                "actor 0: name \"Ali\\u{202e}ce\" holds U+202E (RIGHT-TO-LEFT OVERRIDE) at line 1, \
                 column 4, which cannot be seen",
            ),
            (
                r#"[{"name": "a\nb"}]"#,
                "actor 0: name \"a\\nb\" holds U+000A (a control character) at line 1, column 2, \
                 which cannot be seen",
            ),
        ] {
            let error = Actors::from_json_str(raw).unwrap_err().to_string();
            assert_eq!(error, expected, "{raw}");
        }
        assert!(
            error(serde_json::json!([{ "name": { "not a tag": "a" } }]))
                .starts_with("actor 0: 'not a tag' is not a language tag"),
        );
        // Not JSON at all, wherever the syntax error is.
        for raw in [
            "[",
            r#"[{"name": "Alice"}] x"#,
            r#"[{"name": "Alice",}]"#,
            "nope",
        ] {
            let error = Actors::from_json_str(raw).unwrap_err();
            assert!(
                matches!(error, ActorsError::InvalidJson(_)),
                "{raw}: {error}"
            );
        }
        // JSON, but not an array.
        for raw in [r#"{"name": "Alice"}"#, "null", "\"Alice\""] {
            let error = Actors::from_json_str(raw).unwrap_err();
            assert!(
                matches!(error, ActorsError::NotAnArray(_)),
                "{raw}: {error}"
            );
        }
    }

    #[test]
    fn errors_can_be_told_apart() {
        let error = Actors::from_json_str(r#"{"name": "Alice"}"#).unwrap_err();
        assert!(matches!(error, ActorsError::NotAnArray(_)), "{error}");

        let error = Actors::from_json_str(r#"[{"name": "Alice"}, {"name": ""}]"#).unwrap_err();
        assert!(
            matches!(
                error,
                ActorsError::Actor {
                    id,
                    source: ActorError::Name(ParseNameError::Blank),
                } if id == Owner::new(1)
            ),
            "{error}"
        );

        let many: Vec<_> = (0..256)
            .map(|i| serde_json::json!({ "name": i.to_string() }))
            .collect();
        let error = Actors::from_json_str(&serde_json::Value::Array(many).to_string()).unwrap_err();
        assert!(matches!(error, ActorsError::TooMany { count: 256 }));
        assert_eq!(
            error.to_string(),
            "there are 256 actors, but a dialogue has at most 255"
        );
    }
}
