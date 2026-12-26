# Contributing

## After cloning

You need [rustup](https://rustup.rs/), and the C toolchain it asks for. Then, in the clone, once:

```sh
# The Rust version and components in rust-toolchain.toml, leaving rustup itself as it is
rustup toolchain install --no-self-update
# Git checks each commit and its message from now on
cargo xtask install-hooks
# Everything builds and passes
cargo test --workspace
```

The hook setting is kept in the clone's own Git configuration, so each new clone needs it again;
worktrees of the clone share it.

Only for some work:

- **`bevy-diavolo`'s example**, on Linux: the system packages listed in
  [`ci.yml`](.github/workflows/ci.yml). Clippy as CI runs it builds the example too.
- **Checking `diavolo` for the web**: `rustup target add wasm32-unknown-unknown`.

The commands CI runs are in [What CI checks](#what-ci-checks).

## Commit messages

Commits follow [Conventional Commits](https://www.conventionalcommits.org/), with the crate as
the scope:

```text
feat(dialogue): Let a choice's items come from an expression
fix(player): Offer nothing to select from an expired choice
ci: Test on macOS
```

- **Type**: what kind of change it is, for whoever uses the crate:
  - `feat`: something new
  - `fix`: a defect corrected
  - `perf`: faster or smaller, otherwise the same
  - `refactor`: code changed, behavior not
  - `test`: tests only
  - `docs`: documentation only
  - `build`: manifests, dependencies, packaging and `xtask`
  - `ci`: workflows, their scripts, and Dependabot's settings
  - `chore`: anything else
- **Scope**: the crate's directory under `crates/` (`dialogue`, `bevy-diavolo`, ...), or
  `deps` for raised dependencies (`build(deps)`). When a commit changes several crates, name
  the one it is about, or two (`feat(dialogue, diavolo): ...`). Leave the scope out when the
  change belongs to no crate or to the whole workspace.
- **Breaking changes**: `!` before the colon (`feat(player)!: ...`), and a `BREAKING CHANGE:`
  footer saying what breaks and what to do about it.
- **After the colon**: the imperative, starting with a capital and without a final period. The
  whole subject stays within 72 characters, without the ` (#12)` GitHub adds.
- **Body**: when the subject does not make it clear, why the change is made, wrapped at 72.

Types are there for reading the history. Versions and the changelog are decided and written by
hand, not drawn from commits.

Pull requests are squashed into one commit, with their title as its subject and their
description as its body: a `BREAKING CHANGE:` footer goes in the description, which need not be
wrapped. CI checks both by the same rules.

Two [hooks](#after-cloning) check each commit:

- **`pre-commit`** refuses staged Rust files that are not formatted, and warns about a commit
  made on `main`.
- **`commit-msg`** checks the message, and that its type fits the files changed: `docs` with code
  in it is refused, for one. What it is sure of stops the commit, what it only suspects is a
  warning. Merges, reverts and `fixup!` commits keep the message Git gives them. A refused
  message is not lost: the hook prints the command that opens it again.

They go by the endings of words and the paths of files, so they can be wrong:
`git commit --no-verify` skips both. CI cannot be skipped so: reword the title, or correct the
rule in [`crates/xtask`](crates/xtask).

## Language

Comments and documentation are in English. Text that has to be in another language, such as an
example of a translation, is marked with the reason, in a comment above it:

```md
<!-- allow-non-english: shows a translated message -->
```

It covers the lines up to the next blank one, and all of a code block that starts there. In
other files, write it as a comment of theirs: `// allow-non-english: ...`.

`cargo xtask check-language` refuses other scripts, such as Japanese or Cyrillic, without it. It
cannot tell languages in the Latin script from English: reviewers look for those.

In Rust files it only reads comments. Clippy refuses strings with anything but ASCII: write those
characters as escapes (`"\u{b7}"`), or, where that would be hard to read, put
`#[expect(clippy::non_ascii_literal, reason = "...")]` on the item. Names are ASCII only.

## Branches

Development is trunk-based: one long-lived branch, `main`, and short-lived topic branches. There
is no `develop` branch, and no release branch until an older line needs one.

```text
main           o---o---o---o---o---o    each o is one squashed pull request
                       |
                    v0.1.0
                       |
release/v0.1           +---o            made only when 0.1 needs a fix
                           |            that main can no longer release
                        v0.1.1
```

- **`main`** is where development happens, and what releases are made from. It always passes
  CI.
- **Topic branches** start from `main` and come back through a pull request, merged by squash:
  one pull request becomes one commit, which a fix can be cherry-picked from whole. The pull
  request's title follows [Commit messages](#commit-messages), since it becomes the commit's
  subject. The branch is deleted once merged.
- **Topic branches are kept short**: a large change is split into pull requests that each leave
  `main` passing CI and fit to release, since the next release takes whatever is there. When
  `main` has moved on, rebase the branch or merge `main` into it, as you like: squashing drops
  the difference.
- **A breaking change** is merged only once the next release from `main` is meant to be one that
  may break (see [Versions](docs/releasing.md#versions)). Until then its pull request waits.
- **A topic branch's name** is `<type>/<description>` (`fix/expired-choice`): a type from
  [Commit messages](#commit-messages), then lowercase letters and digits in words joined by
  `-`, or `.` in a version (`build/release-0.0.1`). A branch a tool named otherwise is
  renamed before its pull request is opened (`git branch -m`), except by GitHub's "Revert"
  button, whose `revert-<number>-<branch>` is kept. CI checks the name, except on a fork and
  for Dependabot; `cargo xtask check-branch` does so before pushing. GitHub refuses a new branch
  that does not start with a type.
- **`release/v<major>.<minor>`** (`release/v0.1`) exists only for a line of versions that needs
  a fix after `main` has moved on to the next (see
  [Fixing an older line](docs/releasing.md#fixing-an-older-line)). These branches are kept, and
  never merged into `main` or from it: fixes are cherry-picked from `main`. Topic branches for
  one start from it, and their pull requests go into it.
- **Tags** `v<version>` are made by the release workflow, never by hand.

## Changelog

[`CHANGELOG.md`](CHANGELOG.md) is written by hand, in the pull request that makes the change,
under `## Unreleased`: `Added`, `Changed`, `Fixed`, `Removed`, each entry naming its crate. It
is for people using the crates, so a change they cannot tell needs no entry. These always have
one:

- a breaking change to a crate's API, and what to do about it
- a new [format version](crates/dialogue/README.md#format-version) of dialogue files, with its
  number, and while that is the draft `0.0`, any change to the format that can break a file
- a raised `rust-version`
- a raised dependency whose types are part of a crate's API, such as `bevy` in `bevy-diavolo`,
  whose README lists the versions that go together

Nothing in CI asks for an entry.

## What CI checks

[`ci.yml`](.github/workflows/ci.yml) runs on every pull request and every push to `main` or a
release branch. A pull request is merged only once all of these pass; GitHub holds everyone but
administrators to it. The same commands run locally:

| Job | Command |
|---|---|
| Lint | `cargo fmt --all --check` |
| | `cargo clippy --workspace --all-targets --features bevy-diavolo/examples --locked -- -D warnings` |
| | `cargo xtask check-language` |
| Test, on Linux, Windows and macOS | `cargo test --workspace --locked` |
| Check wasm and packages | `cargo check --target wasm32-unknown-unknown --locked`, in `crates/diavolo` (after `rustup target add wasm32-unknown-unknown`) |
| | `cargo package --workspace --locked` (`--allow-dirty` with uncommitted changes) |
| Check dependencies | `cargo deny --locked check bans licenses sources` |
| | `bash .github/scripts/check-crates.sh` |
| Lint workflows | `actionlint` and `zizmor .github` |
| Conventions, on pull requests | `cargo xtask check-pull-request --title "<title>" --body "<description>"` (`--base` when it does not go into `main`) |
| | `cargo xtask check-branch` |

- **Conventions** is a workflow of its own,
  [`conventions.yml`](.github/workflows/conventions.yml), which also runs when the title or
  description is edited. It skips Dependabot's pull requests. The checks are in
  [`crates/xtask`](crates/xtask).
- **The `examples` feature** is given to Clippy because `bevy-diavolo`'s example is not built
  without it. On Linux it needs the system packages listed in `ci.yml`.
- **`cargo deny`** reads [`deny.toml`](deny.toml): permissive licenses and crates.io only.
- **Security advisories** are checked apart, by
  [`advisories.yml`](.github/workflows/advisories.yml) (`cargo deny --locked check
  advisories`): daily, and when `Cargo.lock` or `deny.toml` changes. A new advisory would
  otherwise fail every pull request, whatever it changes. One that cannot be fixed yet is
  ignored in `deny.toml` with the reason it does not apply.
- **The Rust version** is pinned in [`rust-toolchain.toml`](rust-toolchain.toml), which rustup
  follows by itself. `rust-version` in `Cargo.toml` is raised in the same commit.
- **Dependabot** opens weekly pull requests for the actions, pinned by commit SHA, and the
  Cargo dependencies. The actionlint image, the zizmor version and cargo-deny are raised by
  hand.
