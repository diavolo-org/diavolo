//! What is checked before a commit is made, by the `pre-commit` hook in `.githooks`. Only what
//! is quick: Clippy and the tests are left to CI.

use crate::{Report, Result, git};
use std::path::{Path, PathBuf};
use std::process::Command;

/// Checks the commit about to be made in the working tree at `root`.
pub fn check(root: &Path) -> Result<Report> {
    // Fails on a detached HEAD, as during a rebase.
    let branch = git(&["symbolic-ref", "--quiet", "--short", "HEAD"]).ok();
    // Deleted files have nothing to format.
    let staged = git(&[
        "diff",
        "--cached",
        "--name-only",
        "--no-renames",
        "--diff-filter=d",
        "-z",
        "--",
        ":/*.rs",
    ])?;
    // Compared as the file system has them: rustfmt may write a path in another way.
    let real = |path: PathBuf| path.canonicalize().unwrap_or(path);
    let staged: Vec<(&str, PathBuf)> = staged
        .split_terminator('\0')
        .map(|path| (path, real(root.join(path))))
        .collect();
    let unformatted = if staged.is_empty() {
        Vec::new()
    } else {
        unformatted(root)?.into_iter().map(real).collect()
    };
    Ok(report(
        branch.as_deref().map(str::trim),
        &staged,
        &unformatted,
    ))
}

/// `staged` has each file as Git names it, and where it is.
fn report(branch: Option<&str>, staged: &[(&str, PathBuf)], unformatted: &[PathBuf]) -> Report {
    let mut report = Report::default();
    if branch == Some("main") {
        report.warnings.push(
            "this commit is made on main, which changes reach by pull request: \
             `git switch -c <type>/<description>` moves to a branch"
                .into(),
        );
    }
    for (name, path) in staged {
        if unformatted.contains(path) {
            report.errors.push(format!(
                "{name} is not formatted: run `cargo fmt --all`, and stage it again"
            ));
        }
    }
    report
}

/// The files of the workspace at `root` that `cargo fmt` would change. It reads the working
/// tree, so a file staged in part is judged by all of it.
fn unformatted(root: &Path) -> Result<Vec<PathBuf>> {
    let output = Command::new("cargo")
        .args(["fmt", "--all", "--", "--check", "--files-with-diff"])
        .current_dir(root)
        .output()
        .map_err(|e| format!("cannot run cargo fmt: {e}"))?;
    let files: Vec<PathBuf> = String::from_utf8_lossy(&output.stdout)
        .lines()
        .map(PathBuf::from)
        .collect();
    // It also fails when it finds such files, but then it names them.
    if !output.status.success() && files.is_empty() {
        return Err(format!(
            "cargo fmt: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        )
        .into());
    }
    Ok(files)
}

#[cfg(test)]
mod tests {
    use super::report;
    use crate::Report;
    use std::path::PathBuf;

    #[test]
    fn warns_about_commits_on_main_only() {
        let on_main = report(Some("main"), &[], &[]);
        assert_eq!((on_main.warnings.len(), on_main.errors.len()), (1, 0));
        for branch in [Some("feat/main"), None] {
            assert_eq!(report(branch, &[], &[]), Report::default());
        }
    }

    #[test]
    fn refuses_unformatted_files_that_are_staged() {
        let path = |name: &str| PathBuf::from("/repo").join(name);
        let staged = [("src/a.rs", path("src/a.rs"))];
        assert_eq!(
            report(None, &staged, &[path("src/b.rs")]),
            Report::default()
        );
        let found = report(None, &staged, &[path("src/a.rs")]);
        assert_eq!((found.warnings.len(), found.errors.len()), (0, 1));
    }
}
