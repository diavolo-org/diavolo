# Releasing

A release publishes every crate of the workspace to crates.io, except `xtask` and `face-tag`,
which have `publish = false`, tags the commit `v<version>`, and makes a GitHub release of the
version's changelog section. There are no binaries: the `diavolo` command is installed with
`cargo install diavolo-cli`.

## Versions

- **One version for every published crate**, in `[workspace.package]`. They are released
  together, even those that did not change.
- **Semantic versioning, as Cargo reads it**:
  - before 0.1, any 0.0.x may break anything
  - from 0.1, a minor release (0.1 to 0.2) may break, and a patch release (0.1.0 to 0.1.1)
    may not
  - from 1.0, only a major release may break
- **A raised dependency can break too**: when its types are part of a crate's API, such as
  `bevy` in `bevy-diavolo`, moving to a version of it that breaks is a breaking change here.
- **Raising `rust-version`** is not one: Cargo keeps giving an older Rust the last version that
  supports it.

### The format version is another number

Dialogue files declare a [format version](../crates/dialogue/README.md#format-version)
(`version: '0.0'`), which says what the file may contain. It is versioned apart from the
crates:

- It is raised by the change that changes the format, not by a release. Releasing the crates
  does not raise it, and neither does reaching crate version 1.0.
- It is `0.0` for now: a draft, which changes without being raised. Each change to it that can
  break a file has a changelog entry, which says so first when a file would still be read but
  mean something else. Whether it becomes `1.0` is decided before crate version 0.1.0. If it
  becomes `0.1` instead, `FormatVersion` has to stop reading earlier MINORs of MAJOR 0 first.
- Never tell from a crate version which files it reads. The changelog says which release
  brought a format version.
- What it asks of the release that brings it:

| Format | Crates |
|---|---|
| Unchanged | Any release |
| Draft `0.0` changed | Any 0.0.x; from 0.1, a release that may break |
| New MINOR: files made for the old one still read the same | A minor release, or any 0.0.x: a patch release only fixes |
| New MAJOR: a file may mean something else | A release that may break |

## Making a release

1. **Prepare**, in a pull request into `main` titled `build: Release <version>`:
   - in `Cargo.toml`, raise `version` in `[workspace.package]` and in the workspace's own
     crates under `[workspace.dependencies]` (`check-crates.sh` compares them)
   - run `cargo update --workspace`, so that `Cargo.lock` follows
   - in `CHANGELOG.md`, turn `## Unreleased` into `## <version> - <YYYY-MM-DD>`, and open a new
     `## Unreleased` above it. `git log v<last version>..HEAD` serves as the list to check it
     against
2. **Merge** it, and wait for CI to pass on `main`.
3. **Try it**: in Actions, Release, "Run workflow" on `main` with `dry-run`, the default. It
   builds every crate as crates.io would get it, and publishes nothing.
4. **Release**: run it again with `release`, and approve the `release` environment when asked.

The workflow takes the version from `Cargo.toml`, so what is released and what was built cannot
differ. It refuses to start unless:

- it runs on `main`, or on the line's release branch when there is one
- CI passed on that commit, on its push to that branch
- the tag `v<version>` does not exist
- the changelog has a section for the version
- crates.io does not have the version from another commit

It is started by hand rather than by pushing a tag, since a pushed tag exists before anything is
built, and has to be deleted when the build fails. Here the tag is made last: it only exists for
a version that is wholly on crates.io.

### When it fails part way

Use "Re-run failed jobs". A version cannot be published twice, so crates already on crates.io are
skipped, once it is checked that they were packaged from the same commit. crates.io limits how
fast crates are published; a run stopped by that is run again later the same way.

If the commit itself has to change, the version is spent: raise the patch version (or the next
0.0.x) and release that.

### When a release is broken

Published versions are never replaced. Yank the version, for every crate, and fix it in a new
release:

```sh
cargo yank --version <version> <crate>
```

Yanked versions still build for whoever has them in `Cargo.lock`.

## Fixing an older line

A line is `<major>.<minor>`. The newest is fixed on `main`, until `main` has a change that a patch
release of it may not bring (see [Versions](#versions)): from then on it is an older line too,
even if the next is not released yet. An older line is fixed only for a serious defect or a
vulnerability, and gets its branch then:

1. Make `release/v<major>.<minor>` from the line's last tag, and push it.
2. Fix `main` first, so that the next line never lacks the fix. Then bring it over with
   `git cherry-pick -x`, on a topic branch made from the release branch, in a pull request into
   the release branch. Put the `(cherry picked from commit ...)` line in its description, which
   becomes the commit's body. When `main` does not need the fix, the body says why instead.
3. Raise the patch version and write the changelog as above, in a pull request into the release
   branch. Copy the changelog section to `main`.
4. Run the Release workflow on the release branch.

Before 0.1 there are no older lines: a defect of 0.0.1 is fixed in 0.0.2. Workflows run as they
are on the branch, and the daily advisory check and Dependabot look at `main` alone.

## A release with a new crate

The workflow publishes with crates.io's trusted publishing, which is set up for crates that
exist. A version that brings a new crate is therefore published by hand, whole, since the other
crates may depend on the new one. 0.0.1, the first release, was made this way. Check these steps
against crates.io's documentation when doing them.

1. Prepare and merge the release as [above](#making-a-release), and try it with `dry-run`.
2. On crates.io, create an API token with the scopes `publish-new` and `publish-update`, limited
   to `diavolo*` and `bevy-diavolo` (and the new crate, if its name is neither), that expires the
   next day. Do not store it.
3. From a clean checkout of the commit CI passed on, with the token in `CARGO_REGISTRY_TOKEN`,
   run `cargo publish --workspace --locked`. crates.io
   [limits](https://crates.io/docs/rate-limits) how fast crates are published, new ones above
   all: if it stops, wait, and run it again with `--exclude` for each crate already published.
4. Revoke the token.
5. For each new crate on crates.io, add a trusted publisher: GitHub, `diavolo-org/diavolo`,
   workflow `release.yml`, environment `release`. Add a team of the organization as an owner, so
   that the crate does not depend on one account.
6. Run the Release workflow with `release` on the same commit, before anything else is merged. It
   finds every crate published, and only makes the tag and the GitHub release.

## Setting up the repository

Made by hand, once, in the repository's settings:

- **Environment `release`**: deployment branches `main` and `release/v*`, and the maintainer as
  required reviewer, with "Prevent self-review" off while there is only one. It needs no secrets.
- **Rulesets**:
  - `main` and `release/*`: deleting and force pushes blocked, with an empty bypass list
  - `main` and `release/*`: changes come through a pull request approved by a
    [code owner](../.github/CODEOWNERS), with administrators on the bypass list, since a lone
    maintainer cannot approve their own
  - `main` and `release/*`: every job of `ci.yml`, and `Conventions`, has to pass, with
    administrators on the bypass list here too: GitHub only lets them merge without the approval
    above when they can bypass every rule that asks something of the pull request. So that merge
    does not wait for CI either: look that it passed first. Jobs are required by name: change the
    ruleset when one is added, renamed or removed, or pull requests wait for a check that never
    comes
  - `release/*`: creating restricted to administrators
  - every other branch: creating blocked unless it is named by a type of change, by Dependabot or
    by the "Revert" button, with an empty bypass list
  - every tag: updating and deleting blocked, with an empty bypass list. Creating is not
    restricted, since the release workflow does it
- **Pull requests**: squash merging only, with the pull request's title and description as the
  default commit message, and head branches deleted once merged.
- **Actions**: workflow permissions read-only by default. The workflows ask for more per job.
- **Secret scanning** and push protection on.
- **Immutable releases** on.
