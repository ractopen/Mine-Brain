#!/bin/sh
# POSIX-safe Linux setup script for Mine-Brain (v0.5 pure Rust, MIT).
# Default: install prebuilt Linux binary from GitHub Releases, falling back to local build.
# Pass --build to compile locally with CARGO_BUILD_JOBS=2 directly.
set -eu

REPO_DIR="$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)"
BIN_DIR="${HOME}/.local/bin"
HORIZON_DIR="${HOME}/.local/share/horizon"
MODE="release"
if [ "${1:-}" = "--build" ]; then
  MODE="build"
fi

mkdir -p "$BIN_DIR"

if [ "$MODE" = "release" ] && command -v gh >/dev/null 2>&1; then
  TMP_DIR="$(mktemp -d)"
  trap 'rm -rf "$TMP_DIR"' EXIT
  echo "Downloading latest Linux release from GitHub Actions..."
  if gh release download --repo ractopen/Mine-Brain --pattern '*x86_64-unknown-linux-gnu.tar.gz' -D "$TMP_DIR" 2>/dev/null; then
    ARCHIVE="$(ls "$TMP_DIR"/*linux-gnu.tar.gz | head -n 1)"
    tar -xzf "$ARCHIVE" -C "$TMP_DIR"
    EXTRACT_DIR="$(find "$TMP_DIR" -maxdepth 1 -type d -name 'minebrain-*' | head -n 1)"
    install -m 755 "${EXTRACT_DIR}/minebrain" "${BIN_DIR}/minebrain"
  else
    echo "Release download unavailable; falling back to local build..."
    MODE="build"
  fi
else
  MODE="build"
fi

if [ "$MODE" = "build" ]; then
  if ! command -v cargo >/dev/null 2>&1; then
    echo "Error: cargo not found. Install Rust (>= 1.85) from https://rustup.rs" >&2
    exit 1
  fi
  echo "Building minebrain locally (CARGO_BUILD_JOBS=${CARGO_BUILD_JOBS:-2})..."
  (cd "$REPO_DIR" && CARGO_BUILD_JOBS="${CARGO_BUILD_JOBS:-2}" cargo build --release -p mb-cli)
  install -m 755 "${REPO_DIR}/target/release/minebrain" "${BIN_DIR}/minebrain"
fi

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

echo "Installed: ${BIN_DIR}/minebrain"
echo "Run 'minebrain status' or 'minebrain run-chain 00_get_wood' to start."
