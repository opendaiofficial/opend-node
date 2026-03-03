#!/usr/bin/env bash
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "$0")" && pwd)"
NODE_DIR="$(dirname "$SCRIPT_DIR")"

echo "=== opend node doctor ==="
echo ""

cd "$NODE_DIR"

echo "[1/5] Rust toolchain"
rustc --version 2>/dev/null && cargo --version 2>/dev/null || { echo "  [FAIL] Rust not installed. https://rustup.rs"; exit 1; }
echo ""

echo "[2/5] Build check"
if cargo check --workspace 2>&1 | tail -1; then
    echo "  [OK]"
else
    echo "  [FAIL] cargo check failed"
    exit 1
fi
echo ""

echo "[3/5] Tests"
PASS=$(cargo test --workspace 2>&1 | grep "^test result:" | grep -oP '\d+ passed' | head -1)
FAIL=$(cargo test --workspace 2>&1 | grep "^test result:" | grep -oP '\d+ failed' | head -1)
echo "  ${PASS:-unknown}, ${FAIL:-unknown}"
echo ""

echo "[4/5] Config"
CONFIG="${OPEND_CONFIG:-./data/node.json}"
if [ -f "$CONFIG" ]; then
    echo "  [OK] ${CONFIG}"
    python3 -c "import json; json.load(open('${CONFIG}'))" 2>/dev/null && echo "  [OK] Valid JSON" || echo "  [WARN] Invalid JSON"
else
    echo "  [WARN] No config at ${CONFIG}"
fi
echo ""

echo "[5/5] Docker"
if command -v docker &>/dev/null; then
    echo "  Docker: $(docker --version 2>/dev/null | head -1)"
    if command -v docker &>/dev/null && docker compose version &>/dev/null 2>&1; then
        echo "  Compose: $(docker compose version 2>/dev/null | head -1)"
    fi
else
    echo "  [SKIP] Docker not installed"
fi
echo ""

echo "=== Done ==="
