#![doc = include_str!("../README.md")]
#![no_std]

extern crate alloc;

#[cfg(feature = "serde")]
mod serde_impl;

use alloc::borrow::ToOwned;
use alloc::string::String;
use core::fmt;
use core::str::FromStr;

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
        /// It is a selection from Danbooru's [face tags], mostly those that name a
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

        /// What kind of expression a [`FaceTag`] is, for example to group a list of them. To
        /// find a similar expression, use [`FaceTag::fallbacks`].
        ///
        /// Each tag is in one category, the one it fits best. The categories are this
        /// crate's own, not Danbooru's.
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

impl FaceTag {
    /// The expressions to show instead when there is no picture for this one, closest first.
    ///
    /// They can be of another category. Those of a tag that is not
    /// [sexual](FaceTag::is_sexual) never are. When there is a picture for none of them either,
    /// show the character's usual face: anything else would say something that was not meant.
    /// Do not go on to the fallbacks of a fallback, which lead further and further away.
    ///
    /// ```
    /// use face_tag::FaceTag;
    ///
    /// /// The expression to show for `tag`, of those there are pictures for.
    /// fn choose(tag: FaceTag, pictures: &[FaceTag]) -> Option<FaceTag> {
    ///     std::iter::once(tag)
    ///         .chain(tag.fallbacks().iter().copied())
    ///         .find(|tag| pictures.contains(tag))
    /// }
    ///
    /// let pictures = [FaceTag::Happy, FaceTag::Confident, FaceTag::Smug];
    /// assert_eq!(choose(FaceTag::Happy, &pictures), Some(FaceTag::Happy));
    /// assert_eq!(choose(FaceTag::Doyagao, &pictures), Some(FaceTag::Smug));
    /// assert_eq!(choose(FaceTag::Crying, &pictures), None);
    /// ```
    pub const fn fallbacks(self) -> &'static [FaceTag] {
        use FaceTag::*;

        match self {
            Expressionless => &[Serious, Unamused, Bored],
            Serious => &[Determined, Expressionless],
            Thinking => &[Pensive, Serious, Expressionless],
            Pensive => &[Thinking, Serious, Expressionless],
            Happy => &[Smile, LightSmile, Grin, Laughing],
            Smile => &[LightSmile, Happy, Grin],
            LightSmile => &[Smile, Happy],
            Grin => &[Happy, Smile, Laughing],
            Laughing => &[Happy, Grin, Smile],
            StifledLaugh => &[Laughing, Grin, Smile, Happy],
            HappyTears => &[Happy, Smile, LightSmile],
            Excited => &[Happy, Laughing, Grin, Smile],
            Ecstasy => &[Excited, Happy, Laughing, Smile],
            Confident => &[Smirk, Determined, Smug, Grin, Smile],
            Determined => &[Serious, Confident],
            Smug => &[Smirk, Doyagao, Confident, Grin],
            Smirk => &[Smug, Doyagao, Confident, Grin],
            Doyagao => &[Smug, Smirk, Confident, Grin],
            EvilSmile => &[EvilGrin, Smirk, Smug, CrazySmile],
            EvilGrin => &[EvilSmile, CrazySmile, Smirk, Grin],
            CrazySmile => &[EvilGrin, Crazy, EvilSmile],
            Crazy => &[CrazySmile, EvilGrin, EvilSmile],
            Angry => &[Furious, Scowl, Annoyed, Frown],
            Furious => &[Angry, Scowl],
            Annoyed => &[Scowl, Frown, Angry, Pout, Unamused],
            Frustrated => &[Annoyed, Scowl, Angry, Frown],
            Scowl => &[Angry, Annoyed, Frown],
            Frown => &[Annoyed, Scowl, Angry],
            Pout => &[Sulking, Annoyed, Frown, Angry],
            Sulking => &[Pout, Frown, Annoyed, Angry],
            Envy => &[Frustrated, Pout, Annoyed, Frown],
            Disgust => &[Disdain, Scowl, Frown, Annoyed],
            Disdain => &[Disgust, Jitome, Unamused, Scowl],
            Skeptical => &[Jitome, Unamused, Serious, Frown],
            Bored => &[Unamused, Jitome, Expressionless],
            Unamused => &[Jitome, Bored, Expressionless, Annoyed],
            Jitome => &[Unamused, Bored, Disdain, Expressionless],
            Sigh => &[Unamused, Bored, Disappointed, Exhausted],
            Sad => &[Depressed, Lonely, Disappointed, Worried],
            SadSmile => &[LightSmile, Lonely, Sad, Smile],
            Crying => &[Sobbing, Sad],
            Sobbing => &[Crying, Sad],
            Depressed => &[Despair, Sad, Lonely, Disappointed],
            Despair => &[Depressed, Horrified, Sad],
            Disappointed => &[Sad, Depressed, Frown, Sigh],
            Lonely => &[Sad, Depressed],
            Guilt => &[Sad, Depressed, Worried],
            Surprised => &[Confused, Flustered, Panicking],
            Confused => &[Worried, Surprised, Nervous],
            Scared => &[Horrified, Distress, Panicking, Worried, Nervous],
            Horrified => &[Scared, Screaming, Panicking, Despair, Surprised],
            Screaming => &[Horrified, Panicking, Scared, Surprised],
            Panicking => &[Flustered, Distress, Scared, Nervous, Surprised],
            Traumatized => &[Despair, Horrified, Depressed, Scared],
            Distress => &[Scared, Worried, Panicking, Sad],
            Worried => &[Nervous, Distress, Confused, Sad],
            Nervous => &[Worried, NervousSmile, Flustered, Confused],
            NervousSmile => &[ForcedSmile, Nervous, Worried, Smile],
            ForcedSmile => &[NervousSmile, SadSmile, LightSmile, Smile],
            Embarrassed => &[Blush, Shy, Flustered],
            Shy => &[Embarrassed, Blush, Flustered],
            Flustered => &[Embarrassed, Panicking, Nervous, Blush, Surprised],
            Blush => &[Embarrassed, Shy, Flustered],
            Sleepy => &[Exhausted, Bored, Expressionless],
            Exhausted => &[Sleepy, Sigh],
            Drunk => &[Blush, Sleepy, Happy],
            Pain => &[Wince, Distress, Sad],
            Wince => &[Pain, Distress],
            SeductiveSmile => &[NaughtyFace, LightSmile, Smirk, Smile],
            NaughtyFace => &[SeductiveSmile, Smirk, Smug, Grin],
            Aroused => &[Torogao, Blush, Embarrassed],
            Torogao => &[Aroused, Ahegao, Blush, Embarrassed],
            Ahegao => &[Ohogao, Ohhoai, Torogao, FuckedSilly, Aroused],
            Ohogao => &[Ahegao, Ohhoai, Torogao, FuckedSilly, Aroused],
            Ohhoai => &[Ahegao, Ohogao, Torogao, FuckedSilly, Aroused],
            FuckedSilly => &[Ahegao, Torogao, Ohogao, Ohhoai, Aroused, Exhausted],
        }
    }
}

