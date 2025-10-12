//! Commit messages and pull request titles, as "Commit messages" in `CONTRIBUTING.md` has
//! them.
//!
//! Whether a change to code is a `feat`, `fix`, `perf` or `refactor` cannot be told from the
//! files, so choosing between those is left to the author.

use crate::changes::{Change, Kind};
use crate::{Report, TYPES};

/// The longest a line may be, in characters.
const WIDTH: usize = 72;

/// Below this line, `git commit --verbose` shows the diff.
const SCISSORS: &str = "# ------------------------ >8 ------------------------";

/// Checks the message of a commit making `changes`, as Git gives it to the `commit-msg` hook:
/// comments included.
///
/// `scopes` are the names a scope may have.
pub fn check_message(message: &str, scopes: &[String], changes: &[Change]) -> Report {
    let lines: Vec<&str> = message
        .lines()
        .take_while(|line| *line != SCISSORS)
        .filter(|line| !line.starts_with('#'))
        .map(str::trim_end)
        .skip_while(|line| line.is_empty())
        .collect();
    let mut report = Report::default();
    let Some((&subject, body)) = lines.split_first() else {
        report.errors.push("the message is empty".into());
        return report;
    };
    if is_made_by_git(subject) || is_revert(subject) {
        return report;
    }

    check_subject(subject, scopes, changes, &mut report);
    if body.first().is_some_and(|line| !line.is_empty()) {
        report
            .errors
            .push("leave an empty line between the subject and the body".into());
    }
    for line in body {
        if line.chars().count() > WIDTH && can_be_wrapped(line) {
            report
                .errors
                .push(format!("wrap the body at {WIDTH} characters: `{line}`"));
        }
    }
    check_breaking(subject, body, &mut report);
    report
}

/// Checks the title and description of a pull request making `changes`: squashed, they become
/// the message of its commit. The description need not be wrapped, since GitHub shows its line
/// breaks.
pub fn check_pull_request(
    title: &str,
    description: &str,
    scopes: &[String],
    changes: &[Change],
) -> Report {
    let mut report = Report::default();
    if is_revert(title) {
        return report;
    }
    let body: Vec<&str> = description.lines().map(str::trim_end).collect();
    check_subject(title, scopes, changes, &mut report);
    check_breaking(title, &body, &mut report);
    report
}

fn check_subject(subject: &str, scopes: &[String], changes: &[Change], report: &mut Report) {
    let length = without_pull_request(subject).chars().count();
    if length > WIDTH {
        report.errors.push(format!(
            "the subject has {length} characters: keep it within {WIDTH}"
        ));
    }

    let Some((head, description)) = subject.split_once(": ") else {
        report.errors.push(format!(
            "expected `<type>(<scope>): <Description>`, such as `fix(player): Offer nothing to \
             select` (types: {})",
            TYPES.join(", ")
        ));
        return;
    };

    let head = head.strip_suffix('!').unwrap_or(head);
    let (kind, scope) = match head.split_once('(') {
        Some((kind, rest)) => match rest.strip_suffix(')') {
            Some(scope) => (kind, Some(scope)),
            None => {
                report
                    .errors
                    .push(format!("the scope in `{head}` is not closed by `)`"));
                (kind, None)
            }
        },
        None => (head, None),
    };
    if TYPES.contains(&kind) {
        check_type(kind, changes, report);
    } else {
        report.errors.push(format!(
            "`{kind}` is not a type of change: use one of {}",
            TYPES.join(", ")
        ));
    }
    if let Some(scope) = scope {
        check_scope(kind, scope, scopes, report);
    }

    if !description.starts_with(char::is_uppercase) {
        report
            .errors
            .push("start the description, after the colon and one space, with a capital".into());
    }
    if without_pull_request(description).ends_with('.') {
        report
            .errors
            .push("end the subject without a period".into());
    }
    let first = description.split_whitespace().next().unwrap_or_default();
    if not_imperative(first) {
        report.errors.push(format!(
            "`{first}` is not in the imperative: write `Add`, not `Added`, `Adds` or `Adding`"
        ));
    }
}

