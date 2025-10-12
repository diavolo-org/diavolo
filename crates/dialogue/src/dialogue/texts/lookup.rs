//! Picking the value for a language among values keyed by language tag, as RFC 4647 §3.4
//! ("Lookup") does: when there is none for `zh-Hant-TW`, try `zh-Hant`, then `zh`.

use language_tags::LanguageTag;

/// The tags to try for `lang`, most specific first: its canonical form, then that form with
/// its last subtag removed, again and again. A single-character subtag (an extension's `u`,
/// private use's `x`) left at the end is removed with it, as it means nothing alone.
///
/// `de-CH-1996` gives `de-CH-1996`, `de-CH`, `de`; `en-US-x-twain` gives `en-US-x-twain`,
/// `en-US`, `en`. A tag that cannot be canonicalized is used as given.
pub fn lookup_ranges(lang: &LanguageTag) -> Vec<String> {
    let tag = match lang.canonicalize() {
        Ok(canonical) => canonical.to_string(),
        Err(_) => lang.to_string(),
    };
    let mut range = tag.as_str();
    let mut ranges = vec![range.to_owned()];
    while let Some(end) = range.rfind('-') {
        range = &range[..end];
        // Drop the singletons now at the end (`en-a-bbb-x-a` → `en-a-bbb`).
        while let Some(start) = range.rfind('-')
            && range.len() - start == 2
        {
            range = &range[..start];
        }
        if range.len() == 1 {
            // Only a singleton (`x` of `x-foo`) is left: it is not a language.
            break;
        }
        ranges.push(range.to_owned());
    }
    ranges
}

/// The value for `lang` among `entries`, by [`lookup_ranges`]: the first range some entry's
/// tag matches, compared without regard to case. `None` if none does; there is no default.
///
/// Its entries' tags should be canonical, as [`LangTexts`](super::LangTexts)' are.
pub fn lookup<'a, V: ?Sized>(
    entries: impl IntoIterator<Item = (&'a LanguageTag, &'a V)> + Clone,
    lang: &LanguageTag,
) -> Option<&'a V> {
    lookup_ranges(lang).iter().find_map(|range| {
        entries
            .clone()
            .into_iter()
            .find(|(tag, _)| tag.as_str().eq_ignore_ascii_case(range))
            .map(|(_, value)| value)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    fn tag(s: &str) -> LanguageTag {
        LanguageTag::parse(s).unwrap()
    }

    #[test]
    fn ranges_drop_one_subtag_at_a_time() {
        for (lang, expected) in [
            ("en", &["en"][..]),
            ("de-CH-1996", &["de-CH-1996", "de-CH", "de"]),
            ("zh-Hant-TW", &["zh-Hant-TW", "zh-Hant", "zh"]),
            ("en-US-x-twain", &["en-US-x-twain", "en-US", "en"]),
            ("en-a-bbb-x-a-ccc", &["en-a-bbb-x-a-ccc", "en-a-bbb", "en"]),
            ("x-foo-bar", &["x-foo-bar", "x-foo"]),
            ("iw-IL", &["he-IL", "he"]),
        ] {
            assert_eq!(lookup_ranges(&tag(lang)), expected, "{lang}");
        }
    }

    #[test]
    fn lookup_falls_back_to_less_specific_tags() {
        let names: HashMap<_, _> = [(tag("en"), "en"), (tag("zh-Hant"), "zh-Hant")].into();
        assert_eq!(lookup(&names, &tag("en-US")), Some(&"en"));
        assert_eq!(lookup(&names, &tag("zh-Hant-TW")), Some(&"zh-Hant"));
        assert_eq!(lookup(&names, &tag("zh-Hans")), None);
        // Lookup never goes the other way: `en` does not find `en-US`.
        let names: HashMap<_, _> = [(tag("en-US"), "en-US")].into();
        assert_eq!(lookup(&names, &tag("en")), None);
    }

    #[test]
    fn the_most_specific_tag_wins() {
        let names: HashMap<_, _> = [(tag("en"), "en"), (tag("en-GB"), "en-GB")].into();
        assert_eq!(lookup(&names, &tag("en-GB")), Some(&"en-GB"));
        assert_eq!(lookup(&names, &tag("en-US")), Some(&"en"));
    }
}
