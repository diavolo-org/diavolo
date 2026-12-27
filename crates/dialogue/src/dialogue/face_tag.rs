use super::de::strict;

use serde::{Deserialize, Serialize};
use std::fmt;
use std::str::FromStr;

/// Defines [`FaceTag`] and [`FaceCategory`] from one list, so that their variants, names, `ALL`
/// and which tag is in which category cannot differ.
macro_rules! face_tags {
    ($(
        $(#[$category_doc:meta])* $category:ident = $category_name:literal {
            $($(#[$doc:meta])* $variant:ident = $name:literal,)+
        }
    )+) => {
        /// A facial expression a character's picture can show, by the names of Danbooru's tags.
        ///
        /// It is a vocabulary for hosts, which can parse a message's free-form
        /// [`emotion`](crate::MessageOptions::emotion) as one; a dialogue is not limited to
        /// these names. It is a selection from Danbooru's [face tags], mostly those that name a
        /// feeling or a kind of smile: most tags for a single part of the face, emoticons and
        /// memes are left out. Sexual expressions are included, and told apart by
        /// [`is_sexual`](FaceTag::is_sexual); tags for sexual acts are not. Danbooru has no tag
        /// for a neutral face: [`Expressionless`](FaceTag::Expressionless) is a face that shows
        /// no emotion at all.
        ///
        /// Names are written as Danbooru writes them, in lowercase with `_` between words.
        ///
        /// [face tags]: https://danbooru.donmai.us/wiki_pages/tag_group:face_tags
        #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
        #[non_exhaustive]
        pub enum FaceTag {
            $($($(#[$doc])* $variant,)+)+
        }

        impl FaceTag {
            /// Every tag, in the order they are declared.
            pub const ALL: &[FaceTag] = &[$($(FaceTag::$variant),+),+];

            /// The name of the tag on Danbooru, such as `light_smile`.
            pub const fn as_str(self) -> &'static str {
                match self {
                    $($(FaceTag::$variant => $name,)+)+
                }
            }

            /// The category the tag is in.
            pub const fn category(self) -> FaceCategory {
                match self {
                    $($(FaceTag::$variant)|+ => FaceCategory::$category,)+
                }
            }

            /// Whether it is a sexual expression ([`FaceCategory::Sexual`]), which a game for
            /// all ages would leave out.
            pub const fn is_sexual(self) -> bool {
                matches!(self.category(), FaceCategory::Sexual)
            }
        }

        /// What kind of expression a [`FaceTag`] is, for example to group a list of them, or to
        /// show a picture of the same category when there is none for the tag itself.
        ///
        /// Each tag is in one category, the one it fits best. The categories are diavolo's own,
        /// not Danbooru's.
        #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
        #[non_exhaustive]
        pub enum FaceCategory {
            $($(#[$category_doc])* $category,)+
        }

        impl FaceCategory {
            /// Every category, in the order they are declared.
            pub const ALL: &[FaceCategory] = &[$(FaceCategory::$category),+];

            /// Its name in lowercase, such as `joy`.
            pub const fn as_str(self) -> &'static str {
                match self {
                    $(FaceCategory::$category => $category_name,)+
                }
            }

            /// The tags in the category, in the order they are declared.
            pub const fn tags(self) -> &'static [FaceTag] {
                match self {
                    $(FaceCategory::$category => &[$(FaceTag::$variant),+],)+
                }
            }
        }
    };
}

face_tags! {
    /// Composed or lost in thought.
    Calm = "calm" {
        /// No emotion shows, for no apparent reason.
        Expressionless = "expressionless",
        Serious = "serious",
        Thinking = "thinking",
        /// Lost in one's own thoughts.
        Pensive = "pensive",
    }

    /// Happy, amused or excited.
    Joy = "joy" {
        Happy = "happy",
        Smile = "smile",
        LightSmile = "light_smile",
        /// A smile that shows the teeth.
        Grin = "grin",
        Laughing = "laughing",
        StifledLaugh = "stifled_laugh",
        /// Tears of joy.
        HappyTears = "happy_tears",
        Excited = "excited",
        /// Overwhelming joy.
        Ecstasy = "ecstasy",
    }

    /// Sure of oneself, or satisfied with oneself.
    Pride = "pride" {
        Confident = "confident",
        Determined = "determined",
        /// Very satisfied with oneself.
        Smug = "smug",
        /// A smug smile, curled up on one side only.
        Smirk = "smirk",
        /// A cocky, self-satisfied face, often for comedy.
        Doyagao = "doyagao",
    }

    /// Malicious or mad.
    Malice = "malice" {
        /// A malicious smile that does not show the teeth.
        EvilSmile = "evil_smile",
        /// A malicious smile that shows the teeth.
        EvilGrin = "evil_grin",
        CrazySmile = "crazy_smile",
        Crazy = "crazy",
    }

    /// Angry or displeased.
    Anger = "anger" {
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
        Envy = "envy",
    }

    /// Repelled or distrustful.
    Contempt = "contempt" {
        Disgust = "disgust",
        Disdain = "disdain",
        Skeptical = "skeptical",
    }

    /// Bored or unimpressed.
    Boredom = "boredom" {
        Bored = "bored",
        /// A blank stare, as if thinking "...what?".
        Unamused = "unamused",
        /// Eyes with a flat upper edge: listless, bored or scornful.
        Jitome = "jitome",
        Sigh = "sigh",
    }

    /// Sad, hopeless or sorry.
    Sadness = "sadness" {
        Sad = "sad",
        SadSmile = "sad_smile",
        Crying = "crying",
        /// Crying out loud with grief.
        Sobbing = "sobbing",
        Depressed = "depressed",
        Despair = "despair",
        Disappointed = "disappointed",
        Lonely = "lonely",
        Guilt = "guilt",
    }

    /// Taken by surprise, or not understanding.
    Surprise = "surprise" {
        Surprised = "surprised",
        Confused = "confused",
    }

    /// Afraid.
    Fear = "fear" {
        Scared = "scared",
        Horrified = "horrified",
        Screaming = "screaming",
        Panicking = "panicking",
        Traumatized = "traumatized",
        /// Afraid or helpless.
        Distress = "distress",
    }

    /// Worried or ill at ease.
    Unease = "unease" {
        Worried = "worried",
        Nervous = "nervous",
        NervousSmile = "nervous_smile",
        /// A reluctant smile.
        ForcedSmile = "forced_smile",
    }

    /// Embarrassed or shy.
    Embarrassment = "embarrassment" {
        Embarrassed = "embarrassed",
        Shy = "shy",
        Flustered = "flustered",
        Blush = "blush",
    }

    /// A state of the body, such as tiredness or pain.
    Physical = "physical" {
        /// Tired from lack of sleep.
        Sleepy = "sleepy",
        /// Tired from exertion.
        Exhausted = "exhausted",
        Drunk = "drunk",
        Pain = "pain",
        Wince = "wince",
    }

    /// Sexual expressions, for hosts to leave out where they do not belong.
    Sexual = "sexual" {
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

impl fmt::Display for FaceCategory {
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
    fn categories_and_tags_agree() {
        let tags: Vec<_> = FaceCategory::ALL
            .iter()
            .flat_map(|&category| {
                assert!(category.tags().iter().all(|tag| tag.category() == category));
                category.tags().iter().copied()
            })
            .collect();
        assert_eq!(tags, FaceTag::ALL);
    }

    #[test]
    fn sexual_tags_are_told_apart() {
        assert!(FaceTag::Ahegao.is_sexual());
        assert!(!FaceTag::Blush.is_sexual());
        assert!(!FaceTag::Ecstasy.is_sexual());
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
