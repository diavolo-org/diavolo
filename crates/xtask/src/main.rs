use clap::{Parser, Subcommand};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::{env, fs, io};
use xtask::{Report, Result, branch, changes, commit, language, pre_commit};

/// Tasks of this repository. The conventions checked are in CONTRIBUTING.md.
#[derive(Parser)]
#[command(name = "cargo xtask")]
struct Cli {
    #[command(subcommand)]
    task: Task,
}

#[derive(Subcommand)]
enum Task {
    /// Check a commit message, and its type against the staged files
    CheckCommit {
        /// File holding the message, as Git gives it to the commit-msg hook
        file: PathBuf,
    },
    /// Check a pull request's title and description, which become the message of its squashed
    /// commit, and its type against the files changed
    CheckPullRequest {
        #[arg(long, allow_hyphen_values = true)]
        title: String,
        /// The description
        #[arg(long, default_value = "", allow_hyphen_values = true)]
        body: String,
        /// What the pull request goes into: the changes are those of HEAD since it left this
        #[arg(long, default_value = "origin/main")]
        base: String,
    },
    /// Check that staged Rust files are formatted, and warn about a commit on main, as the
    /// pre-commit hook does
    PreCommit,
    /// Check a branch name
    CheckBranch {
        /// The current branch by default
        name: Option<String>,
    },
    /// Check that comments and documentation are in English, in every file Git does not ignore
    CheckLanguage,
    /// Make Git run the hooks in .githooks in this clone
    InstallHooks,
}

fn main() -> ExitCode {
    match run(Cli::parse().task) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::FAILURE
        }
    }
}

fn run(task: Task) -> Result<()> {
    match task {
        Task::CheckCommit { file } => {
            // Lossy: the message may be in another encoding (i18n.commitEncoding).
            let message =
                fs::read(&file).map_err(|e| format!("cannot read {}: {e}", file.display()))?;
            let report = commit::check_message(
                &String::from_utf8_lossy(&message),
                &scopes()?,
                &changes::staged_changes()?,
            );
            finish(&report, "commit message")?;
        }
        Task::CheckPullRequest { title, body, base } => {
            let report = commit::check_pull_request(
                &title,
                &body,
                &scopes()?,
                &changes::changes_since(&base)?,
            );
            finish(&report, "title or description of the pull request")?;
        }
        Task::PreCommit => {
            let root = PathBuf::from(git(&["rev-parse", "--show-toplevel"])?);
            finish(&pre_commit::check(&root)?, "commit")?;
        }
        Task::CheckBranch { name } => {
            let name = match name {
                Some(name) => name,
                None => git(&["symbolic-ref", "--short", "HEAD"])?,
            };
            branch::check(&name).map_err(|problem| {
                format!("the branch name `{name}` does not follow CONTRIBUTING.md: {problem}")
            })?;
        }
        Task::CheckLanguage => {
            let problems = check_language()?;
            if !problems.is_empty() {
                return Err(format!(
                    "comments and documentation are in English (see CONTRIBUTING.md). Translate \
                     these, or, if they have to be in another language, write \
                     `{} <reason>` in a comment above them:\n- {}",
                    language::MARKER,
                    problems.join("\n- ")
                )
                .into());
            }
        }
        Task::InstallHooks => {
            // Another directory is someone's own setup, which this would switch off.
            let current = git(&["config", "--default", "", "--get", "core.hooksPath"])?;
            if !current.is_empty() && current != HOOKS {
                return Err(format!(
                    "core.hooksPath is already `{current}`: unset it first, or call \
                     the hooks in {HOOKS} from there"
                )
                .into());
            }
            // Relative, so that each worktree runs the hooks it has checked out.
            git(&["config", "--local", "core.hooksPath", HOOKS])?;
            println!("Git now runs the hooks in {HOOKS}");
        }
    }
    Ok(())
}

const HOOKS: &str = ".githooks";

/// The lines that are not in English, as `<file>:<line>: <text>`, in the files of the working
/// tree: tracked ones, and new ones that are not ignored.
fn check_language() -> Result<Vec<String>> {
    let root = PathBuf::from(git(&["rev-parse", "--show-toplevel"])?);
    let files = git(&[
        "ls-files",
        "--cached",
        "--others",
        "--exclude-standard",
        "--deduplicate",
        "--full-name",
        "-z",
        "--",
        ":/",
    ])?;
    let mut problems = Vec::new();
    for path in files.split_terminator('\0') {
        let bytes = match fs::read(root.join(path)) {
            Ok(bytes) => bytes,
            // Deleted, but not staged as such.
            Err(e) if e.kind() == io::ErrorKind::NotFound => continue,
            Err(e) => return Err(format!("cannot read {path}: {e}").into()),
        };
        // Anything else is not text.
        let Ok(text) = String::from_utf8(bytes) else {
            continue;
        };
        for (line, content) in language::check(&text, path.ends_with(".rs")) {
            problems.push(format!("{path}:{line}: {content}"));
        }
    }
    Ok(problems)
}

/// What a scope may name: the crates' directories, and `deps`.
fn scopes() -> io::Result<Vec<String>> {
    let crates = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    let mut scopes = Vec::new();
    for entry in fs::read_dir(crates)? {
        let entry = entry?;
        if entry.path().join("Cargo.toml").is_file() {
            scopes.push(entry.file_name().to_string_lossy().into_owned());
        }
    }
    scopes.sort();
    scopes.push("deps".into());
    Ok(scopes)
}

/// The output of a Git command, without the line break at its end.
fn git(args: &[&str]) -> Result<String> {
    Ok(xtask::git(args)?.trim().to_owned())
}

/// Prints what `report` found, and fails if `what` breaks a rule.
fn finish(report: &Report, what: &str) -> Result<()> {
    for warning in &report.warnings {
        // GitHub shows a line written so on the page of the run.
        if env::var_os("GITHUB_ACTIONS").is_some() {
            println!("::warning::{warning}");
        } else {
            eprintln!("warning: {warning}");
        }
    }
    if report.errors.is_empty() {
        return Ok(());
    }
    Err(format!(
        "the {what} does not follow CONTRIBUTING.md:\n- {}",
        report.errors.join("\n- ")
    )
    .into())
}
