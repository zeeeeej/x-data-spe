#!/usr/bin/env bash
# Small, checksum-verified Gradle launcher. All downloaded files stay in .tools.
set -euo pipefail
project_root="$(cd "$(dirname "$0")" && pwd)"
gradle_version=8.13
export GRADLE_USER_HOME="$project_root/.tools/gradle-home"
gradle_bin="${X_DOTA_GRADLE_BIN:-$project_root/.tools/gradle-$gradle_version/bin/gradle}"
if [[ -z "${X_DOTA_GRADLE_BIN:-}" && ! -x "$gradle_bin" ]]; then
  for cached_gradle in "$HOME/.gradle/wrapper/dists/gradle-$gradle_version-bin"/*/"gradle-$gradle_version/bin/gradle"; do
    if [[ -x "$cached_gradle" ]]; then
      gradle_bin="$cached_gradle"
      break
    fi
  done
fi
# Reuse existing artifacts read-only; locks and new downloads remain project-local.
if [[ -z "${GRADLE_RO_DEP_CACHE:-}" && -d "$HOME/.gradle/caches/modules-2" ]]; then
  export GRADLE_RO_DEP_CACHE="$HOME/.gradle/caches"
fi
if [[ ! -x "$gradle_bin" ]]; then
  mkdir -p "$project_root/.tools"
  archive="$project_root/.tools/gradle-$gradle_version-bin.zip"
  url="https://services.gradle.org/distributions/gradle-$gradle_version-bin.zip"
  curl --fail --location --retry 2 "$url" -o "$archive"
  expected="$(curl --fail --silent --show-error --location "$url.sha256")"
  actual="$(shasum -a 256 "$archive" | awk '{print $1}')"
  [[ "$expected" == "$actual" ]] || { echo 'Gradle checksum mismatch' >&2; exit 1; }
  unzip -q -o "$archive" -d "$project_root/.tools"
fi
cd "$project_root"
exec "$gradle_bin" "$@"
