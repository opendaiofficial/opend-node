#!/usr/bin/env bash
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "$0")" && pwd)"
NODE_DIR="$(dirname "$SCRIPT_DIR")"
DATA_DIR="${NODE_DIR}/data"
BACKUP_DIR="${DATA_DIR}/backups"
TIMESTAMP=$(date +%Y%m%d_%H%M%S)

echo "=== opend backup ==="

mkdir -p "$BACKUP_DIR"

ITEMS=()

if [ -f "${DATA_DIR}/receipts.db" ]; then
    cp "${DATA_DIR}/receipts.db" "${BACKUP_DIR}/receipts_${TIMESTAMP}.db"
    ITEMS+=("receipts.db")
fi

if [ -f "${DATA_DIR}/node.key" ]; then
    cp "${DATA_DIR}/node.key" "${BACKUP_DIR}/node_${TIMESTAMP}.key"
    ITEMS+=("node.key")
fi

if [ -f "${DATA_DIR}/memory.db" ]; then
    cp "${DATA_DIR}/memory.db" "${BACKUP_DIR}/memory_${TIMESTAMP}.db"
    ITEMS+=("memory.db")
fi

if [ -f "${DATA_DIR}/node.json" ]; then
    cp "${DATA_DIR}/node.json" "${BACKUP_DIR}/node_${TIMESTAMP}.json"
    ITEMS+=("node.json")
fi

if [ ${#ITEMS[@]} -eq 0 ]; then
    echo "  Nothing to back up in ${DATA_DIR}"
else
    echo "  Backed up: ${ITEMS[*]}"
    echo "  Location : ${BACKUP_DIR}/"
fi

OLD=$(find "$BACKUP_DIR" -type f -mtime +30 2>/dev/null | wc -l)
if [ "$OLD" -gt 0 ]; then
    echo "  [TIP] ${OLD} backup file(s) older than 30 days. Run:"
    echo "        find ${BACKUP_DIR} -type f -mtime +30 -delete"
fi

echo "=== Done ==="
