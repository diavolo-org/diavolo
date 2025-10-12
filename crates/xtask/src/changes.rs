//! What a commit or a pull request changes, as far as the type of its message can be told from
//! it.

use crate::{Result, git};

/// What a changed file is, as far as the type of a commit goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Docs,
    Test,
    Ci,
    Xtask,
    /// Manifests, lockfiles, and the settings of Cargo and the toolchain.
    Manifest,
    Code,
    /// Says nothing about the type: examples, and files such as `.gitignore`.
    Other,
}

/// A file the commit changes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Change {
    pub path: String,
    pub kind: Kind,
    /// Only comments and blank lines change.
    pub comments_only: bool,
}

/// What the file at `path` is, by its path alone.
pub(crate) fn kind_of(path: &str) -> Kind {
    let parts: Vec<&str> = path.split('/').collect();
    let name = parts[parts.len() - 1];
    let in_crate = |directory| parts[0] == "crates" && parts.get(2) == Some(&directory);
    if parts[0] == ".github" {
        Kind::Ci
    } else if in_crate("tests") {
        Kind::Test
    } else if in_crate("examples") || in_crate("assets") {
        // The assets are those of the examples.
        Kind::Other
    } else if parts[0] == "docs" || name.ends_with(".md") || name.starts_with("LICENSE") {
        Kind::Docs
    } else if path.starts_with("crates/xtask/") {
        Kind::Xtask
    } else if parts.contains(&".cargo")
        || [
            "Cargo.toml",
            "Cargo.lock",
            "build.rs",
            "deny.toml",
            "rust-toolchain.toml",
        ]
        .contains(&name)
    {
        Kind::Manifest
    } else if parts[0] == "crates" {
        Kind::Code
    } else {
        Kind::Other
    }
}

/// One file of a diff.
struct FileDiff {
    path: String,
    /// Lines removed and added, without their `-` or `+`.
    lines: Vec<String>,
    /// First and last line of each hunk in the new file, counted from 1.
    hunks: Vec<(usize, usize)>,
    /// Has content to look at: not binary, nor only a change of mode.
    text: bool,
}

/// Reads the output of the `git diff` in [`changes`].
fn parse_diff(diff: &str) -> Vec<FileDiff> {
    let mut files: Vec<FileDiff> = Vec::new();
    let mut in_hunk = false;
    for line in diff.lines() {
        // No line of a hunk starts so: they all start with `+`, `-` or `\`.
        if let Some(paths) = line.strip_prefix("diff --git ") {
            // `a/<path> b/<path>`, the same path twice since renames are not looked for.
            let length = paths.len().saturating_sub("a/ b/".len()) / 2;
            files.push(FileDiff {
                path: paths.get(2..2 + length).unwrap_or(paths).to_owned(),
                lines: Vec::new(),
                hunks: Vec::new(),
                text: false,
            });
            in_hunk = false;
        } else if let Some(file) = files.last_mut() {
            if let Some(hunk) = line.strip_prefix("@@ ") {
                in_hunk = true;
                file.text = true;
                // `-<start>,<count> +<start>,<count> @@`, a count of 1 being left out.
                let range = hunk
                    .split_whitespace()
                    .find_map(|part| part.strip_prefix('+'))
                    .unwrap_or_default();
                let (start, count) = range.split_once(',').unwrap_or((range, "1"));
                let start: usize = start.parse().unwrap_or(0);
                let count: usize = count.parse().unwrap_or(0);
                file.hunks.push((start, start + count.saturating_sub(1)));
            } else if in_hunk && let Some(content) = line.strip_prefix(['+', '-']) {
                file.lines.push(content.to_owned());
            }
        }
    }
    files
}

impl FileDiff {
    fn comments_only(&self) -> bool {
        let markers: &[&str] = match self.path.rsplit('.').next() {
            Some("rs") => &["//"],
            Some("toml" | "yml" | "yaml" | "sh") => &["#"],
            _ => return false,
        };
        self.text
            && self.lines.iter().all(|line| {
                let line = line.trim_start();
                // A shebang is not a comment.
                line.is_empty()
                    || (!line.starts_with("#!") && markers.iter().any(|m| line.starts_with(m)))
            })
    }

    /// Whether every hunk is in the test module of `source`, the file as committed.
    fn in_test_module(&self, source: &str) -> bool {
        let lines: Vec<&str> = source.lines().collect();
        let Some(module) = lines.windows(2).position(|pair| {
            pair[0] == "#[cfg(test)]" && pair[1].starts_with("mod ") && pair[1].ends_with('{')
        }) else {
            return false;
        };
        let Some(length) = lines[module..].iter().position(|&line| line == "}") else {
            return false;
        };
        // Counted from 1, and with the blank line above, which is added with the module.
        let first = if module > 0 && lines[module - 1].is_empty() {
            module
        } else {
            module + 1
        };
        let last = module + length + 1;
        self.text
            && self
                .hunks
                .iter()
                .all(|&(start, end)| start >= first && end <= last)
    }
}

