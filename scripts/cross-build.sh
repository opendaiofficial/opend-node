#!/usr/bin/env bash
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "$0")" && pwd)"
NODE_DIR="$(dirname "$SCRIPT_DIR")"
DIST_DIR="${NODE_DIR}/dist"
VERSION="${1:-dev}"

TARGETS=(
    "x86_64-unknown-linux-gnu"
    "aarch64-unknown-linux-gnu"
    "x86_64-apple-darwin"
    "aarch64-apple-darwin"
    "x86_64-pc-windows-msvc"
)

echo "=== opend cross-build ==="
echo "  Version: ${VERSION}"
echo ""

USE_CROSS=false
if command -v cross &>/dev/null; then
    USE_CROSS=true
    echo "  Using: cross (recommended for cross-compilation)"
else
    echo "  Using: cargo (install 'cross' for easier cross-compilation:"
    echo "         cargo install cross --git https://github.com/cross-rs/cross)"
fi
echo ""

mkdir -p "$DIST_DIR"
cd "$NODE_DIR"

HOST_TARGET=$(rustc -vV | grep host | awk '{print $2}')

for target in "${TARGETS[@]}"; do
    echo "--- Building ${target} ---"

    if [ "$target" = "$HOST_TARGET" ]; then
        cargo build --release --target "$target" --bin opend 2>&1 | tail -3
    elif $USE_CROSS; then
        cross build --release --target "$target" --bin opend 2>&1 | tail -3
    else
        if rustup target list --installed | grep -q "$target"; then
            cargo build --release --target "$target" --bin opend 2>&1 | tail -3
        else
            echo "  [SKIP] Target not installed. Run: rustup target add ${target}"
            continue
        fi
    fi

    STAGING="opend-${VERSION}-${target}"
    rm -rf "${DIST_DIR}/${STAGING}"
    mkdir -p "${DIST_DIR}/${STAGING}"

    if [[ "$target" == *"windows"* ]]; then
        BIN="target/${target}/release/opend.exe"
    else
        BIN="target/${target}/release/opend"
    fi

    if [ -f "$BIN" ]; then
        cp "$BIN" "${DIST_DIR}/${STAGING}/"
        cp node.json.example README.md LICENSE "${DIST_DIR}/${STAGING}/"

        cd "$DIST_DIR"
        if [[ "$target" == *"windows"* ]]; then
            zip -q "${STAGING}.zip" -r "${STAGING}"
            echo "  [OK] ${STAGING}.zip"
        else
            tar czf "${STAGING}.tar.gz" "${STAGING}"
            echo "  [OK] ${STAGING}.tar.gz"
        fi
        rm -rf "${STAGING}"
        cd "$NODE_DIR"
    else
        echo "  [FAIL] Binary not found: ${BIN}"
    fi
    echo ""
done

echo "--- Checksums ---"
cd "$DIST_DIR"
sha256sum *.tar.gz *.zip 2>/dev/null > checksums-sha256.txt || true
cat checksums-sha256.txt 2>/dev/null || echo "  No artifacts"

echo ""
echo "=== Build artifacts in ${DIST_DIR}/ ==="
ls -lh "$DIST_DIR"/ 2>/dev/null