fn check_scope(kind: &str, scope: &str, scopes: &[String], report: &mut Report) {
    let names: Vec<&str> = scope.split(", ").collect();
    if names.len() > 2 {
        report.errors.push(
            "name at most two crates in the scope, or leave it out when the change is to the \
             whole workspace"
                .into(),
        );
    }
    for name in names {
        if !scopes.iter().any(|known| known == name) {
            report.errors.push(format!(
                "`{name}` is not a scope: use one of {}, or two joined by `, `",
                scopes.join(", ")
            ));
        } else if name == "deps" && !["build", "ci"].contains(&kind) {
            report.errors.push(format!(
                "`deps` is the scope of raised dependencies, `build(deps)`, not of `{kind}`"
            ));
        }
    }
}

/// Whether `word` looks like a verb in another form than the imperative. Goes by its ending,
/// with the verbs that end so in the imperative listed.
fn not_imperative(word: &str) -> bool {
    // Names in code, such as `rune_alias` or `HashSets`, are not verbs.
    if !word.chars().all(|c| c.is_ascii_alphabetic())
        || word.chars().skip(1).any(|c| c.is_ascii_uppercase())
    {
        return false;
    }
    let word = word.to_ascii_lowercase();
    const PAST: [&str; 11] = [
        "built", "chose", "did", "gave", "kept", "made", "ran", "took", "went", "wrote", "was",
    ];
    const IMPERATIVE: [&str; 17] = [
        "alias", "bias", "bring", "embed", "exceed", "feed", "focus", "need", "ping", "proceed",
        "ring", "seed", "shed", "speed", "spring", "string", "succeed",
    ];
    if IMPERATIVE.contains(&word.as_str()) {
        return false;
    }
    PAST.contains(&word.as_str())
        || word.ends_with("ed")
        || word.ends_with("ing")
        || (word.ends_with('s') && !word.ends_with("ss"))
}

/// Checks that a breaking change has both of its marks: the `!` and the footer.
fn check_breaking(subject: &str, body: &[&str], report: &mut Report) {
    const FOOTER: &str = "BREAKING CHANGE:";
    let marked = subject
        .split_once(':')
        .is_some_and(|(head, _)| head.ends_with('!'));
    let mut footer = false;
    for line in body {
        if let Some(text) = line.strip_prefix(FOOTER) {
            footer = true;
            if text.trim().is_empty() {
                report.errors.push(format!(
                    "say what breaks, and what to do about it, on the line of `{FOOTER}`"
                ));
            }
        } else if line
            .replace('-', " ")
            .to_ascii_uppercase()
            .starts_with(FOOTER)
        {
            footer = true;
            report
                .errors
                .push(format!("write the footer as `{FOOTER}`: `{line}`"));
        }
    }
    if marked && !footer {
        report.errors.push(format!(
            "`!` marks a breaking change: add a `{FOOTER}` footer saying what breaks and what to \
             do about it"
        ));
    }
    if footer && !marked {
        report.errors.push(format!(
            "the message has a `{FOOTER}` footer: mark the subject with `!` before the colon"
        ));
    }
}

