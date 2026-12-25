#!/usr/bin/env bash
# Launch low-RAM Horizon + Mine-Brain test instance(s) in Hyprland as user systemd services.
# Default: 1 single ultra-low-RAM instance on Workspace 2 (safe for 8 GB hosts).
# Pass --dual to also launch a second instance on Workspace 3.
set -euo pipefail

REPO_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
# Prefer clean vanilla Horizon client (zero Baritone / Mors mod needed); fall back to HORIZON_CTL override.
if [[ -n "${HORIZON_CTL:-}" && -x "${HORIZON_CTL}" ]]; then
  HCTL="${HORIZON_CTL}"
else
  HCTL="$(find "${HOME}/.local/share/horizon-launcher/versions" "${HOME}/.local/share/horizon-offline-launcher/versions" -maxdepth 3 -name horizon-ctl -type f 2>/dev/null | sort | tail -n 1 || true)"
  if [[ -z "$HCTL" ]]; then
    HCTL="$(find "${HOME}/Apps/mors-baritone/versions" -maxdepth 3 -name horizon-ctl -type f 2>/dev/null | sort | tail -n 1 || true)"
  fi
fi
if [[ -z "$HCTL" || ! -x "$HCTL" ]]; then
  echo "Error: horizon-ctl not found in ~/.local/share/horizon-launcher/versions." >&2
  exit 1
fi
STATE_DIR="${HOME}/.local/state/horizon-mine/datasets"
RUNTIME_DIR="${XDG_RUNTIME_DIR:-/run/user/$(id -u)}"
DUAL=0
NO_HACKS=1
for arg in "$@"; do
  case "$arg" in
    --dual) DUAL=1 ;;
    --no-hacks) NO_HACKS=1 ;;
    --allow-hacks) NO_HACKS=0 ;;
  esac
done

# Prefer installed binary in ~/.local/bin (offload heavy release builds to GitHub Actions).
if [[ -x "${HOME}/.local/bin/minebrain" ]]; then
  MINEBRAIN="${HOME}/.local/bin/minebrain"
elif [[ -x "${REPO_DIR}/target/release/minebrain" ]]; then
  MINEBRAIN="${REPO_DIR}/target/release/minebrain"
else
  echo "Error: minebrain binary not found in ~/.local/bin or target/release." >&2
  echo "Download a release from GitHub Actions or run ./setup.sh first." >&2
  exit 1
fi

mkdir -p "$STATE_DIR"

set_kv() {
  local file="$1" key="$2" val="$3"
  if grep -q "^${key}:" "$file" 2>/dev/null; then
    grep -v "^${key}:" "$file" > "${file}.tmp" || true
    printf '%s:%s\n' "$key" "$val" >> "${file}.tmp"
    mv "${file}.tmp" "$file"
  else
    printf '%s:%s\n' "$key" "$val" >> "$file"
  fi
}

prepare_low_ram_player_dir() {
  local pdir="$1"
  mkdir -p "$pdir"
  local opt="${pdir}/options.txt"
  local gfx="${pdir}/horizon-graphics.txt"
  local ext="${pdir}/horizon-extras.txt"

  if [[ -f "${HOME}/.local/share/horizon/options.txt" && ! -f "$opt" ]]; then
    cp "${HOME}/.local/share/horizon/options.txt" "$opt"
  fi
  touch "$opt"
  set_kv "$opt" "pauseOnLostFocus" "false"
  set_kv "$opt" "renderDistance" "3"
  set_kv "$opt" "simulationDistance" "4"
  set_kv "$opt" "maxFps" "60"
  set_kv "$opt" "mipmapLevels" "0"
  set_kv "$opt" "particles" "2"
  set_kv "$opt" "renderClouds" '"false"'
  set_kv "$opt" "entityShadows" "false"
  set_kv "$opt" "entityDistanceScaling" "0.5"
  set_kv "$opt" "soundCategory_master" "0.0"

  if [[ -f "${HOME}/.local/share/horizon/horizon-graphics.txt" && ! -f "$gfx" ]]; then
    cp "${HOME}/.local/share/horizon/horizon-graphics.txt" "$gfx"
  fi
  touch "$gfx"
  set_kv "$gfx" "lodDistance" "0"
  set_kv "$gfx" "resolutionScale" "70"
  set_kv "$gfx" "targetFps" "60"
  set_kv "$gfx" "batteryMode" "false"
  set_kv "$gfx" "animatedTextures" "false"
  set_kv "$gfx" "sky" "false"
  set_kv "$gfx" "fog" "false"
  set_kv "$gfx" "weather" "false"
  set_kv "$gfx" "chunkUpdates" "2"
  set_kv "$gfx" "uploadBudgetKiB" "512"
  set_kv "$gfx" "workers" "1"
  set_kv "$gfx" "hdr" "false"

  if [[ -f "${HOME}/.local/share/horizon/horizon-extras.txt" && ! -f "$ext" ]]; then
    cp "${HOME}/.local/share/horizon/horizon-extras.txt" "$ext"
  fi
  if [[ -f "$ext" ]]; then
    set_kv "$ext" "noAi" "false"
    set_kv "$ext" "agentControl" "true"
  fi
}

