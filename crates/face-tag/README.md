# face-tag

Facial expressions of drawn characters, as an enum: for choosing a character's picture in a game, or labeling pictures. The names are those of [Danbooru's tags](https://danbooru.donmai.us/wiki_pages/tag_group:face_tags) for facial expressions, a vocabulary made for drawings, which has the likes of `smug`, `pout` and `jitome`.

```rust
use face_tag::{FaceCategory, FaceTag};

let tag: FaceTag = "doyagao".parse()?;
assert_eq!(tag.as_str(), "doyagao");

// What kind of expression it is
assert_eq!(tag.category(), FaceCategory::Pride);
assert!(FaceCategory::Pride.tags().contains(&tag));

// What to show when there is no picture for it, closest first
assert_eq!(tag.fallbacks()[0], FaceTag::Smug);
# Ok::<(), face_tag::ParseFaceTagError>(())
```

- The categories and the fallbacks are this crate's own, not Danbooru's.
- **Sexual expressions are included.** Leave them out with `FaceTag::is_sexual`. No other expression falls back to one.
- There is no tag for a neutral face, since Danbooru has none: `expressionless` is a face that shows no emotion at all.
- It has no dependencies and is `no_std` (it needs `alloc`). The feature `serde` reads and writes tags and categories as their names.

## The names

| Category | Tags |
|---|---|
| `calm` | `expressionless`, `serious`, `thinking`, `pensive` |
| `joy` | `happy`, `smile`, `light_smile`, `grin`, `laughing`, `stifled_laugh`, `happy_tears`, `excited`, `ecstasy` |
| `pride` | `confident`, `determined`, `smug`, `smirk`, `doyagao` |
| `malice` | `evil_smile`, `evil_grin`, `crazy_smile`, `crazy` |
| `anger` | `angry`, `furious`, `annoyed`, `frustrated`, `scowl`, `frown`, `pout`, `sulking`, `envy` |
| `contempt` | `disgust`, `disdain`, `skeptical` |
| `boredom` | `bored`, `unamused`, `jitome`, `sigh` |
| `sadness` | `sad`, `sad_smile`, `crying`, `sobbing`, `depressed`, `despair`, `disappointed`, `lonely`, `guilt` |
| `surprise` | `surprised`, `confused` |
| `fear` | `scared`, `horrified`, `screaming`, `panicking`, `traumatized`, `distress` |
| `unease` | `worried`, `nervous`, `nervous_smile`, `forced_smile` |
| `embarrassment` | `embarrassed`, `shy`, `flustered`, `blush` |
| `physical` | `sleepy`, `exhausted`, `drunk`, `pain`, `wince` |
| `sexual` | `seductive_smile`, `naughty_face`, `aroused`, `torogao`, `ahegao`, `ohogao`, `ohhoai`, `fucked_silly` |

This crate is not affiliated with Danbooru.