/// Checks the type against the files changed, as far as they can tell.
fn check_type(kind: &str, changes: &[Change], report: &mut Report) {
    // `git commit --allow-empty`.
    if changes.is_empty() {
        return;
    }
    let any = |kinds: &[Kind]| changes.iter().any(|change| kinds.contains(&change.kind));
    let outside = |kinds: &[Kind]| {
        changes
            .iter()
            .find(|change| !kinds.contains(&change.kind) && !change.comments_only)
            .map(|change| change.path.as_str())
    };
    // Only comments change in what is not documentation itself: `docs` fits, and so may the
    // type of the files.
    let comments =
        outside(&[Kind::Docs]).is_none() && !changes.iter().all(|c| c.kind == Kind::Docs);

    match kind {
        "docs" => {
            if let Some(path) = outside(&[Kind::Docs]) {
                report.errors.push(format!(
                    "`docs` is for documentation only, but {path} changes too"
                ));
            }
        }
        "test" => {
            // Tests may need dev-dependencies and examples.
            if let Some(path) = outside(&[Kind::Test, Kind::Docs, Kind::Manifest, Kind::Other]) {
                report
                    .errors
                    .push(format!("`test` is for tests only, but {path} changes too"));
            } else if !any(&[Kind::Test, Kind::Other]) {
                report
                    .errors
                    .push("`test` is for tests, but none changes".to_owned());
            }
        }
        "ci" => {
            if !any(&[Kind::Ci]) {
                report
                    .errors
                    .push("`ci` is for workflows, but nothing under .github/ changes".to_owned());
            }
        }
        "build" => {
            if !any(&[Kind::Manifest, Kind::Xtask, Kind::Other]) {
                report.errors.push(
                    "`build` is for manifests, dependencies, packaging and xtask, but none changes"
                        .to_owned(),
                );
            }
        }
        // feat, fix, perf, refactor and chore. Documentation and tests come along with any of
        // them, so the other files decide.
        _ if comments => {}
        _ => {
            if any(&[Kind::Code]) {
                if kind == "chore" {
                    report.warnings.push(
                        "`chore` is for what no other type fits, but code changes: is it a \
                         `refactor`?"
                            .to_owned(),
                    );
                }
            } else if any(&[Kind::Other]) {
                // Nothing to tell from.
            } else if any(&[Kind::Ci]) && !any(&[Kind::Manifest, Kind::Xtask]) {
                report
                    .errors
                    .push(format!("only .github/ changes: use `ci`, not `{kind}`"));
            } else if any(&[Kind::Xtask]) && !any(&[Kind::Ci]) {
                report
                    .errors
                    .push(format!("only xtask changes: use `build`, not `{kind}`"));
            } else if any(&[Kind::Manifest, Kind::Xtask]) {
                // Manifests can change what a crate does, by its default features for one.
                report.warnings.push(format!(
                    "no code changes, only manifests, xtask or workflows: is it `build` or `ci` \
                     rather than `{kind}`?"
                ));
            } else if any(&[Kind::Test]) {
                report
                    .errors
                    .push(format!("only tests change: use `test`, not `{kind}`"));
            } else {
                report.errors.push(format!(
                    "only documentation changes: use `docs`, not `{kind}`"
                ));
            }
        }
    }
}

/// Subjects Git writes itself and that never reach `main`, where pull requests are squashed:
/// merges, and commits for `git rebase --autosquash`.
fn is_made_by_git(subject: &str) -> bool {
    [
        "Merge branch ",
        "Merge branches ",
        "Merge remote-tracking branch ",
        "Merge remote-tracking branches ",
        "Merge tag ",
        "Merge commit ",
        "fixup! ",
        "squash! ",
        "amend! ",
    ]
    .iter()
    .any(|start| subject.starts_with(start))
}

/// `git revert` and GitHub's "Revert" button quote the subject they revert.
fn is_revert(subject: &str) -> bool {
    subject.starts_with("Revert \"") || subject.starts_with("Reapply \"")
}

/// Drops the ` (#12)` GitHub adds to a squashed commit's subject.
fn without_pull_request(subject: &str) -> &str {
    subject
        .strip_suffix(')')
        .and_then(|rest| rest.rsplit_once(" (#"))
        .filter(|(_, number)| !number.is_empty() && number.bytes().all(|b| b.is_ascii_digit()))
        .map_or(subject, |(rest, _)| rest)
}

/// Whether a long line of the body is prose. Links, indented code, and trailers naming people
/// (`Co-Authored-By: ...`) stay on one line.
fn can_be_wrapped(line: &str) -> bool {
    let is_trailer = line
        .split_once(": ")
        .is_some_and(|(key, _)| !key.contains(' ') && key.to_ascii_lowercase().ends_with("-by"));
    let is_code = line.starts_with("    ") || line.starts_with('\t');
    !is_trailer && !is_code && !line.contains("://")
}

#[cfg(test)]
mod tests {
    use super::{check_message, check_pull_request};
    use crate::Report;
    use crate::changes::{Change, kind_of};

    fn scopes() -> Vec<String> {
        ["bevy-diavolo", "dialogue", "diavolo", "player", "deps"]
            .map(String::from)
            .to_vec()
    }

    #[track_caller]
    fn accepts(message: &str) {
        accepts_for(message, &[]);
    }

