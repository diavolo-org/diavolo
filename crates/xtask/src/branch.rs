//! Branch names, as "Branches" in `CONTRIBUTING.md` has them.

use crate::TYPES;

/// Checks a branch name. The error says what is wrong with it.
pub fn check(name: &str) -> Result<(), String> {
    if name == "main" || is_revert(name) {
        return Ok(());
    }
    let Some((kind, rest)) = name.split_once('/') else {
        return Err(format!(
            "expected `<type>/<description>`, such as `fix/expired-choice` (types: {})",
            TYPES.join(", ")
        ));
    };
    if kind == "release" {
        return if is_line(rest) {
            Ok(())
        } else {
            Err("a release branch is `release/v<major>.<minor>`, such as `release/v0.1`".into())
        };
    }
    if !TYPES.contains(&kind) {
        return Err(format!(
            "`{kind}` is not a type of change: use one of {}",
            TYPES.join(", ")
        ));
    }
    if !is_description(rest) {
        return Err(format!(
            "`{rest}` should be lowercase letters and digits, in words joined by `-` (or `.`, \
             in a version)"
        ));
    }
    Ok(())
}

/// GitHub's "Revert" button names its branch `revert-<number>-<branch>`, after the pull request
/// it reverts. That branch can have any name, such as one of Dependabot's or another revert's.
fn is_revert(name: &str) -> bool {
    name.strip_prefix("revert-")
        .and_then(|rest| rest.split_once('-'))
        .is_some_and(|(number, branch)| is_digits(number) && !branch.is_empty())
}

fn is_line(text: &str) -> bool {
    let is_number = |part: &str| is_digits(part) && (part == "0" || !part.starts_with('0'));
    text.strip_prefix('v')
        .and_then(|line| line.split_once('.'))
        .is_some_and(|(major, minor)| is_number(major) && is_number(minor))
}

fn is_digits(text: &str) -> bool {
    !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit())
}

fn is_description(text: &str) -> bool {
    text.split(['-', '.']).all(|word| {
        !word.is_empty()
            && word
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
    })
}

#[cfg(test)]
mod tests {
    use super::check;

    #[test]
    fn accepts_names_that_follow_the_convention() {
        for name in [
            "main",
            "feat/choice-items",
            "fix/123-expired-choice",
            "build/release-0.0.1",
            "ci/macos",
            "release/v0.1",
            "release/v10.0",
            "revert-12-fix/expired-choice",
            "revert-13-revert-12-fix/expired-choice",
            "revert-14-dependabot/cargo/serde_json-1.0.2",
        ] {
            assert_eq!(check(name), Ok(()), "{name}");
        }
    }

    #[test]
    fn refuses_other_names() {
        for name in [
            "",
            "HEAD",
            "my-branch",
            "feature/choice-items",
            "Fix/expired-choice",
            "fix/",
            "fix/Expired-choice",
            "fix/expired_choice",
            "fix/expired--choice",
            "fix/player/expired-choice",
            "release/0.1",
            "release/v0.1.2",
            "release/v0.01",
            "release/v1",
            "claude/work-45e3a3",
            "revert-expired-choice",
            "revert-fix/expired-choice",
            "revert-12",
            "revert-12-",
            "revert--fix/expired-choice",
            "revert/expired-choice",
        ] {
            assert!(check(name).is_err(), "{name}");
        }
    }
}
