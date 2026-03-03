#!/usr/bin/env bash
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "$0")" && pwd)"
NODE_DIR="$(dirname "$SCRIPT_DIR")"

echo "=== opend benchmark ==="
echo ""

HOST="${1:-http://localhost:4269}"

echo "[1] Health endpoint latency (10 requests)"
for i in $(seq 1 10); do
    curl -sf -o /dev/null -w "%{time_total}\n" "${HOST}/health" 2>/dev/null
done | awk '{sum+=$1; n++} END {printf "  Avg: %.1fms (n=%d)\n", sum/n*1000, n}'
echo ""

echo "[2] Info endpoint latency (10 requests)"
for i in $(seq 1 10); do
    curl -sf -o /dev/null -w "%{time_total}\n" "${HOST}/info" 2>/dev/null
done | awk '{sum+=$1; n++} END {printf "  Avg: %.1fms (n=%d)\n", sum/n*1000, n}'
echo ""

echo "[3] RPC overhead (opend_node_info, 10 requests)"
for i in $(seq 1 10); do
    curl -sf -o /dev/null -w "%{time_total}\n" -X POST "${HOST}/rpc" \
        -H "Content-Type: application/json" \
        -d '{"jsonrpc":"2.0","id":1,"method":"opend_node_info","params":{}}' 2>/dev/null
done | awk '{sum+=$1; n++} END {printf "  Avg: %.1fms (n=%d)\n", sum/n*1000, n}'
echo ""

echo "=== Done ==="