    fn changes(paths: &[&str]) -> Vec<Change> {
        paths
            .iter()
            .map(|path| Change {
                path: (*path).to_owned(),
                kind: kind_of(path),
                comments_only: false,
            })
            .collect()
    }

    #[track_caller]
    fn accepts_for(message: &str, paths: &[&str]) {
        assert_eq!(
            check_message(message, &scopes(), &changes(paths)),
            Report::default(),
            "{message}"
        );
    }

    /// The message has one problem, which mentions `expected`.
    #[track_caller]
    fn refuses(message: &str, expected: &str) {
        refuses_for(message, &[], expected);
    }

    #[track_caller]
    fn refuses_for(message: &str, paths: &[&str], expected: &str) {
        let report = check_message(message, &scopes(), &changes(paths));
        assert!(
            report.errors.len() == 1 && report.errors[0].contains(expected),
            "{message}: {report:?}"
        );
    }

    #[track_caller]
    fn warns_for(message: &str, paths: &[&str], expected: &str) {
        let report = check_message(message, &scopes(), &changes(paths));
        assert!(
            report.errors.is_empty()
                && report.warnings.len() == 1
                && report.warnings[0].contains(expected),
            "{message}: {report:?}"
        );
    }

    #[test]
    fn accepts_messages_that_follow_the_convention() {
        accepts("feat(dialogue): Let a choice's items come from an expression");
        accepts("fix(bevy-diavolo): Offer nothing to select from an expired choice\n");
        accepts("ci: Test on macOS");
        accepts("build(deps): Raise tokio to 1.55.0");
        accepts("feat(dialogue, diavolo): Add a node\n\nWhy it is needed.\n");
        accepts("feat(player)!: Drop it\n\nBREAKING CHANGE: It is gone. Use the other.\n");
    }

    #[test]
    fn refuses_a_subject_of_another_form() {
        refuses("first commit", "expected `<type>");
        refuses("fix:No space", "expected `<type>");
        refuses("feature: Add a node", "`feature` is not a type");
        refuses("Fix: Add a node", "`Fix` is not a type");
        refuses("fix(engine): Add a node", "`engine` is not a scope");
        refuses("fix(): Add a node", "`` is not a scope");
        refuses("fix(dialogue,diavolo): Add a node", "is not a scope");
        refuses("fix(player: Add a node", "not closed");
        refuses("fix(dialogue, diavolo, player): Add a node", "at most two");
        refuses("fix: add a node", "capital");
        refuses("fix: ", "expected `<type>");
        refuses("fix: Add a node.", "period");
        refuses("fix:  Add a node", "one space");
        refuses("feat(deps): Add a node", "raised dependencies");
    }

    #[test]
    fn asks_for_the_imperative() {
        for word in ["Added", "Adds", "Adding", "Fixes", "Made", "Uses"] {
            refuses(&format!("feat: {word} a node"), "imperative");
        }
        for word in ["Add", "Pass", "Embed", "Process", "Bring", "HashSets"] {
            accepts(&format!("feat: {word} a node"));
        }
    }

    #[test]
    fn compares_the_type_with_the_files() {
        let code = "crates/player/src/lib.rs";
        let docs = "docs/releasing.md";
        let test = "crates/player/tests/a.rs";
        let ci = ".github/workflows/ci.yml";
        let xtask = "crates/xtask/src/lib.rs";
        let manifest = "crates/player/Cargo.toml";
        accepts_for("feat: Add x", &[code, docs, test, ci, manifest]);
        accepts_for("docs: Describe x", &[docs, "crates/player/README.md"]);
        accepts_for("test: Cover x", &[test, manifest, "Cargo.lock"]);
        accepts_for("ci: Test x", &[ci, docs]);
        accepts_for("build: Check x", &[xtask, ".githooks/commit-msg"]);
        accepts_for("build(deps): Raise x", &["Cargo.lock"]);
        accepts_for(
            "fix(diavolo): Set x",
            &["crates/diavolo/.cargo/config.toml", code],
        );
        accepts_for("chore: Ignore x", &[".gitignore"]);
        refuses_for("docs: Describe x", &[docs, code], "but crates/player/src");
        refuses_for(
            "docs: Show x",
            &["crates/player/examples/a.rs"],
            "documentation only",
        );
        refuses_for("test: Cover x", &[test, code], "but crates/player/src");
        refuses_for("test: Cover x", &[docs], "none changes");
        refuses_for("ci: Test x", &[code], "nothing under .github/");
        refuses_for("build: Raise x", &[code], "none changes");
        refuses_for("feat: Describe x", &[docs], "use `docs`");
        refuses_for("fix: Cover x", &[test, docs], "use `test`");
        refuses_for("fix: Test x", &[ci], "use `ci`");
        refuses_for("feat: Check x", &[xtask], "use `build`");
        warns_for("feat: Turn on x", &[manifest], "is it `build`");
        warns_for("chore: Tidy x", &[code], "is it a `refactor`");
    }

