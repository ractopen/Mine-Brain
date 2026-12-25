#!/bin/sh
# POSIX-safe Linux setup script for Mine-Brain (pure Rust, MIT).
# Builds release binaries (`minebrain` and `minebrain-gui`) and installs them to ~/.local/bin.
set -eu

REPO_DIR="$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)"
BIN_DIR="${HOME}/.local/bin"
APP_DIR="${HOME}/.local/share/applications"
THEME_DIR="${HOME}/.config/minebrain/themes"
HORIZON_DIR="${HOME}/.local/share/horizon"

if ! command -v cargo >/dev/null 2>&1; then
  echo "Error: cargo not found. Install Rust (>= 1.85) from https://rustup.rs" >&2
  exit 1
fi

echo "Building release workspace binaries (CARGO_BUILD_JOBS=${CARGO_BUILD_JOBS:-2})..."
(cd "$REPO_DIR" && CARGO_BUILD_JOBS="${CARGO_BUILD_JOBS:-2}" cargo build --release --workspace)

mkdir -p "$BIN_DIR" "$APP_DIR" "$THEME_DIR"
ln -sfn "${REPO_DIR}/target/release/minebrain" "${BIN_DIR}/minebrain"
ln -sfn "${REPO_DIR}/target/release/minebrain-gui" "${BIN_DIR}/minebrain-gui"

if [ -d "${REPO_DIR}/themes" ]; then
  cp "${REPO_DIR}/themes/"*.json "$THEME_DIR/" 2>/dev/null || true
fi

if [ -f "${REPO_DIR}/horizon-mine.desktop" ]; then
  cp "${REPO_DIR}/horizon-mine.desktop" "${APP_DIR}/minebrain.desktop"
fi

# Portable key=value updater (no GNU-only sed -i)
update_kv() {
  file="$1"
  key="$2"
  val="$3"
  [ -f "$file" ] || return 0
  tmp="${file}.tmp.$$"
  awk -F: -v k="$key" -v v="$val" '
    BEGIN { done = 0 }
    $1 == k { print k ":" v; done = 1; next }
    { print }
    END { if (!done) print k ":" v }
  ' "$file" > "$tmp" && mv "$tmp" "$file"
}

if [ -f "${HORIZON_DIR}/horizon-extras.txt" ]; then
  update_kv "${HORIZON_DIR}/horizon-extras.txt" "noAi" "false"
  update_kv "${HORIZON_DIR}/horizon-extras.txt" "agentControl" "true"
  echo "Configured background agent control in ${HORIZON_DIR}/horizon-extras.txt"
fi

if [ -f "${HORIZON_DIR}/options.txt" ]; then
  update_kv "${HORIZON_DIR}/options.txt" "pauseOnLostFocus" "false"
  echo "Set pauseOnLostFocus:false in ${HORIZON_DIR}/options.txt"
fi

echo "Installed:"
echo "  ${BIN_DIR}/minebrain"
echo "  ${BIN_DIR}/minebrain-gui"
echo "  ${THEME_DIR}/"
echo "Run 'minebrain status' or 'minebrain-gui' to start."
