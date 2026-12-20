#!/bin/sh
set -eu

repo_dir=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)
exec cargo run --manifest-path "$repo_dir/Cargo.toml" --release --locked -p mathres-studio -- "$@"
