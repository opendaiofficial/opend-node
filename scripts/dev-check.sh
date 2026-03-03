#!/usr/bin/env bash
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "$0")" && pwd)"
NODE_DIR="$(dirname "$SCRIPT_DIR")"

echo "=== opend development cycle ==="
echo ""

cd "$NODE_DIR"

echo "[1/4] Format"
cargo fmt --all
echo "  [OK]"
echo ""

echo "[2/4] Clippy"
cargo clippy --workspace --all-targets -- -D warnings
echo "  [OK]"
echo ""

echo "[3/4] Test"
cargo test --workspace
echo ""

echo "[4/4] Build release"
cargo build --release
echo ""

echo "=== All checks passed ==="
