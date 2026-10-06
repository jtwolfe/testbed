#!/usr/bin/env bash
# Review before use. Does not enable linger, open ports, or deploy a VPS.
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
PREFIX="${PREFIX:-/usr/local}"
echo "building release bins (this is a stub installer)"
cargo build --release -p tb-node -p tb-gateway -p tb-cli
install -d "$PREFIX/bin"
install -m 0755 "$ROOT/target/release/tb-node" "$PREFIX/bin/tb-node"
install -m 0755 "$ROOT/target/release/tb-gateway" "$PREFIX/bin/tb-gateway"
install -m 0755 "$ROOT/target/release/tb" "$PREFIX/bin/tb"
echo "copy systemd units to /etc/systemd/system (needs root), then:"
echo "  systemctl daemon-reload && systemctl enable --now tb-node tb-gateway"
echo "pairing/relay: see deploy/pairing-stub.md and deploy/relay-stub.md"
