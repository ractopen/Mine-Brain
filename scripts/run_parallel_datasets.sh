#!/usr/bin/env bash
# Launch two independent Horizon + Mine-Brain datasets in Hyprland workspaces 2 and 3
# as detached user systemd services (`minebrain-ws2` and `minebrain-ws3`).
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

move_pid_to_ws() {
  local pid="$1"
  local ws="$2"
  command -v hyprctl >/dev/null 2>&1 || return 0
  # Try Hyprland Lua API (hl.dsp.window.move) then fall back to classic hyprctl dispatch.
  hyprctl eval "for _, w in ipairs(hl.get_windows()) do if w.pid == ${pid} then hl.dispatch(hl.dsp.window.move({ window = w, workspace = '${ws}', silent = true })) return end end" >/dev/null 2>&1 \
    || hyprctl eval "for _, w in ipairs(hl.get_windows()) do if w.pid == ${pid} then hl.dispatch(hl.dsp.window.move({ window = w, workspace = '${ws}' })) return end end" >/dev/null 2>&1 \
    || hyprctl dispatch movetoworkspacesilent "${ws},pid:${pid}" >/dev/null 2>&1 \
    || true
}

start_instance() {
  local tag="$1"
  local ws="$2"
  local world="$3"
  local seed="$4"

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
  prepare_player_dir "$pdir"

  cat > "$job_sh" <<EOF
#!/usr/bin/env bash
set -u
export HORIZON_CTL="${HCTL}"
export HORIZON_SOCKET="${sock}"
export MINEBRAIN_LOG_MODE=incidents
export MINEBRAIN_LOG_PATH="${inc_log}"
export MINEBRAIN_MEMORY_PATH="${mem_file}"
exec >"${out_log}" 2>&1

echo "[\$(date +%H:%M:%S)] [${tag}] Launching Horizon (world=${world}, seed=${seed})..."
OUT="\$("${HCTL}" --socket "${sock}" launch --world "${world}" --seed "${seed}" --wait --render-distance 6 --width 960 --height 540 --player-dir "${pdir}")"
GPID="\$(python3 -c 'import json,sys; print(json.loads(sys.argv[1]).get("launch",{}).get("pid",""))' "\$OUT" 2>/dev/null || true)"
echo "[\$(date +%H:%M:%S)] [${tag}] Game PID=\${GPID} ready on ${sock}."
if [[ -n "\$GPID" ]] && command -v hyprctl >/dev/null 2>&1; then
  sleep 1
  hyprctl eval "for _, w in ipairs(hl.get_windows()) do if w.pid == \${GPID} then hl.dispatch(hl.dsp.window.move({ window = w, workspace = '${ws}', silent = true })) return end end" >/dev/null 2>&1 \
    || hyprctl eval "for _, w in ipairs(hl.get_windows()) do if w.pid == \${GPID} then hl.dispatch(hl.dsp.window.move({ window = w, workspace = '${ws}' })) return end end" >/dev/null 2>&1 \
    || true
fi
for cycle in \$(seq 1 25); do
  if ! "${HCTL}" --socket "${sock}" state >/dev/null 2>&1; then
    echo "[\$(date +%H:%M:%S)] [${tag}] Game socket closed; stopping."
    break
  fi
  echo "[\$(date +%H:%M:%S)] [${tag}] cycle \${cycle}: minebrain dragon-run"
  "${MINEBRAIN}" dragon-run || true
  "${HCTL}" --socket "${sock}" respawn >/dev/null 2>&1 || true
  sleep 5
done
EOF
  chmod +x "$job_sh"

  echo "[${tag}] Starting systemd user unit ${unit}.service (workspace ${ws}, world=${world}, seed=${seed})..."
  systemd-run --user --unit="${unit}" \
    --setenv="WAYLAND_DISPLAY=${WAYLAND_DISPLAY:-wayland-1}" \
    --setenv="DISPLAY=${DISPLAY:-:0}" \
    --setenv="XDG_RUNTIME_DIR=${RUNTIME_DIR}" \
    --setenv="HYPRLAND_INSTANCE_SIGNATURE=${HYPRLAND_INSTANCE_SIGNATURE:-}" \
    --setenv="XDG_CURRENT_DESKTOP=${XDG_CURRENT_DESKTOP:-Hyprland}" \
    --setenv="HOME=${HOME}" \
    --setenv="PATH=${PATH}" \
    "$job_sh"
}

start_instance "ws2" 2 "DragonTest_WS2" 1024
start_instance "ws3" 3 "DragonTest_WS3" 2048

echo "Waiting for both Horizon sockets to come up..."
for _ in $(seq 1 45); do
  if [[ -S "${RUNTIME_DIR}/horizon-ws2.sock" && -S "${RUNTIME_DIR}/horizon-ws3.sock" ]]; then
    break
  fi
  sleep 1
done
sleep 2

for pair in "2:horizon-ws2.sock" "3:horizon-ws3.sock"; do
  ws="${pair%%:*}"
  sock="${pair#*:}"
  pid="$(pgrep -f "horizon-client.*${sock}" | head -n 1 || true)"
  if [[ -n "$pid" ]]; then
    move_pid_to_ws "$pid" "$ws"
  fi
done

if command -v hyprctl >/dev/null 2>&1; then
  hyprctl clients -j | python3 -c 'import json,sys
for c in json.load(sys.stdin):
    if c.get("class") == "horizon":
        print("Horizon window pid=", c.get("pid"), "title=", c.get("title"), "workspace=", c.get("workspace",{}).get("id"))'
fi
echo "Incident logs:"
echo "  WS2: ${STATE_DIR}/ws2_incidents.jsonl"
echo "  WS3: ${STATE_DIR}/ws3_incidents.jsonl"
echo "Stop anytime: systemctl --user stop minebrain-ws2 minebrain-ws3"
