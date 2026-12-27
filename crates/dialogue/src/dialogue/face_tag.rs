use super::de::strict;

use serde::{Deserialize, Serialize};
use std::fmt;
use std::str::FromStr;

/// Defines [`FaceTag`] from one list, so that its variants, names and `ALL` cannot differ.
macro_rules! face_tags {
    ($($(#[$doc:meta])* $variant:ident = $name:literal,)+) => {
        /// A facial expression a character's picture can show, by the names of Danbooru's tags.
        ///
        /// It is a vocabulary for hosts, which can parse a message's free-form
        /// [`emotion`](crate::MessageOptions::emotion) as one; a dialogue is not limited to
        /// these names. It is a selection from Danbooru's [face tags], mostly those that name a
        /// feeling or a kind of smile: most tags for a single part of the face, emoticons and
        /// memes are left out. Sexual expressions are included, last in the list; tags for
        /// sexual acts are not. Danbooru has no tag for a neutral face:
        /// [`Expressionless`](FaceTag::Expressionless) is a face that shows no emotion at all.
        ///
        /// Names are written as Danbooru writes them, in lowercase with `_` between words.
        ///
        /// [face tags]: https://danbooru.donmai.us/wiki_pages/tag_group:face_tags
        #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
        #[non_exhaustive]
        pub enum FaceTag {
            $($(#[$doc])* $variant,)+
        }

        impl FaceTag {
            /// Every tag, in the order they are declared.
            pub const ALL: &[FaceTag] = &[$(FaceTag::$variant),+];

            /// The name of the tag on Danbooru, such as `light_smile`.
            pub const fn as_str(self) -> &'static str {
                match self {
                    $(FaceTag::$variant => $name,)+
                }
            }
        }
    };
}

face_tags! {
    /// No emotion shows, for no apparent reason.
    Expressionless = "expressionless",
    Serious = "serious",

    Happy = "happy",
    Smile = "smile",
    LightSmile = "light_smile",
    /// A smile that shows the teeth.
    Grin = "grin",
    Laughing = "laughing",
    Excited = "excited",
    StifledLaugh = "stifled_laugh",
    /// A reluctant smile.
    ForcedSmile = "forced_smile",
    /// Very satisfied with oneself.
    Smug = "smug",
    /// A smug smile, curled up on one side only.
    Smirk = "smirk",
    /// A cocky, self-satisfied face, often for comedy.
    Doyagao = "doyagao",
    /// A malicious smile that does not show the teeth.
    EvilSmile = "evil_smile",
    /// A malicious smile that shows the teeth.
    EvilGrin = "evil_grin",
    CrazySmile = "crazy_smile",
    Confident = "confident",
    Determined = "determined",

    Angry = "angry",
    /// Far beyond angry.
    Furious = "furious",
    Annoyed = "annoyed",
    Frustrated = "frustrated",
    Scowl = "scowl",
    Frown = "frown",
    Pout = "pout",
    /// Silent and moody, out of anger or resentment.
    Sulking = "sulking",
    Disgust = "disgust",
    Disdain = "disdain",
    /// A blank stare, as if thinking "...what?".
    Unamused = "unamused",
    /// Eyes with a flat upper edge: listless, bored or scornful.
    Jitome = "jitome",
    Skeptical = "skeptical",
    Envy = "envy",

    Sad = "sad",
    SadSmile = "sad_smile",
    Crying = "crying",
    /// Crying out loud with grief.
    Sobbing = "sobbing",
    /// Tears of joy.
    HappyTears = "happy_tears",
    Depressed = "depressed",
    Despair = "despair",
    Disappointed = "disappointed",
    Lonely = "lonely",
    Guilt = "guilt",

    Surprised = "surprised",
    Scared = "scared",
    Horrified = "horrified",
    Screaming = "screaming",
    Panicking = "panicking",
    Traumatized = "traumatized",
    /// Afraid or helpless.
    Distress = "distress",
    Worried = "worried",
    Nervous = "nervous",
    NervousSmile = "nervous_smile",
    Confused = "confused",

    Embarrassed = "embarrassed",
    Shy = "shy",
    Flustered = "flustered",
    Blush = "blush",

    Thinking = "thinking",
    /// Lost in one's own thoughts.
    Pensive = "pensive",
    Bored = "bored",
    Sigh = "sigh",
    /// Tired from lack of sleep.
    Sleepy = "sleepy",
    /// Tired from exertion.
    Exhausted = "exhausted",
    Drunk = "drunk",
    Pain = "pain",
    Wince = "wince",
    Crazy = "crazy",
    /// Overwhelming joy.
    Ecstasy = "ecstasy",

    /// Inviting: a smile, usually with half-closed eyes.
    SeductiveSmile = "seductive_smile",
    /// Teasing and mischievous, in a sexual way.
    NaughtyFace = "naughty_face",
    /// Sexually excited.
    Aroused = "aroused",
    /// A quiet, unresponsive face of sexual pleasure.
    Torogao = "torogao",
    /// An orgasmic face with the eyes rolled up and the tongue out.
    Ahegao = "ahegao",
    /// An orgasmic face with crossed eyes.
    Ohogao = "ohogao",
    /// An orgasmic face with the tongue out and one eye half-closed.
    Ohhoai = "ohhoai",
    /// Spent from sex, in euphoria or exhaustion.
    FuckedSilly = "fucked_silly",
}

/// The string is not the name of a [`FaceTag`].
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("unknown face tag {0:?}")]
pub struct ParseFaceTagError(String);

impl FromStr for FaceTag {
    type Err = ParseFaceTagError;

    /// Reads a name exactly as [`FaceTag::as_str`] gives it.
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Self::ALL
            .iter()
            .copied()
            .find(|tag| tag.as_str() == s)
            .ok_or_else(|| ParseFaceTagError(s.to_owned()))
    }
}

impl fmt::Display for FaceTag {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.pad(self.as_str())
    }
}

impl Serialize for FaceTag {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: serde::Serializer,
    {
        serializer.serialize_str(self.as_str())
    }
}

impl<'de> Deserialize<'de> for FaceTag {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        strict::string(deserializer)?
            .parse()
            .map_err(serde::de::Error::custom)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use std::collections::BTreeSet;

    #[test]
    fn every_tag_reads_back_from_its_name() {
        for &tag in FaceTag::ALL {
            assert_eq!(tag.as_str().parse(), Ok(tag));
            let yaml = serde_yaml::to_string(&tag).unwrap();
            assert_eq!(yaml.trim_end(), tag.as_str());
            assert_eq!(serde_yaml::from_str::<FaceTag>(&yaml).unwrap(), tag);
        }
    }

    #[test]
    fn names_are_distinct() {
        let names: BTreeSet<_> = FaceTag::ALL.iter().map(|tag| tag.as_str()).collect();
        assert_eq!(names.len(), FaceTag::ALL.len());
    }

    #[test]
    fn other_names_are_refused() {
        for name in ["", "Smug", " smug", "light smile", "hapy"] {
            let error = name.parse::<FaceTag>().unwrap_err();
            assert_eq!(error.to_string(), format!("unknown face tag {name:?}"));
        }
        assert!(serde_yaml::from_str::<FaceTag>("1").is_err());
    }
}
