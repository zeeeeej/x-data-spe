#!/usr/bin/env bash
set -euo pipefail
project_root="$(cd "$(dirname "$0")/.." && pwd)"
cd "$project_root"
bash scripts/rust.sh build --release --workspace
bash ./gradlew :desktopApp:packageDmg
echo 'CLI: target/release/x-dota-spe'
echo 'App: desktopApp/build/compose/binaries/main/app/X-Dota SPE.app'
echo 'DMG: desktopApp/build/compose/binaries/main/dmg/'
