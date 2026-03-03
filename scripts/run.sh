#!/usr/bin/env bash
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "$0")" && pwd)"
NODE_DIR="$(dirname "$SCRIPT_DIR")"
DATA_DIR="${DATA_DIR:-${NODE_DIR}/data}"
CONFIG="${OPEND_CONFIG:-${DATA_DIR}/node.json}"

if [ ! -f "$CONFIG" ]; then
    echo "[ERROR] Config not found: ${CONFIG}"
    echo "  Run ./scripts/setup.sh first, or set OPEND_CONFIG."
    exit 1
fi

BINARY="${NODE_DIR}/target/release/opend"
if [ ! -f "$BINARY" ]; then
    echo "[!] Binary not found, building..."
    cd "$NODE_DIR" && cargo build --release
fi

export OPEND_CONFIG="$CONFIG"
export RUST_LOG="${RUST_LOG:-info}"

echo "Starting opend node..."
echo "  Config : ${CONFIG}"
echo "  Log    : ${RUST_LOG}"
echo ""

exec "$BINARY" run
