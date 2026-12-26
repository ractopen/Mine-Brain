#!/usr/bin/env bash
# Save or restore a live Horizon DragonTest_WS2 world milestone checkpoint.
# Usage:
#   ws2_checkpoint.sh save <name>
#   ws2_checkpoint.sh restore <name>
#   ws2_checkpoint.sh list
set -euo pipefail

SOCK="${HORIZON_SOCK:-/run/user/1000/horizon-ws2.sock}"
WORLD="${HORIZON_WORLD:-DragonTest_WS2}"
SAVES_DIR="$HOME/.local/share/horizon/saves"
CKPT_DIR="$HOME/.local/state/horizon-mine/checkpoints"
mkdir -p "$CKPT_DIR"

cmd="${1:-list}"
name="${2:-}"

sock_send() {
  python3 - "$SOCK" "$1" <<'PY'
import socket, sys
s = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
s.connect(sys.argv[1])
s.sendall((sys.argv[2] + "\n").encode())
print(s.recv(4096).decode("utf-8", "replace").strip())
s.close()
PY
}

case "$cmd" in
  list)
    ls -1dt "$CKPT_DIR"/* "$CKPT_DIR"/history/* 2>/dev/null | grep -v '/history$' || echo "(no checkpoints saved yet)"
    ;;
  save)
    [ -n "$name" ] || { echo "Usage: $0 save <name>" >&2; exit 1; }
    sock_send "save-all"
    rm -rf "$CKPT_DIR/$name"
    cp -a "$SAVES_DIR/$WORLD" "$CKPT_DIR/$name"
    # Never lose a snapshot: keep an immutable timestamped copy so any past state can be re-rolled.
    mkdir -p "$CKPT_DIR/history"
    cp -a "$CKPT_DIR/$name" "$CKPT_DIR/history/${name}_$(date +%Y%m%d-%H%M%S)"
    printf '%s\n' "$name" > "$CKPT_DIR/.latest_auto"
    echo "Saved checkpoint: $CKPT_DIR/$name"
    ;;
  restore)
    [ -n "$name" ] || { echo "Usage: $0 restore <name>" >&2; exit 1; }
    if [ ! -d "$CKPT_DIR/$name" ] && [ -d "$CKPT_DIR/history/$name" ]; then
      CKPT_DIR_SRC="$CKPT_DIR/history/$name"
    else
      CKPT_DIR_SRC="$CKPT_DIR/$name"
    fi
    [ -d "$CKPT_DIR_SRC" ] || { echo "Checkpoint not found: $name" >&2; exit 1; }
    # Pause the WS2 runner loop so it cannot click respawn or restart minebrain mid-restore.
    pkill -STOP -f "ws2_job.sh" 2>/dev/null || true
    pkill -x minebrain 2>/dev/null || true
    # Death screen: respawn first so the normal pause -> save-and-quit-to-title path works
    # ("title-screen" on the death screen leaves the world open and the swap gets overwritten).
    sock_send "click respawn" || true
    sleep 1.5
    sock_send "close" || true
    sleep 0.5
    sock_send "pause" || true
    sock_send "click save-and-quit-to-title" || true
    sleep 3
    rm -rf "$SAVES_DIR/$WORLD"
    cp -a "$CKPT_DIR_SRC" "$SAVES_DIR/$WORLD"
    for _ in 1 2 3; do
      out="$(sock_send "open $WORLD" || true)"
      case "$out" in *"already open"*) sleep 2 ;; *) break ;; esac
    done
    sleep 3.5
    pkill -CONT -f "ws2_job.sh" 2>/dev/null || true
    echo "Restored checkpoint: $name -> $WORLD"
    ;;
  *)
    echo "Usage: $0 {save <name>|restore <name>|list}" >&2
    exit 1
    ;;
esac
