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
    cp "${NODE_DIR}/node.json.example" "$CONFIG_FILE" 2>/dev/null || {
        echo "[!] node.json.example not found, creating minimal config"
        cat > "$CONFIG_FILE" <<'CONF'
{
  "node": {
    "key_file": "./data/node.key",
    "max_workers": 4,
    "allowed_providers": ["openai", "anthropic"],
    "max_policy": { "max_tool_calls": 50, "max_llm_calls": 20, "timeout_secs": 300 }
  },
  "rpc": { "host": "0.0.0.0", "port": 4269 },
  "agents": {},
  "scheduler": { "max_queue_depth": 100 },
  "security": {},
  "storage": { "receipts_db": "./data/receipts.db", "memory_db": "./data/memory.db" }
}
CONF
    }
    echo "[+] Created config at ${CONFIG_FILE}"
    echo "    Edit this file to configure providers, policy ceiling, and network settings."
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