/// The string is not the name of a [`FaceTag`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParseFaceTagError(String);

impl fmt::Display for ParseFaceTagError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "unknown face tag {:?}", self.0)
    }
}

impl core::error::Error for ParseFaceTagError {}

impl FromStr for FaceTag {
    type Err = ParseFaceTagError;

    /// Reads a name exactly as [`FaceTag::as_str`] gives it.
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Self::ALL
            .iter()
            .copied()
            .find(|value| value.as_str() == s)
            .ok_or_else(|| ParseFaceTagError(s.to_owned()))
    }
}

/// The string is not the name of a [`FaceCategory`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParseFaceCategoryError(String);

impl fmt::Display for ParseFaceCategoryError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "unknown face category {:?}", self.0)
    }
}

impl core::error::Error for ParseFaceCategoryError {}

impl FromStr for FaceCategory {
    type Err = ParseFaceCategoryError;

    /// Reads a name exactly as [`FaceCategory::as_str`] gives it.
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Self::ALL
            .iter()
            .copied()
            .find(|value| value.as_str() == s)
            .ok_or_else(|| ParseFaceCategoryError(s.to_owned()))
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

#[cfg(test)]
mod tests {
    use super::*;

    use alloc::collections::BTreeSet;
    use alloc::format;
    use alloc::string::ToString;
    use alloc::vec::Vec;

    #[test]
    fn names_read_back() {
        for &tag in FaceTag::ALL {
            assert_eq!(tag.as_str().parse(), Ok(tag));
        }
        for &category in FaceCategory::ALL {
            assert_eq!(category.as_str().parse(), Ok(category));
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
    fn readme_lists_every_tag() {
        let readme = include_str!("../README.md");
        for category in FaceCategory::ALL {
            let tags: Vec<_> = category.tags().iter().map(|t| format!("`{t}`")).collect();
            let row = format!("| `{category}` | {} |\n", tags.join(", "));
            assert!(readme.contains(&row), "{row}");
        }
    }

    #[test]
    fn sexual_tags_are_told_apart() {
        assert!(FaceTag::Ahegao.is_sexual());
        assert!(!FaceTag::Blush.is_sexual());
        assert!(!FaceTag::Ecstasy.is_sexual());
    }

    #[test]
    fn fallbacks_are_other_tags_without_repeats() {
        for &tag in FaceTag::ALL {
            let fallbacks = tag.fallbacks();
            let distinct: BTreeSet<_> = fallbacks.iter().collect();
            assert!(!fallbacks.is_empty(), "{tag}");
            assert!(!fallbacks.contains(&tag), "{tag}");
            assert_eq!(distinct.len(), fallbacks.len(), "{tag}");
        }
    }

    #[test]
    fn only_sexual_tags_fall_back_to_sexual_ones() {
        for tag in FaceTag::ALL.iter().filter(|tag| !tag.is_sexual()) {
            assert!(!tag.fallbacks().iter().any(|tag| tag.is_sexual()), "{tag}");
        }
    }

    #[test]
    fn other_names_are_refused() {
        for name in ["", "Smug", " smug", "light smile", "hapy"] {
            let error = name.parse::<FaceTag>().unwrap_err();
            assert_eq!(error.to_string(), format!("unknown face tag {name:?}"));
        }
        let error = "smug".parse::<FaceCategory>().unwrap_err();
        assert_eq!(error.to_string(), "unknown face category \"smug\"");
    }
}
