#!/usr/bin/env bash
# Prints a version's section of CHANGELOG.md, without its heading (`## 0.1.0 - 2027-01-31`).
# Fails when there is none, or it is empty. Run from the repository root.
#
# usage: release-notes.sh <version>
set -euo pipefail

notes=$(awk -v version="$1" '
  /^## / { found = ($2 == version); next }
  found
' CHANGELOG.md)

if [ -z "${notes//[[:space:]]/}" ]; then
  echo "::error file=CHANGELOG.md::no entries under \"## $1 - <date>\"" >&2
  exit 1
fi
printf '%s\n' "$notes"
