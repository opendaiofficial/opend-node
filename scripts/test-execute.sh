#!/usr/bin/env bash
set -euo pipefail

HOST="${1:-http://localhost:4269}"
AGENT="${OPEND_AGENT:-my-agent}"
INTENT="${OPEND_INTENT:-Say hello}"
PROVIDER_TYPE="${OPEND_PROVIDER:-openai}"
MODEL="${OPEND_MODEL:-gpt-4o}"
API_KEY="${OPEND_API_KEY:-}"

if [ -z "$API_KEY" ]; then
    echo "Usage: OPEND_API_KEY=sk-xxx ./scripts/test-execute.sh [host]"
    echo ""
    echo "Environment variables:"
    echo "  OPEND_API_KEY     (required) LLM API key"
    echo "  OPEND_AGENT       Agent label for receipt (default: my-agent)"
    echo "  OPEND_INTENT      Task intent (default: Say hello)"
    echo "  OPEND_PROVIDER    Provider type (default: openai)"
    echo "  OPEND_MODEL       Model name (default: gpt-4o)"
    exit 1
fi

echo "=== opend execute test ==="
echo "  Host     : ${HOST}"
echo "  Agent    : ${AGENT}"
echo "  Intent   : ${INTENT}"
echo "  Provider : ${PROVIDER_TYPE}/${MODEL}"
echo ""

PAYLOAD=$(cat <<EOF
{
    "jsonrpc": "2.0",
    "id": 1,
    "method": "opend_execute",
    "params": {
        "agent": "${AGENT}",
        "intent": "${INTENT}",
        "inputs": {},
        "provider": {
            "provider_type": "${PROVIDER_TYPE}",
            "model": "${MODEL}",
            "api_key": "${API_KEY}"
        },
        "policy": {
            "max_llm_calls": 10,
            "max_tool_calls": 20,
            "timeout_secs": 120
        }
    }
}
EOF
)

echo "Sending request..."
echo ""

RESP=$(curl -sf -m 300 -X POST "${HOST}/rpc" \
    -H "Content-Type: application/json" \
    -d "$PAYLOAD" 2>&1) || { echo "[ERROR] Request failed"; exit 1; }

if command -v python3 &>/dev/null; then
    echo "$RESP" | python3 -m json.tool 2>/dev/null || echo "$RESP"
elif command -v jq &>/dev/null; then
    echo "$RESP" | jq . 2>/dev/null || echo "$RESP"
else
    echo "$RESP"
fi