place_window_ws() {
  local pid="$1" ws="$2"
  command -v hyprctl >/dev/null 2>&1 || return 0
  for _ in $(seq 1 30); do
    if hyprctl clients -j | grep -q "\"pid\": ${pid}"; then
      # Float window at 720x405 on target workspace so it stays readable and low-VRAM
      hyprctl eval "for _, w in ipairs(hl.get_windows()) do if w.pid == ${pid} then hl.dispatch(hl.dsp.window.float({ window = w, action = 'on' })) hl.dispatch(hl.dsp.window.resize({ window = w, x = 720, y = 405, exact = true })) hl.dispatch(hl.dsp.window.move({ window = w, workspace = '${ws}', silent = true })) return end end" >/dev/null 2>&1 \
        || hyprctl eval "for _, w in ipairs(hl.get_windows()) do if w.pid == ${pid} then hl.dispatch(hl.dsp.window.move({ window = w, workspace = '${ws}', silent = true })) return end end" >/dev/null 2>&1 \
        || true
      return 0
    fi
    sleep 0.5
  done
}

start_instance() {
  local tag="$1" ws="$2" world="$3" seed="$4"
  local unit="minebrain-${tag}"
  local sock="${RUNTIME_DIR}/horizon-${tag}.sock"
  local pdir="${STATE_DIR}/player_${tag}"
  local inc_log="${STATE_DIR}/${tag}_incidents.jsonl"
  local out_log="${STATE_DIR}/${tag}_runner.log"
  local mem_file="/tmp/minebrain_${tag}_mem.json"
  local job_sh="${STATE_DIR}/${tag}_job.sh"

  systemctl --user stop "${unit}.service" >/dev/null 2>&1 || true
  systemctl --user reset-failed "${unit}.service" >/dev/null 2>&1 || true
  rm -f "$sock" "$mem_file"
  prepare_low_ram_player_dir "$pdir"

  cat > "$job_sh" <<EOF
#!/usr/bin/env bash
set -u
export HORIZON_CTL="${HCTL}"
export HORIZON_SOCKET="${sock}"
export MINEBRAIN_LOG_MODE=incidents
export MINEBRAIN_LOG_PATH="${inc_log}"
export MINEBRAIN_MEMORY_PATH="${mem_file}"
exec >"${out_log}" 2>&1

echo "[\$(date +%H:%M:%S)] [${tag}] Launching low-RAM Horizon (world=${world}, seed=${seed}, rd=3, 720x405)..."
"${HCTL}" --socket "${sock}" launch --world "${world}" --seed "${seed}" --wait --render-distance 3 --width 720 --height 405 --player-dir "${pdir}" >/dev/null
if ! "${HCTL}" --socket "${sock}" state >/dev/null 2>&1; then
  echo "[\$(date +%H:%M:%S)] [${tag}] ERROR: Horizon did not start."
  exit 1
fi
echo "[\$(date +%H:%M:%S)] [${tag}] Game ready on ${sock} (Horizon-Native, zero Baritone/Mors). Starting incident-only HTN run-chain loop."
if [[ "${NO_HACKS}" -eq 1 && "${HCTL}" == *"mors-baritone"* ]]; then
  echo "[\$(date +%H:%M:%S)] [${tag}] Disabling Mors hack-client modules (profile NoHacks)..."
  MORS_DIR="\${HOME}/.local/share/horizon/horizon-mods/.horizon-mod-data/mors/profiles"
  if [[ -d "\$MORS_DIR" ]]; then
    printf '# mors profile 1\noff auto_reconnect\noff inventory_move\noff seed_cracker\noff anti_exploit\noff anti_vanish\noff waypoints\noff staff_alert\noff macros\n' > "\${MORS_DIR}/NoHacks.mors"
  fi
  "${HCTL}" --socket "${sock}" chat ".profile load NoHacks" >/dev/null 2>&1 || true
  sleep 0.5
fi
cd "${REPO_DIR}"
cycle=0
while true; do
  cycle=\$((cycle + 1))
  if ! "${HCTL}" --socket "${sock}" state >/dev/null 2>&1; then
    echo "[\$(date +%H:%M:%S)] [${tag}] Game socket closed; stopping."
    break
  fi
  echo "[\$(date +%H:%M:%S)] [${tag}] cycle \${cycle}: minebrain run-chain 00_get_wood"
  "${MINEBRAIN}" run-chain 00_get_wood || true
  "${HCTL}" --socket "${sock}" respawn >/dev/null 2>&1 || true
  deaths="\$(grep -c '"player_death"' "${inc_log}" 2>/dev/null || true)"
  deaths="\${deaths:-0}"
  if [[ "\$deaths" -gt 0 && \$(( deaths % 2 )) -eq 0 ]]; then
    echo "[\$(date +%H:%M:%S)] [${tag}] [ANALYSIS_DUE] Reached \${deaths} deaths — stash snapshot for full review."
    tail -n 10 "${inc_log}" > "${STATE_DIR}/${tag}_death_checkpoint_\${deaths}.jsonl" 2>/dev/null || true
  fi
  sleep 5
done
EOF
  chmod +x "$job_sh"

  echo "[${tag}] Starting low-RAM unit ${unit}.service (workspace ${ws}, MemoryHigh=768M, MemoryMax=1200M)..."
  systemd-run --user --unit="${unit}" \
    --property="MemoryHigh=768M" \
    --property="MemoryMax=1200M" \
    --setenv="WAYLAND_DISPLAY=${WAYLAND_DISPLAY:-wayland-1}" \
    --setenv="DISPLAY=${DISPLAY:-:0}" \
    --setenv="XDG_RUNTIME_DIR=${RUNTIME_DIR}" \
    --setenv="HYPRLAND_INSTANCE_SIGNATURE=${HYPRLAND_INSTANCE_SIGNATURE:-}" \
    --setenv="XDG_CURRENT_DESKTOP=${XDG_CURRENT_DESKTOP:-Hyprland}" \
    --setenv="HOME=${HOME}" \
    --setenv="PATH=${PATH}" \
    "$job_sh"

  for _ in $(seq 1 45); do
    if [[ -S "$sock" ]]; then
      break
    fi
    sleep 1
  done
  local pid
  pid="$(pgrep -f "horizon-client.*${sock}" | head -n 1 || true)"
  if [[ -n "$pid" ]]; then
    place_window_ws "$pid" "$ws"
  fi
}

if [[ "$DUAL" -eq 0 ]]; then
  systemctl --user stop minebrain-ws3.service >/dev/null 2>&1 || true
  start_instance "ws2" 2 "DragonTest_WS2" 1024
  echo "Single low-RAM instance running on Workspace 2."
  echo "Incident log: ${STATE_DIR}/ws2_incidents.jsonl"
  echo "Stop anytime: systemctl --user stop minebrain-ws2"
else
  start_instance "ws2" 2 "DragonTest_WS2" 1024
  start_instance "ws3" 3 "DragonTest_WS3" 2048
  echo "Dual low-RAM instances running on Workspaces 2 and 3."
  echo "Incident logs: ${STATE_DIR}/ws2_incidents.jsonl , ${STATE_DIR}/ws3_incidents.jsonl"
  echo "Stop anytime: systemctl --user stop minebrain-ws2 minebrain-ws3"
fi
