#!/bin/sh
set -eu

repo_dir=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)
exec cargo build --manifest-path "$repo_dir/Cargo.toml" --release --workspace --locked
