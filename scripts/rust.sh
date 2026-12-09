#!/usr/bin/env bash
set -euo pipefail
project_root="$(cd "$(dirname "$0")/.." && pwd)"
export CARGO_HOME="$project_root/.tools/cargo"
export RUSTUP_HOME="$project_root/.tools/rustup"
export PATH="$CARGO_HOME/bin:$PATH"
cd "$project_root"
if ! command -v cargo >/dev/null || ! command -v rustc >/dev/null; then
  echo 'Rust is missing. Run bash scripts/bootstrap.sh first.' >&2
  exit 1
fi
rust_minor="$(rustc --version | awk '{split($2,v,"."); print v[2]}')"
if [[ "$rust_minor" -lt 88 ]]; then
  echo 'X-Dota SPE requires Rust 1.88 or newer. Run bash scripts/bootstrap.sh; it installs a project-local toolchain.' >&2
  exit 1
fi
exec cargo "$@"
