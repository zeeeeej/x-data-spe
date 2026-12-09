#!/usr/bin/env bash
# Complete, resumable local build. Tool downloads and logs stay in this project.
set -Eeuo pipefail
project_root="$(cd "$(dirname "$0")/.." && pwd)"
cd "$project_root"

if [[ "$(uname -s)-$(uname -m)" != Darwin-arm64 ]]; then
  echo 'This release must be built on macOS Apple Silicon.' >&2
  exit 1
fi

export CARGO_HOME="$project_root/.tools/cargo"
export RUSTUP_HOME="$project_root/.tools/rustup"
export PATH="$CARGO_HOME/bin:$PATH"
export JAVA_HOME="${X_DOTA_JAVA_HOME:-$(/usr/libexec/java_home -v 17 2>/dev/null || true)}"
if [[ -z "$JAVA_HOME" || ! -x "$JAVA_HOME/bin/java" ]]; then
  echo 'JDK 17 is required. Set X_DOTA_JAVA_HOME to an existing JDK 17 installation.' >&2
  exit 1
fi
if ! command -v python3 >/dev/null; then
  echo 'Python 3 is required for the real CLI smoke test.' >&2
  exit 1
fi

log_directory="$project_root/.tools/build-logs/$(date +%Y%m%d-%H%M%S)"
mkdir -p "$log_directory"
trap 'echo "Build stopped. Logs: $log_directory" >&2' ERR
echo "Build logs: $log_directory"

run_stage() {
  local stage="$1"
  shift
  echo "[x-dota-spe] $stage"
  "$@" 2>&1 | tee "$log_directory/$stage.log"
}

if [[ ! -x "$CARGO_HOME/bin/rustup" ]] || ! "$CARGO_HOME/bin/rustup" run 1.88.0 rustc --version >/dev/null 2>&1; then
  run_stage 01-toolchain bash scripts/bootstrap.sh
fi
run_stage 02-rust-build bash scripts/rust.sh build --release --workspace
run_stage 03-rust-tests bash scripts/rust.sh test --workspace
run_stage 04-rust-clippy bash scripts/rust.sh clippy --workspace --all-targets -- -D warnings
run_stage 05-cli-smoke python3 -B tests/cli_smoke.py
run_stage 06-desktop-tests bash ./gradlew :desktopApp:desktopTest
run_stage 07-macos-package bash ./gradlew :desktopApp:packageDmg

echo "Build succeeded. Logs: $log_directory"
echo 'CLI: target/release/x-dota-spe'
echo 'App: desktopApp/build/compose/binaries/main/app/X-Dota SPE.app'
echo 'DMG: desktopApp/build/compose/binaries/main/dmg/'
