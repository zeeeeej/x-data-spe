#!/usr/bin/env bash
set -euo pipefail
project_root="$(cd "$(dirname "$0")/.." && pwd)"
cd "$project_root"
bash scripts/rust.sh test --workspace
bash scripts/rust.sh clippy --workspace --all-targets -- -D warnings
bash ./gradlew :desktopApp:desktopTest :desktopApp:createDistributable
