#!/usr/bin/env bash
set -euo pipefail

VERSION="${1:-0.1.0}"
OUT_DIR="${OUT_DIR:-dist}"
SKIP_BUILD="${SKIP_BUILD:-0}"

SCRIPT_DIR="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)"
REPO_ROOT="$(cd -- "$SCRIPT_DIR/.." && pwd)"

if [[ "$OUT_DIR" != /* ]]; then
    OUT_DIR="$REPO_ROOT/$OUT_DIR"
fi

if [[ "$SKIP_BUILD" != "1" ]]; then
    echo "Building yafa-gui (release)..."
    (
        cd "$REPO_ROOT"
        cargo build --release -p yafa-gui
    )
fi

BINARY_PATH="$REPO_ROOT/target/release/yafa-gui"
if [[ ! -f "$BINARY_PATH" ]]; then
    echo "Error: Release binary not found at '$BINARY_PATH'. Run with SKIP_BUILD=0 to compile it first." >&2
    exit 1
fi

PACKAGE_NAME="yafa-${VERSION}-linux-x86_64"
ARCHIVE_NAME="${PACKAGE_NAME}.tar.gz"
ARCHIVE_PATH="${OUT_DIR}/${ARCHIVE_NAME}"
SHA_PATH="${ARCHIVE_PATH}.sha256"

TMP_DIR="$(mktemp -d)"
cleanup() {
    rm -rf "$TMP_DIR"
}
trap cleanup EXIT

STAGE_DIR="${TMP_DIR}/${PACKAGE_NAME}"
mkdir -p "$STAGE_DIR" "$OUT_DIR"

install -m 0755 "$BINARY_PATH" "${STAGE_DIR}/yafa-gui"

cat > "${STAGE_DIR}/yafa.desktop" <<'EOF'
[Desktop Entry]
Type=Application
Version=1.0
Name=YAFA
GenericName=Font Manager
Comment=Yet Another Font App — browse, inspect, and install local and online fonts
Exec=yafa-gui
Icon=yafa
Terminal=false
Categories=Utility;Graphics;
Keywords=font;typography;typeface;install;
StartupNotify=true
EOF
chmod 0644 "${STAGE_DIR}/yafa.desktop"

# Belong in ~/.local/share/icons/hicolor/{256x256,scalable}/apps, so that the desktop finds them.
install -m 0644 "${REPO_ROOT}/assets/icon/yafa.png" "${STAGE_DIR}/yafa.png"
install -m 0644 "${REPO_ROOT}/assets/icon/yafa.svg" "${STAGE_DIR}/yafa.svg"

if [[ -f "${REPO_ROOT}/README.md" ]]; then
    cp "${REPO_ROOT}/README.md" "${STAGE_DIR}/README.md"
fi

shopt -s nullglob
for license_file in "${REPO_ROOT}"/LICENSE*; do
    if [[ -f "$license_file" ]]; then
        cp "$license_file" "${STAGE_DIR}/$(basename -- "$license_file")"
    fi
done
shopt -u nullglob

tar -C "$TMP_DIR" -czf "$ARCHIVE_PATH" "$PACKAGE_NAME"

(
    cd "$OUT_DIR"
    sha256sum "$ARCHIVE_NAME" > "${ARCHIVE_NAME}.sha256"
)

SHA_VALUE="$(awk '{print $1}' "$SHA_PATH")"
SIZE_BYTES="$(wc -c < "$ARCHIVE_PATH" | tr -d '[:space:]')"
SIZE_MB="$(awk -v bytes="$SIZE_BYTES" 'BEGIN { printf "%.2f", bytes / 1048576 }')"

echo ""
echo "Package created successfully:"
echo "  Archive : ${ARCHIVE_PATH}"
echo "  Size    : ${SIZE_MB} MB"
echo "  SHA-256 : ${SHA_VALUE}"
echo "  Checksum: ${SHA_PATH}"
