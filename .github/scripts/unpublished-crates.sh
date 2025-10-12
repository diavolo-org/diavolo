#!/usr/bin/env bash
# Prints the workspace's crates that crates.io does not have at the given version yet, one
# per line. A crate it does have must have been packaged from the given commit: otherwise the
# version can no longer be that commit's, and this fails.
#
# usage: unpublished-crates.sh <version> <commit>
set -euo pipefail

version=$1
commit=$2
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

crates=$(cargo metadata --no-deps --locked --format-version 1 |
  jq -r '.packages[] | select(.publish != []) | .name' | tr -d '\r')

for crate in $crates; do
  # The path of a crate in the index: https://doc.rust-lang.org/cargo/reference/registry-index.html
  case ${#crate} in
    1 | 2) path="${#crate}/$crate" ;;
    3) path="3/${crate:0:1}/$crate" ;;
    *) path="${crate:0:2}/${crate:2:2}/$crate" ;;
  esac
  status=$(curl --proto '=https' -sS --retry 3 -o "$work/index" -w '%{http_code}' \
    "https://index.crates.io/$path")
  case $status in
    200) ;;
    404 | 410 | 451)
      echo "$crate"
      continue
      ;;
    *)
      echo "::error::crates.io's index answered $status for $crate" >&2
      exit 1
      ;;
  esac
  if [ -z "$(jq -r --arg v "$version" 'select(.vers == $v) | .vers' "$work/index")" ]; then
    echo "$crate"
    continue
  fi

  curl --proto '=https' -sSf --retry 3 -o "$work/crate.tar.gz" \
    "https://static.crates.io/crates/$crate/$crate-$version.crate"
  published=$(tar -xzOf "$work/crate.tar.gz" "$crate-$version/.cargo_vcs_info.json" |
    jq -r 'if .git.dirty then "a dirty tree" else .git.sha1 end' | tr -d '\r')
  if [ "$published" != "$commit" ]; then
    echo "::error::$crate $version is on crates.io already, from $published, not $commit: raise the version" >&2
    exit 1
  fi
  echo "$crate $version is on crates.io already, from this commit" >&2
done
