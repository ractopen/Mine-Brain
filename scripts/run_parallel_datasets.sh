#!/usr/bin/env bash
# Launch two independent Horizon + Mine-Brain datasets in Hyprland workspaces 2 and 3.
# Logs only actionable incidents (deaths, stalls, known failure loops) to save AI tokens.
set -euo pipefail

REPO_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
MINEBRAIN="${REPO_DIR}/target/release/minebrain"
HCTL="${HORIZON_CTL:-/home/ryme/Apps/mors-baritone/versions/native-2caa528-17a7035c98a2/horizon-ctl}"
STATE_DIR="${HOME}/.local/state/horizon-mine/datasets"
RUNTIME_DIR="${XDG_RUNTIME_DIR:-/run/user/$(id -u)}"

if [[ ! -x "$MINEBRAIN" ]]; then
  echo "Building release minebrain..."
  (cd "$REPO_DIR" && cargo build --release -p mb-cli)
fi

mkdir -p "$STATE_DIR"

prepare_player_dir() {
  local pdir="$1"
  mkdir -p "$pdir"
  if [[ -f "${HOME}/.local/share/horizon/options.txt" && ! -f "${pdir}/options.txt" ]]; then
    cp "${HOME}/.local/share/horizon/options.txt" "${pdir}/options.txt"
  fi
  if [[ -f "${pdir}/options.txt" ]]; then
    sed -i 's/^pauseOnLostFocus:true$/pauseOnLostFocus:false/' "${pdir}/options.txt"
    grep -q '^pauseOnLostFocus:' "${pdir}/options.txt" || echo 'pauseOnLostFocus:false' >> "${pdir}/options.txt"
  else
    echo 'pauseOnLostFocus:false' > "${pdir}/options.txt"
  fi
  if [[ -f "${HOME}/.local/share/horizon/horizon-extras.txt" && ! -f "${pdir}/horizon-extras.txt" ]]; then
    cp "${HOME}/.local/share/horizon/horizon-extras.txt" "${pdir}/horizon-extras.txt"
  fi
  if [[ -f "${pdir}/horizon-extras.txt" ]]; then
    sed -i 's/^noAi:true$/noAi:false/' "${pdir}/horizon-extras.txt"
    sed -i 's/^agentControl:false$/agentControl:true/' "${pdir}/horizon-extras.txt"
  fi
}

move_to_workspace() {
  local ws="$1"
  local sock="$2"
  command -v hyprctl >/dev/null 2>&1 || return 0
  # Find the horizon-client PID matching this control socket
  local pid=""
  for _ in $(seq 1 20); do
    pid="$(pgrep -f "horizon-client.*${sock}" | head -n 1 || true)"
    if [[ -n "$pid" ]]; then
      if hyprctl clients -j | grep -q "\"pid\": ${pid}"; then
        hyprctl dispatch movetoworkspacesilent "${ws},pid:${pid}" >/dev/null 2>&1 || true
        return 0
      fi
    fi
    sleep 0.5
  done
}

start_instance() {
  local tag="$1"
  local ws="$2"
  local world="$3"
  local seed="$4"

  local sock="${RUNTIME_DIR}/horizon-${tag}.sock"
  local pdir="${STATE_DIR}/player_${tag}"
  local inc_log="${STATE_DIR}/${tag}_incidents.jsonl"
  local out_log="${STATE_DIR}/${tag}_runner.log"
  local mem_file="/tmp/minebrain_${tag}_mem.json"

  rm -f "$sock" "$mem_file"
  prepare_player_dir "$pdir"

  echo "[${tag}] Launching Horizon (world=${world}, seed=${seed}) -> workspace ${ws}..."
  if command -v hyprctl >/dev/null 2>&1; then
    hyprctl dispatch exec "[workspace ${ws} silent] ${HCTL} --socket ${sock} launch --world ${world} --seed ${seed} --wait --render-distance 6 --width 960 --height 540 --player-dir ${pdir}" >/dev/null
  else
    "${HCTL}" --socket "${sock}" launch --world "${world}" --seed "${seed}" --wait --render-distance 6 --width 960 --height 540 --player-dir "${pdir}" >"${STATE_DIR}/${tag}_launch.log" 2>&1 &
  fi

  # Wait for socket to answer before starting minebrain
  for _ in $(seq 1 90); do
    if [[ -S "$sock" ]] && "${HCTL}" --socket "$sock" state >/dev/null 2>&1; then
      break
    fi
    sleep 1
  done
  move_to_workspace "$ws" "$sock"

  if ! "${HCTL}" --socket "$sock" state >/dev/null 2>&1; then
    echo "[${tag}] ERROR: Horizon socket ${sock} did not become ready." >&2
    return 1
  fi

  echo "[${tag}] Ready on ${sock}. Starting incident-only minebrain dragon-run loop..."
  nohup bash -c '
    export HORIZON_CTL="'"${HCTL}"'"
    export HORIZON_SOCKET="'"${sock}"'"
    export MINEBRAIN_LOG_MODE=incidents
    export MINEBRAIN_LOG_PATH="'"${inc_log}"'"
    export MINEBRAIN_MEMORY_PATH="'"${mem_file}"'"
    for cycle in $(seq 1 20); do
      if ! "${HORIZON_CTL}" --socket "${HORIZON_SOCKET}" state >/dev/null 2>&1; then
        echo "[cycle ${cycle}] Game socket closed; stopping runner."
        break
      fi
      echo "[cycle ${cycle}] Starting minebrain dragon-run..."
      "'"${MINEBRAIN}"'" dragon-run || true
      # If dead, respawn cleanly before next cycle
      "${HORIZON_CTL}" --socket "${HORIZON_SOCKET}" respawn >/dev/null 2>&1 || true
      sleep 5
    done
  ' >"${out_log}" 2>&1 &
  echo $! > "${STATE_DIR}/${tag}_runner.pid"
  echo "[${tag}] Runner PID $(cat "${STATE_DIR}/${tag}_runner.pid") | incidents -> ${inc_log}"
}

start_instance "ws2" 2 "DragonTest_WS2" 1024
start_instance "ws3" 3 "DragonTest_WS3" 2048
echo "Both parallel datasets are running on workspaces 2 and 3."
