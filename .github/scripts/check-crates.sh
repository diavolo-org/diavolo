#!/usr/bin/env bash
# Checks what a release relies on and Cargo does not check itself. Run from the repository
# root.
#
# - Every crate has the license texts of the root, unchanged: `cargo package` takes only
#   what is inside a crate's directory, and both licenses ask for their text to go with every
#   copy.
# - `rust-version` in Cargo.toml is the Rust version of rust-toolchain.toml.
# - The workspace's own crates in `[workspace.dependencies]` have the workspace's version.
#   Cargo itself accepts an older one that is compatible (0.1.0 for 0.1.1).
set -euo pipefail

failed=0

for dir in crates/*/; do
  for license in LICENSE-MIT LICENSE-APACHE; do
    if ! cmp -s "$license" "$dir$license"; then
      echo "::error file=$dir$license::differs from $license at the root, or is missing: copy it again"
      failed=1
    fi
  done
done

channel=$(sed -n 's/^channel = "\(.*\)"/\1/p' rust-toolchain.toml)
rust_version=$(sed -n 's/^rust-version = "\(.*\)"/\1/p' Cargo.toml)
# rust-version names the minor version alone (1.100), the channel a release (1.100.0).
if [ "${channel%.*}" != "$rust_version" ]; then
  echo "::error file=Cargo.toml::rust-version is \"$rust_version\" but rust-toolchain.toml has $channel: raise them together"
  failed=1
fi

version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml)
while IFS= read -r line; do
  if [[ $line != *"version = \"$version\""* ]]; then
    echo "::error file=Cargo.toml::the workspace is $version, but not this dependency: $line"
    failed=1
  fi
done < <(grep 'path = "crates/' Cargo.toml)

exit "$failed"
