#!/usr/bin/env bash
set -euo pipefail

# opend node installer
# Usage:
#   curl -sSfL https://raw.githubusercontent.com/opend/opend/main/node/scripts/install.sh | bash
#   curl -sSfL ... | bash -s -- --version v0.1.0
#   curl -sSfL ... | bash -s -- --dir /opt/opend

VERSION="${VERSION:-latest}"
INSTALL_DIR="${INSTALL_DIR:-$HOME/.opend/bin}"

while [ $# -gt 0 ]; do
    case "$1" in
        --version) VERSION="$2"; shift 2 ;;
        --dir)     INSTALL_DIR="$2"; shift 2 ;;
        --help)
            echo "opend installer"
            echo ""
            echo "Usage: curl -sSfL <url> | bash -s -- [options]"
            echo ""
            echo "Options:"
            echo "  --version VERSION   Version tag to install (default: latest)"
            echo "  --dir PATH          Install directory (default: ~/.opend/bin)"
            exit 0
            ;;
        *) echo "Unknown option: $1"; exit 1 ;;
    esac
done

REPO="opend/opend"

detect_platform() {
    local os arch target

    os="$(uname -s)"
    arch="$(uname -m)"

    case "$os" in
        Linux)
            case "$arch" in
                x86_64)  target="x86_64-unknown-linux-gnu" ;;
                aarch64) target="aarch64-unknown-linux-gnu" ;;
                arm64)   target="aarch64-unknown-linux-gnu" ;;
                *)       echo "Unsupported architecture: ${arch}"; exit 1 ;;
            esac
            ;;
        Darwin)
            case "$arch" in
                x86_64)  target="x86_64-apple-darwin" ;;
                arm64)   target="aarch64-apple-darwin" ;;
                *)       echo "Unsupported architecture: ${arch}"; exit 1 ;;
            esac
            ;;
        MINGW*|MSYS*|CYGWIN*)
            target="x86_64-pc-windows-msvc"
            ;;
        *)
            echo "Unsupported OS: ${os}"
            exit 1
            ;;
    esac

    echo "$target"
}

TARGET=$(detect_platform)
echo "=== opend installer ==="
echo "  Platform : ${TARGET}"
echo "  Version  : ${VERSION}"
echo "  Directory: ${INSTALL_DIR}"
echo ""

if [ "$VERSION" = "latest" ]; then
    echo "Fetching latest release..."
    VERSION=$(curl -sSf "https://api.github.com/repos/${REPO}/releases/latest" \
        | grep '"tag_name"' | head -1 | cut -d'"' -f4)
    if [ -z "$VERSION" ]; then
        echo "[ERROR] Could not determine latest version"
        exit 1
    fi
    echo "  Latest: ${VERSION}"
fi

ARCHIVE_NAME="opend-${VERSION}-${TARGET}"
if [[ "$TARGET" == *"windows"* ]]; then
    ARCHIVE="${ARCHIVE_NAME}.zip"
else
    ARCHIVE="${ARCHIVE_NAME}.tar.gz"
fi

URL="https://github.com/${REPO}/releases/download/${VERSION}/${ARCHIVE}"

echo ""
echo "Downloading ${URL}..."

TMPDIR=$(mktemp -d)
trap 'rm -rf "$TMPDIR"' EXIT

curl -sSfL "$URL" -o "${TMPDIR}/${ARCHIVE}" || {
    echo "[ERROR] Download failed. Check the version and URL."
    echo "  URL: ${URL}"
    exit 1
}

echo "Extracting..."
cd "$TMPDIR"
if [[ "$ARCHIVE" == *.zip ]]; then
    unzip -q "$ARCHIVE"
else
    tar xzf "$ARCHIVE"
fi

mkdir -p "$INSTALL_DIR"

if [[ "$TARGET" == *"windows"* ]]; then
    cp "${ARCHIVE_NAME}/opend.exe" "$INSTALL_DIR/"
else
    cp "${ARCHIVE_NAME}/opend" "$INSTALL_DIR/"
    chmod +x "${INSTALL_DIR}/opend"
fi

echo ""
echo "=== Installed! ==="
echo ""
echo "  Binary: ${INSTALL_DIR}/opend"
echo "  Version: $(${INSTALL_DIR}/opend info 2>/dev/null | head -1 || echo "${VERSION}")"
echo ""

if ! echo "$PATH" | tr ':' '\n' | grep -q "^${INSTALL_DIR}$"; then
    SHELL_NAME=$(basename "${SHELL:-/bin/bash}")
    case "$SHELL_NAME" in
        zsh)  RC="$HOME/.zshrc" ;;
        fish) RC="$HOME/.config/fish/config.fish" ;;
        *)    RC="$HOME/.bashrc" ;;
    esac
    echo "  Add to PATH:"
    if [ "$SHELL_NAME" = "fish" ]; then
        echo "    fish_add_path ${INSTALL_DIR}"
    else
        echo "    echo 'export PATH=\"${INSTALL_DIR}:\$PATH\"' >> ${RC}"
    fi
    echo ""
fi

echo "  Quick start:"
echo "    opend info"
echo "    opend doctor"
echo "    opend run"
