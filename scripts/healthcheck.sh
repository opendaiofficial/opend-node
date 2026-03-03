#!/usr/bin/env bash
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "$0")" && pwd)"
NODE_DIR="$(dirname "$SCRIPT_DIR")"

HOST="${1:-http://localhost:4269}"

echo "=== opend node health check ==="
echo "  Target: ${HOST}"
echo ""

check() {
    local name="$1" url="$2"
    printf "  %-20s " "${name}:"
    if resp=$(curl -sf -m 5 "$url" 2>/dev/null); then
        echo "[OK] ${resp}" | head -c 120
        echo ""
    else
        echo "[FAIL]"
    fi
}

check "health" "${HOST}/health"
check "info"   "${HOST}/info"

echo ""
echo "RPC methods:"

rpc() {
    local method="$1" params="${2:-{}}"
    printf "  %-30s " "${method}:"
    resp=$(curl -sf -m 5 -X POST "${HOST}/rpc" \
        -H "Content-Type: application/json" \
        -d "{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"${method}\",\"params\":${params}}" 2>/dev/null)
    if [ -n "$resp" ]; then
        echo "$resp" | head -c 120
        echo ""
    else
        echo "[FAIL]"
    fi
}

rpc "opend_node_info"
rpc "opend_capabilities"
rpc "opend_costPolicy" '{"agent":"example-agent"}'

echo ""
echo "=== Done ==="
