//! Tasks of this repository, run as `cargo xtask <task>`: checking commits, pull
//! requests, branch names and the language of comments and documentation against
//! `CONTRIBUTING.md`.

use std::error::Error;
use std::process::{Command, Stdio};

pub mod branch;
pub mod changes;
pub mod commit;
pub mod language;
pub mod pre_commit;

pub type Result<T> = std::result::Result<T, Box<dyn Error>>;

/// The types of a change, which start a commit's subject and a topic branch's name.
pub const TYPES: [&str; 9] = [
    "feat", "fix", "perf", "refactor", "test", "docs", "build", "ci", "chore",
];

/// What a check found.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Report {
    /// What is sure to break a rule.
    pub errors: Vec<String>,
    /// What only looks like it, and is let through.
    pub warnings: Vec<String>,
}

/// The output of a Git command, which is given no input.
pub fn git(args: &[&str]) -> Result<String> {
    let output = Command::new("git")
        .args(args)
        .stdin(Stdio::null())
        .output()
        .map_err(|e| format!("cannot run git: {e}"))?;
    if !output.status.success() {
        return Err(format!(
            "git {}: {}",
            args.join(" "),
            String::from_utf8_lossy(&output.stderr).trim()
        )
        .into());
    }
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}
