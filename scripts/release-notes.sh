#!/usr/bin/env bash
# Print the CHANGELOG.md section of one version, for the body of a release.
# usage: scripts/release-notes.sh 0.1.0
set -euo pipefail
version=${1:?version, like 0.1.0}
notes=$(awk -v v="$version" '
  $0 ~ "^## \\[" v "\\]" { on = 1; next }
  on && /^## \[/ { exit }
  on { print }
' CHANGELOG.md | sed -e '/./,$!d' | sed -e :a -e '/^\n*$/{$d;N;ba' -e '}')
if [[ -z "${notes//[[:space:]]/}" ]]; then
  echo "CHANGELOG.md has no section for ${version}" >&2
  exit 1
fi
printf '%s\n' "$notes"
