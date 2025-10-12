use std::ops::{Deref, DerefMut};

#[derive(Debug)]
pub struct Actors(Vec<Actor>);

impl Actors {
    /// Reads actors given by the host as a JSON array of actor definitions.
    pub(crate) fn from_json(value: &serde_json::Value) -> Result<Self, Box<dyn std::error::Error>> {
        let actors = value
            .as_array()
            .ok_or("Actors should be a JSON array of actor definitions")?
            .iter()
            .map(Actor::from_json)
            .collect::<Result<_, _>>()?;
        Ok(Actors(actors))
    }
}

impl FromIterator<Actor> for Actors {
    fn from_iter<I: IntoIterator<Item = Actor>>(iter: I) -> Self {
        Self(iter.into_iter().collect())
    }
}

impl Default for Actors {
    fn default() -> Self {
        Self(vec![Actor::system()])
    }
}

impl Deref for Actors {
    type Target = Vec<Actor>;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl DerefMut for Actors {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.0
    }
}

#[derive(Debug, PartialEq, Clone)]
pub struct Actor {
    pub(super) system: bool,
    pub(super) name: ActorName,
}

impl Actor {
    /// Reads an actor definition given by the host (a JSON object with a `name`).
    fn from_json(value: &serde_json::Value) -> Result<Self, Box<dyn std::error::Error>> {
        let map = value.as_object().ok_or("Actor should be a JSON object")?;

        let name = map
            .get("name")
            .and_then(|v| v.as_str())
            .ok_or("Actor must have a 'name' field of type string")?;

        Ok(Actor {
            system: false,
            name: ActorName::from(name),
        })
    }
}

impl Actor {
    pub fn system() -> Self {
        Self {
            system: true,
            name: ActorName::system(),
        }
    }

    pub fn view_actor(&self, lang: &LanguageTag) -> ViewActor<'_> {
        ViewActor {
            system: self.system,
            name: std::borrow::Cow::Borrowed(self.name.get(lang)),
        }
    }
}

use language_tags::LanguageTag;

#[derive(PartialEq, Clone)]
pub(crate) enum ActorName {
    /// One name, shown whatever the language.
    Universal(String),
    /// A name per language, never empty. The first is shown when no other fits.
    Multilingual(Vec<(LanguageTag, String)>),
}

impl std::fmt::Debug for ActorName {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ActorName::Universal(name) => write!(f, "{}", name),
            ActorName::Multilingual(lang_names) => {
                write!(f, "{{")?;
                for (lang, name) in lang_names {
                    write!(f, "{}: {}, ", lang.as_str(), name)?;
                }
                write!(f, "}}")
            }
        }
    }
}

impl ActorName {
    /// The name to show for `lang`, found as a text's is (`en-US` finds `en`); failing that,
    /// the first name.
    pub(crate) fn get(&self, lang: &LanguageTag) -> &str {
        match self {
            ActorName::Universal(name) => name,
            ActorName::Multilingual(lang_names) => {
                let entries = lang_names.iter().map(|(tag, name)| (tag, name.as_str()));
                dialogue::lookup(entries, lang).unwrap_or_else(|| {
                    lang_names
                        .first()
                        .map(|(_, name)| name.as_str())
                        .expect("an actor name has at least one language")
                })
            }
        }
    }
}

impl ActorName {
    /// The system's name. English is first, so it is shown in a language not listed here.
    pub(crate) fn system() -> Self {
        let system = [
            ("en", "System"),
            ("ja", "システム"),
            ("es", "Sistema"),
            ("fr", "Système"),
            ("de", "System"),
            ("zh-CN", "系统"),
            ("zh-TW", "系統"),
            ("ru", "Система"),
        ]
        .into_iter()
        .map(|(lang, name)| (lang.parse().unwrap(), name.to_string()))
        .collect();
        ActorName::Multilingual(system)
    }
}

impl From<&str> for ActorName {
    fn from(s: &str) -> Self {
        ActorName::Universal(s.into())
    }
}

#[derive(Debug, PartialEq, Clone)]
pub struct ViewActor<'a> {
    system: bool,
    name: std::borrow::Cow<'a, str>,
}

impl ViewActor<'_> {
    pub fn is_system(&self) -> bool {
        self.system
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn into_owned(self) -> ViewActor<'static> {
        ViewActor {
            system: self.system,
            name: std::borrow::Cow::Owned(self.name.into_owned()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tag(s: &str) -> LanguageTag {
        LanguageTag::parse(s).unwrap()
    }

    #[test]
    fn universal_name_is_shown_in_any_language() {
        let actor = Actor::from_json(&serde_json::json!({ "name": "Alice" })).unwrap();
        for lang in ["en", "ja", "fr-CA"] {
            assert_eq!(actor.view_actor(&tag(lang)).name(), "Alice", "{lang}");
        }
    }

    #[test]
    fn system_name_is_looked_up() {
        let system = Actor::system();
        assert_eq!(system.view_actor(&tag("ja")).name(), "システム");
        assert_eq!(system.view_actor(&tag("ja-JP")).name(), "システム");
        assert_eq!(system.view_actor(&tag("zh-TW")).name(), "系統");
    }

    #[test]
    fn system_name_falls_back_to_english() {
        let system = Actor::system();
        assert_eq!(system.view_actor(&tag("ko")).name(), "System");
        // `zh` alone matches neither `zh-CN` nor `zh-TW`.
        assert_eq!(system.view_actor(&tag("zh")).name(), "System");
    }
}