/// The files the commit being made changes, from the index.
pub fn staged_changes() -> Result<Vec<Change>> {
    changes(&["--cached", &base()?], "")
}

/// The files that change in `HEAD` since it left `base`.
pub fn changes_since(base: &str) -> Result<Vec<Change>> {
    changes(&[&format!("{base}...HEAD")], "HEAD")
}

/// The files `git diff <compared>` tells of. `new` is where their new content is, as in
/// `git show <new>:<path>`: a commit, or nothing for the index.
fn changes(compared: &[&str], new: &str) -> Result<Vec<Change>> {
    let mut args = vec![
        "-c",
        "core.quotePath=false",
        "diff",
        "--no-renames",
        "--no-color",
        "--no-ext-diff",
        "--no-textconv",
        "--src-prefix=a/",
        "--dst-prefix=b/",
        "--unified=0",
        "--inter-hunk-context=0",
    ];
    args.extend(compared);
    args.push("--");
    parse_diff(&git(&args)?)
        .into_iter()
        .map(|file| {
            let mut kind = kind_of(&file.path);
            let comments_only = file.comments_only();
            if matches!(kind, Kind::Code | Kind::Xtask)
                && !comments_only
                && file.path.ends_with(".rs")
                // A deleted file has no new source, and is not a change to its tests.
                && let Ok(source) = git(&["show", &format!("{new}:{}", file.path)])
                && file.in_test_module(&source)
            {
                kind = Kind::Test;
            }
            Ok(Change {
                path: file.path,
                kind,
                comments_only,
            })
        })
        .collect()
}

/// The commit the one being made is compared with: `HEAD`, or its parent when amending.
fn base() -> Result<String> {
    let parent_of = |commit: &str| -> Result<String> {
        match git(&["rev-parse", "--verify", "--quiet", commit]) {
            Ok(hash) => Ok(hash.trim().to_owned()),
            // The first commit: compared with the empty tree.
            Err(_) => Ok(git(&["hash-object", "-t", "tree", "--stdin"])?
                .trim()
                .to_owned()),
        }
    };
    // Git does not tell the hook that it is amending, but an amended commit keeps its author
    // date, which git passes on as `@<seconds> <zone>`.
    let amending = std::env::var("GIT_AUTHOR_DATE").is_ok_and(|date| {
        git(&["log", "-1", "--format=%ad", "--date=raw"])
            .is_ok_and(|head| head.trim() == date.trim_start_matches('@'))
    });
    parent_of(if amending { "HEAD^" } else { "HEAD" })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn diffs() {
        let files = parse_diff(
            "diff --git a/crates/a b/x.rs b/crates/a b/x.rs\nindex 1..2 100644\n\
             --- a/crates/a b/x.rs\n+++ b/crates/a b/x.rs\n\
             @@ -3,0 +4,2 @@ fn x() {\n+/// Doc\n+\n@@ -9 +11 @@\n--- old\n+// new\n\
             diff --git a/y.png b/y.png\nBinary files a/y.png and b/y.png differ\n",
        );
        assert_eq!(files[0].path, "crates/a b/x.rs");
        assert_eq!(files[0].lines, ["/// Doc", "", "-- old", "// new"]);
        assert_eq!(files[0].hunks, [(4, 5), (11, 11)]);
        assert!(!files[0].comments_only());
        assert_eq!(files[1].path, "y.png");
        assert!(!files[1].comments_only());

        let docs = parse_diff("diff --git a/x.rs b/x.rs\n@@ -1 +1 @@\n-    // a\n+    //! b\n");
        assert!(docs[0].comments_only());
    }

    #[test]
    fn test_modules() {
        let source = "fn a() {}\n\n#[cfg(test)]\nmod tests {\n    // ...\n}\nfn b() {}\n";
        let file = |hunks: &[(usize, usize)]| FileDiff {
            path: "x.rs".to_owned(),
            lines: Vec::new(),
            hunks: hunks.to_vec(),
            text: true,
        };
        assert!(file(&[(5, 5)]).in_test_module(source));
        assert!(file(&[(2, 6)]).in_test_module(source));
        assert!(!file(&[(1, 1), (5, 5)]).in_test_module(source));
        assert!(!file(&[(7, 7)]).in_test_module(source));
        assert!(!file(&[(5, 7)]).in_test_module(source));
        assert!(!file(&[(5, 5)]).in_test_module("fn a() {}\n"));
    }
}
