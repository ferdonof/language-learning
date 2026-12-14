#!/usr/bin/env bash
# Builds an optimized release archive: dist/english-agent-<version>-<arch>-linux.tar.gz
# Usage: scripts/package.sh [--offline]   (--offline builds from vendored sources, see docs/setup-linux.md)
set -euo pipefail
cd "$(dirname "$0")/.."
flags=(--release --locked)
[[ "${1:-}" == "--offline" ]] && flags+=(--offline)

cargo build "${flags[@]}" -p english-agent
version=$(cargo pkgid -p english-agent | sed 's/.*[#@]//')
name="english-agent-${version}-$(uname -m)-linux"
stage="dist/${name}"
rm -rf "$stage" && mkdir -p "$stage/docs"

cp target/release/english-agent "$stage/"
cp README.md LICENSE THIRD-PARTY-LICENSES.md "$stage/"
cp config/default.toml "$stage/config.example.toml"
install -m755 scripts/install.sh "$stage/install.sh"
cp docs/setup-linux.md docs/troubleshooting.md docs/performance.md docs/audio.md "$stage/docs/"

tar -C dist -czf "dist/${name}.tar.gz" "$name"
( cd dist && sha256sum "${name}.tar.gz" > "${name}.tar.gz.sha256" )
echo "Built dist/${name}.tar.gz"
cat "dist/${name}.tar.gz.sha256"