    #[test]
    fn takes_comments_for_documentation() {
        let mut changes = changes(&["crates/player/src/lib.rs"]);
        changes[0].comments_only = true;
        for message in ["docs(player): Describe x", "refactor: Reword x"] {
            let report = check_message(message, &scopes(), &changes);
            assert_eq!(report, Report::default(), "{message}");
        }
    }

    #[test]
    fn limits_the_subject_without_the_pull_request_number() {
        let longest = format!("fix: {}", "A".repeat(67));
        accepts(&longest);
        accepts(&format!("{longest} (#123)"));
        refuses(&format!("{longest}A"), "73 characters");
        refuses(&format!("{longest} (abc)"), "78 characters");
        refuses("fix: Add a node. (#123)", "period");
    }

    #[test]
    fn checks_the_body() {
        refuses("fix: Add a node\nWhy.", "empty line");
        refuses(&format!("fix: Add\n\n{}", "word ".repeat(15)), "wrap");
        accepts(&format!("fix: Add\n\nSee https://e.org/{}", "a".repeat(72)));
        accepts(&format!("fix: Add\n\n    {}", "code ".repeat(15)));
        accepts(&format!("fix: Add\n\nCo-Authored-By: {}", "a ".repeat(40)));
    }

    #[test]
    fn asks_for_both_marks_of_a_breaking_change() {
        refuses("feat!: Drop it", "BREAKING CHANGE");
        refuses("feat!: Drop it\n\nBREAKING CHANGE: \n", "BREAKING CHANGE");
        refuses(
            "feat: Drop it\n\nBREAKING CHANGE: It is gone.",
            "before the colon",
        );
        refuses(
            "feat!: Drop it\n\nBreaking-change: It is gone.",
            "write the footer",
        );
    }

    #[test]
    fn ignores_what_git_drops() {
        let diff = "a very long line of the diff ".repeat(5);
        accepts(&format!(
            "\nfix: Add\r\n\r\n# Please enter\n{}\n{diff}\n",
            super::SCISSORS
        ));
        refuses("\n# Please enter the commit message\n", "empty");
    }

    #[test]
    fn leaves_the_messages_git_writes() {
        accepts("Merge branch 'main' into fix/expired-choice");
        accepts("fixup! fix: Add a node");
        accepts("Revert \"feat!: Add a node\"\n\nThis reverts commit 0123.\n");
        refuses("Merge the two parsers", "expected `<type>");
    }

    #[test]
    fn checks_what_a_pull_request_becomes() {
        let check = |title, body| check_pull_request(title, body, &scopes(), &[]);
        let long = "word ".repeat(30);
        for (title, body) in [
            ("feat(player): Add it", ""),
            ("feat(player): Add it", long.as_str()),
            (
                "feat(player)!: Drop it",
                "# Why\r\n\r\nBREAKING CHANGE: Use y.\r\n",
            ),
            ("Revert \"feat: Add a node\"", "Reverts #1"),
        ] {
            assert_eq!(check(title, body), Report::default(), "{title}");
        }
        // Not left alone as Git's own, nor left out as a comment.
        for title in [
            "Merge branch 'main' into fix/x",
            "fixup! fix: Add a node",
            "# Title",
            "feat!: Drop it",
            "",
        ] {
            assert!(!check(title, "feat: Add it").errors.is_empty(), "{title}");
        }
    }
}
