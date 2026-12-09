#!/usr/bin/env bash
set -euo pipefail
project_root="$(cd "$(dirname "$0")/.." && pwd)"
export CARGO_HOME="$project_root/.tools/cargo"
export RUSTUP_HOME="$project_root/.tools/rustup"
mkdir -p "$project_root/.tools"
case "$(uname -s)-$(uname -m)" in
  Darwin-arm64) rust_target=aarch64-apple-darwin ;;
  *) echo 'This first-release bootstrap targets macOS Apple Silicon.' >&2; exit 1 ;;
esac
installer="$project_root/.tools/rustup-init"
url="https://static.rust-lang.org/rustup/dist/$rust_target/rustup-init"
curl --fail --location --connect-timeout 15 --retry 2 "$url" -o "$installer"
expected="$(curl --fail --silent --show-error --location --connect-timeout 15 "$url.sha256" | awk '{print $1}')"
actual="$(shasum -a 256 "$installer" | awk '{print $1}')"
[[ "$expected" == "$actual" ]] || { echo 'Rustup checksum mismatch' >&2; exit 1; }
chmod +x "$installer"
"$installer" -y --no-modify-path --profile minimal --default-toolchain 1.88.0
"$CARGO_HOME/bin/rustup" component add rustfmt clippy --toolchain 1.88.0
echo 'Project-local Rust is ready. Next: bash scripts/rust.sh test --workspace'
