#!/usr/bin/env bash
# Pack a built bridge into an archive for a release.
# usage: scripts/package.sh <version> <target triple> <name of the platform>
# Expects target/<triple>/release/ytm-alexa-bridge[.exe] (cargo build --release --target <triple>).
# Writes dist/ytm-alexa-bridge-<version>-<platform>.{tar.gz,zip} and a .sha256 next to it.
set -euo pipefail

version=${1:?version, like 0.1.0}
triple=${2:?target triple}
platform=${3:?platform name, like linux-x86_64}

name="ytm-alexa-bridge-${version}-${platform}"
exe=ytm-alexa-bridge
[[ $platform == windows-* ]] && exe=ytm-alexa-bridge.exe

stage="dist/${name}"
rm -rf "$stage"
mkdir -p "$stage"
cp "target/${triple}/release/${exe}" "$stage/"
cp LICENSE README.md README.es.md bridge.example.toml "$stage/"
cp docs/install.md docs/install.es.md "$stage/"

cd dist
if [[ $platform == windows-* ]]; then
  # `zip` is not on every Windows runner; PowerShell always is.
  powershell -NoProfile -Command "Compress-Archive -Path '${name}' -DestinationPath '${name}.zip' -Force"
  archive="${name}.zip"
else
  tar -czf "${name}.tar.gz" "${name}"
  archive="${name}.tar.gz"
fi
if command -v sha256sum >/dev/null; then sha256sum "$archive" > "${archive}.sha256"
else shasum -a 256 "$archive" > "${archive}.sha256"; fi
rm -rf "${name}"
echo "$archive"
