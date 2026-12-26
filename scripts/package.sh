#!/usr/bin/env bash
# Builds a release for this machine's architecture:
#   dist/lightpup-linux-<arch>.tar.gz and its .sha256
# Needs Rust, Node.js and pnpm.
set -euo pipefail
cd "$(dirname "$0")/.."

name="lightpup-linux-$(uname -m)"
target="${CARGO_TARGET_DIR:-$PWD/backend/target}"

(cd frontend && pnpm install --frozen-lockfile && pnpm build)
(cd backend && cargo build --release --locked)

staging=$(mktemp -d)
trap 'rm -rf "$staging"' EXIT
mkdir "$staging/lightpup"
cp "$target/release/lightpup" LICENSE "$staging/lightpup/"
cp -R frontend/dist "$staging/lightpup/ui"

mkdir -p dist
tar -C "$staging" --owner=0 --group=0 -czf "dist/$name.tar.gz" lightpup
(cd dist && sha256sum "$name.tar.gz" > "$name.tar.gz.sha256")
ls -lh "dist/$name.tar.gz"
