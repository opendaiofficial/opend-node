#!/usr/bin/env bash
set -euo pipefail

# Repo root: directory containing node/ and platform/. Prefer explicit env.
if [[ -n "${OPEND_REPO_ROOT:-}" ]] && [[ -d "$OPEND_REPO_ROOT/platform/router" ]]; then
  REPO_ROOT="$(cd "$OPEND_REPO_ROOT" && pwd)"
else
  # Resolve from script path so "bash node/scripts/start-system.sh" from repo root works
  SCRIPT_SOURCE="${BASH_SOURCE[0]:-$0}"
  if [[ "$SCRIPT_SOURCE" != /* ]]; then
    SCRIPT_DIR="$(cd "$(dirname "$SCRIPT_SOURCE")" && pwd)"
  else
    SCRIPT_DIR="$(dirname "$SCRIPT_SOURCE")"
  fi
  NODE_DIR="$(dirname "$SCRIPT_DIR")"
  REPO_ROOT="$(dirname "$NODE_DIR")"
  # If router not found, try one level up (e.g. script in opend/node/scripts, repo is opend)
  if [[ ! -d "${REPO_ROOT}/platform/router" ]] && [[ -d "${NODE_DIR}/../platform/router" ]]; then
    REPO_ROOT="$(cd "$NODE_DIR/.." && pwd)"
  fi
fi
NODE_DIR="${REPO_ROOT}/node"
ROUTER_DIR="${REPO_ROOT}/platform/router"
SCORING_DIR="${REPO_ROOT}/platform/scoring"
if [[ ! -d "$ROUTER_DIR" ]]; then
  echo "[ERROR] Router not found at ${ROUTER_DIR}"
  echo "  Run from opend repo root: bash node/scripts/start-system.sh"
  echo "  Or: OPEND_REPO_ROOT=/path/to/opend bash node/scripts/start-system.sh"
  exit 1
fi

ROUTER_PORT="${ROUTER_PORT:-8080}"
NODE_PORT="${NODE_PORT:-4269}"
NODE_HOST="${NODE_HOST:-127.0.0.1}"
SCORING_PORT="${SCORING_PORT:-4272}"
START_SCORING="${START_SCORING:-0}"

echo "=== opend full system startup ==="
echo ""
echo "  Router   : http://0.0.0.0:${ROUTER_PORT}"
echo "  Node     : http://${NODE_HOST}:${NODE_PORT}"
if [ "$START_SCORING" = "1" ]; then
echo "  Scoring  : http://0.0.0.0:${SCORING_PORT}"
fi
echo ""

# --- Build ---
STEP=1
TOTAL=3
if [ "$START_SCORING" = "1" ]; then
    TOTAL=4
fi

echo "[${STEP}/${TOTAL}] Building router..."
cd "$ROUTER_DIR"
cargo build --release 2>&1 | tail -1
ROUTER_BIN="${ROUTER_DIR}/target/release/opend-router"
if [ ! -f "$ROUTER_BIN" ]; then
    echo "[ERROR] Router binary not found at ${ROUTER_BIN}"
    exit 1
fi
STEP=$((STEP + 1))

echo "[${STEP}/${TOTAL}] Building node..."
cd "$NODE_DIR"
cargo build --release 2>&1 | tail -1
NODE_BIN="${NODE_DIR}/target/release/opend"
if [ ! -f "$NODE_BIN" ]; then
    echo "[ERROR] Node binary not found at ${NODE_BIN}"
    exit 1
fi
STEP=$((STEP + 1))

SCORING_BIN=""
if [ "$START_SCORING" = "1" ]; then
    echo "[${STEP}/${TOTAL}] Building scoring..."
    cd "$SCORING_DIR"
    cargo build --release 2>&1 | tail -1
    SCORING_BIN="${SCORING_DIR}/target/release/opend-scoring"
    if [ ! -f "$SCORING_BIN" ]; then
        echo "[ERROR] Scoring binary not found at ${SCORING_BIN}"
        exit 1
    fi
    STEP=$((STEP + 1))
fi

# --- Scoring config ---
SCORING_CONFIG_PATH=""
if [ "$START_SCORING" = "1" ]; then
    SCORING_CONFIG_PATH="${SCORING_DIR}/scoring.json"
    if [ ! -f "$SCORING_CONFIG_PATH" ]; then
        if [ -f "${SCORING_DIR}/scoring.json.example" ]; then
            sed "s|\"nodes\": \[\]|\"nodes\": [\"http://${NODE_HOST}:${NODE_PORT}\"]|" \
                "${SCORING_DIR}/scoring.json.example" > "$SCORING_CONFIG_PATH"
        fi
        echo "  Created ${SCORING_CONFIG_PATH}"
    else
        echo "  Using existing ${SCORING_CONFIG_PATH}"
    fi
fi

# --- Router config ---
echo "[${STEP}/${TOTAL}] Preparing configs and starting services..."
ROUTER_CONFIG="${ROUTER_DIR}/router.json"
NODE_URL="http://${NODE_HOST}:${NODE_PORT}"

if [ ! -f "$ROUTER_CONFIG" ]; then
    SCORING_URL_VALUE="null"
    if [ "$START_SCORING" = "1" ]; then
        SCORING_URL_VALUE="\"http://127.0.0.1:${SCORING_PORT}\""
    fi
    cat > "$ROUTER_CONFIG" <<CONF
{
  "listen": { "host": "0.0.0.0", "port": ${ROUTER_PORT} },
  "seed_nodes": [{ "url": "${NODE_URL}", "name": "local-node" }],
  "auth": { "enabled": false, "api_keys": [] },
  "billing": { "enabled": false, "base_fee_microdollars": 0 },
  "discovery_interval_secs": 10,
  "ratelimit": { "requests_per_second": 10.0, "burst": 20 },
  "registration": { "enabled": true, "require_signature": true, "ttl_secs": 120 },
  "scoring_url": ${SCORING_URL_VALUE}
}
CONF
    echo "  Created ${ROUTER_CONFIG}"
else
    # Ensure seed_nodes includes the local node (may be missing from older config)
    if grep -q '"seed_nodes": \[\]' "$ROUTER_CONFIG" 2>/dev/null; then
        sed -i "s|\"seed_nodes\": \[\]|\"seed_nodes\": [{\"url\": \"${NODE_URL}\", \"name\": \"local-node\"}]|" "$ROUTER_CONFIG"
        echo "  Updated ${ROUTER_CONFIG}: injected local node into seed_nodes"
    else
        echo "  Using existing ${ROUTER_CONFIG}"
    fi
fi

# --- Node config ---
NODE_CONFIG="${OPEND_CONFIG:-${NODE_DIR}/data/node.json}"
if [ ! -f "$NODE_CONFIG" ]; then
    mkdir -p "$(dirname "$NODE_CONFIG")"
    if [ -f "${NODE_DIR}/node.json.example" ]; then
        cp "${NODE_DIR}/node.json.example" "$NODE_CONFIG"
    fi
fi

PIDS=()
cleanup() {
    echo ""
    echo "Shutting down..."
    for pid in "${PIDS[@]}"; do
        kill "$pid" 2>/dev/null || true
    done
    wait 2>/dev/null
    echo "Done."
}
trap cleanup EXIT INT TERM

echo ""

# --- Start scoring (before router so router can connect) ---
if [ "$START_SCORING" = "1" ] && [ -n "$SCORING_BIN" ]; then
    RUST_LOG="${RUST_LOG:-info}" SCORING_CONFIG="$SCORING_CONFIG_PATH" "$SCORING_BIN" &
    PIDS+=($!)
    echo "  Scoring PID: ${PIDS[-1]}"
    sleep 1
fi

# --- Start node FIRST so it's ready when router polls ---
OPEND_CONFIG="$NODE_CONFIG" RUST_LOG="${RUST_LOG:-info}" "$NODE_BIN" run &
PIDS+=($!)
echo "  Node PID:    ${PIDS[-1]}"

sleep 2

# --- Start router (node should be up by now) ---
RUST_LOG="${RUST_LOG:-info}" ROUTER_CONFIG="$ROUTER_CONFIG" "$ROUTER_BIN" &
PIDS+=($!)
echo "  Router PID:  ${PIDS[-1]}"

sleep 1

echo ""
echo "=== System running ==="
echo ""
echo "  Router API : http://0.0.0.0:${ROUTER_PORT}"
echo "  Node RPC   : http://${NODE_HOST}:${NODE_PORT}"
if [ "$START_SCORING" = "1" ]; then
echo "  Scoring    : http://0.0.0.0:${SCORING_PORT}"
echo ""
echo "  Scoring endpoints:"
echo "    curl http://localhost:${SCORING_PORT}/scores"
echo "    curl http://localhost:${SCORING_PORT}/evaluations"
echo "    curl http://localhost:${SCORING_PORT}/anomalies"
fi
echo ""
echo "  Test health:"
echo "    curl http://localhost:${NODE_PORT}/health"
echo "    curl http://localhost:${ROUTER_PORT}/health"
echo ""
echo "  Execute via router:"
echo "    curl -X POST http://localhost:${ROUTER_PORT}/rpc \\"
echo "      -H 'Content-Type: application/json' \\"
echo "      -d '{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"opend_execute\",\"params\":{...}}'"
echo ""
echo "  Press Ctrl+C to stop all services."
echo ""

wait
