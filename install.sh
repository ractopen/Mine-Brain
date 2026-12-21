#!/usr/bin/env bash
set -euo pipefail

REPO_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
BIN_DIR="${HOME}/.local/bin"
APP_DIR="${HOME}/.local/share/applications"
HORIZON_DIR="${HOME}/.local/share/horizon"

mkdir -p "$BIN_DIR" "$APP_DIR"
chmod +x "${REPO_DIR}/bin/horizon-mine" "${REPO_DIR}/bin/horizon-mine-gui" "${REPO_DIR}/bin/horizon-mine-tk"

ln -sfn "${REPO_DIR}/bin/horizon-mine" "${BIN_DIR}/horizon-mine"
ln -sfn "${REPO_DIR}/bin/horizon-mine-gui" "${BIN_DIR}/horizon-mine-gui"
ln -sfn "${REPO_DIR}/bin/horizon-mine-tk" "${BIN_DIR}/horizon-mine-tk"
cp "${REPO_DIR}/horizon-mine.desktop" "${APP_DIR}/horizon-mine.desktop"

# Auto-configure Horizon for background control if installed
if [[ -f "${HORIZON_DIR}/horizon-extras.txt" ]]; then
  sed -i 's/^noAi:true$/noAi:false/' "${HORIZON_DIR}/horizon-extras.txt"
  sed -i 's/^agentControl:false$/agentControl:true/' "${HORIZON_DIR}/horizon-extras.txt"
  echo "Enabled noAi:false and agentControl:true in ${HORIZON_DIR}/horizon-extras.txt"
fi

if [[ -f "${HORIZON_DIR}/options.txt" ]]; then
  sed -i 's/^pauseOnLostFocus:true$/pauseOnLostFocus:false/' "${HORIZON_DIR}/options.txt"
  echo "Set pauseOnLostFocus:false in ${HORIZON_DIR}/options.txt"
fi

echo "Installed horizon-mine to ${BIN_DIR}/horizon-mine"
echo "Run 'horizon-mine' (GTK4 GUI), 'horizon-mine --tui', or 'horizon-mine --toggle' (Hyprland toggle)."
