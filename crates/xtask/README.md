# xtask

Tasks of this repository, run as `cargo xtask <task>` (an alias in `.cargo/config.toml`). The
crate is not published.

| Task | What it does |
|---|---|
| `pre-commit` | Checks that staged Rust files are formatted, and warns about a commit on `main`, as the `pre-commit` hook does |
| `check-commit <file>` | Checks a commit message, and its type against the staged files, as the `commit-msg` hook does |
| `check-pull-request --title <title> [--body <description>] [--base <commit>]` | Checks a pull request the same way, as CI does; what it goes into is `origin/main` by default |
| `check-branch [name]` | Checks a branch name; the current branch's by default |
| `check-language` | Checks that comments and documentation are in English, as CI does |
| `install-hooks` | Makes Git run the hooks in `.githooks` in this clone |

The conventions themselves are in
[CONTRIBUTING.md](https://github.com/diavolo-org/diavolo/blob/main/CONTRIBUTING.md). Change them
there and here together.
