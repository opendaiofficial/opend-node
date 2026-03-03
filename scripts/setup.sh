#!/usr/bin/env bash
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "$0")" && pwd)"
NODE_DIR="$(dirname "$SCRIPT_DIR")"
DATA_DIR="${NODE_DIR}/data"
CONFIG_FILE="${DATA_DIR}/node.json"
KEY_FILE="${DATA_DIR}/node.key"

echo "=== opend node setup ==="
echo ""

mkdir -p "$DATA_DIR"

if [ ! -f "$CONFIG_FILE" ]; then
    cp "${NODE_DIR}/node.json.example" "$CONFIG_FILE"
    echo "[+] Created config at ${CONFIG_FILE}"
    echo "    Edit this file to configure agents, providers, and policies."
else
    echo "[~] Config already exists at ${CONFIG_FILE}"
fi

if [ ! -f "$KEY_FILE" ]; then
    echo "[!] Node key will be auto-generated on first run at ${KEY_FILE}"
else
    echo "[~] Node key already exists at ${KEY_FILE}"
fi

echo ""
echo "=== Building opend ==="
cd "$NODE_DIR"
cargo build --release

BINARY="${NODE_DIR}/target/release/opend"
if [ -f "$BINARY" ]; then
    echo ""
    echo "=== Setup complete ==="
    echo ""
    echo "  Start the node:"
    echo "    OPEND_CONFIG=${CONFIG_FILE} ${BINARY} run"
    echo ""
    echo "  Check health:"
    echo "    ${BINARY} doctor"
    echo ""
    echo "  Node info:"
    echo "    ${BINARY} info"
    echo ""
    echo "  Or use Docker:"
    echo "    cd docker && docker compose up -d"
else
    echo "[ERROR] Build failed — binary not found"
    exit 1
fi
