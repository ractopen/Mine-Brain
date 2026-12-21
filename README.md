# Horizon Auto-Miner (`horizon-mine`)

An interactive GTK4/Libadwaita control panel, terminal TUI, and preset-driven auto-miner/farmer for **Horizon** (Minecraft: Java Edition 26.3 rewritten in Rust), powered by Horizon's built-in `horizon-ctl` automation socket.

> **Disclaimer:** `horizon-mine` is an external script using Horizon's official `horizon-ctl` interface. It contains no Mojang or Horizon source code/assets and should only be used on singleplayer worlds or private SMPs where automation is allowed.

## Features

- **Native GTK4 + Libadwaita GUI & Terminal TUI:** One-click `Scan`, `Start`, `Pause`, `Stop`, `Run BG`, and Hyprland overlay toggle (`--toggle`).
- **Baritone-Style Mining Modes:**
  - `Legit Mode (exposed_only)`: Only mines blocks touching air/caves.
  - `X-Ray Tunnel (xray_tunnel)`: Tunnels toward buried ores while checking for lava hazards.
- **Auto-Replant (Saplings & Mature Crops):** Harvests mature crops (`age=7` / `age=3`) and replants seeds on farmland or saplings on valid tree soil.
- **Auto-Place & Auto-Parkour:** Bridges gaps, pillars up to high logs/ores, plugs adjacent lava, and sprint-jumps 1–3 block gaps.
- **Auto-Inventory & Auto-Resupply:** Pulls tools, food, building blocks, or seeds from main inventory (`9–35`), scans nearby chests/barrels, smelts `raw_iron` in furnaces, and crafts missing tools on a `crafting_table`.
- **Waypoints & Auto Back-to-Death:** Save named waypoints, walk to them, and automatically save a `Last Death` waypoint (with optional auto-respawn and `/back` or `goto` return).
- **Resilient Rerouting & Clean Shutdown:** Opens blocking doors/trapdoors/fence gates, tries alternate standable offsets around stairs/ledges, and terminates child `horizon-ctl` processes cleanly on exit/stop.

## Install & Horizon Integration

### Linux / macOS
```bash
git clone <your-repo-url> ~/Apps/horizon-mine
cd ~/Apps/horizon-mine
./install.sh
```

### Windows (PowerShell)
```powershell
git clone <your-repo-url> $env:USERPROFILE\Apps\horizon-mine
cd $env:USERPROFILE\Apps\horizon-mine
.\install.ps1
```

Both installers automatically enable `noAi:false`, `agentControl:true`, and `pauseOnLostFocus:false` in your Horizon config.

## Usage

- **Launch Horizon with Native Baritone (Precompiled Mors + Baritone 0.3.3):** `horizon-baritone launch --world DragonRun --wait`
- **Baritone & JSON Task Engine CLI (`horizon-mine-rs` — Linux, macOS & Windows CMD/PowerShell):**
  - `horizon-mine-rs tasks` — list all executable JSON tasks (`tasks/00_get_wood.json` .. `tasks/09_end_crystals_and_dragon.json`)
  - `horizon-mine-rs run-task 00_get_wood` — parse & execute a single JSON task with `if`/`else` branching and `skip_if` guards
  - `horizon-mine-rs run-chain 00_get_wood` (`--no-cheat` for pure legit) — run the entire Survival -> Ender Dragon JSON chain
  - `horizon-mine-rs log 20` — inspect live structured telemetry (pos, HP, food, nearby mobs/attackers, combat & craft events)
  - `horizon-mine-rs baritone help` / `horizon-mine-rs bmine 30 raw_iron iron_ore deepslate_iron_ore` / `horizon-mine-rs craft <recipe>` / `horizon-mine-rs smelt <item> [seconds]`
- **Launch GUI:** `horizon-mine` (uses native **GTK4 + Libadwaita** on Linux when available, and automatically falls back to **Tkinter** on Windows, macOS, or minimal Linux)
- **In-Game Chat Control (Any OS):** Enable **Listen In-Game Chat** in the GUI (or run `horizon-mine --listen`) and type `!mine <preset>`, `!pause`, `!resume`, `!stop`, or `!wp <name>` in Minecraft chat
- **Hyprland Overlay Toggle (Optional):** `horizon-mine --toggle`
- **Terminal TUI:** `horizon-mine --tui`
- **Background Mode:** `horizon-mine --bg iron-exposed` | `--status` | `--stop-bg`
- **Dry-Run Scan:** `horizon-mine --dry-run iron-exposed`

## Testing

```bash
cargo test
python3 -m unittest discover -s tests -v
```

## Project Vision, Architecture & Git Branch Naming Convention

- [GOAL.md](GOAL.md) — Project objective and Ender Dragon milestones.
- [ARCHITECTURE.md](ARCHITECTURE.md) — Future-proof 4-layer Hybrid Game-AI architecture (**Hardline JSON Rules + Reflex Arbiter + Utility AI + GOAP & HTN Planners**).

Branches follow the scheme **`<mc_version><d|r>`**:
- `main` — stable trunk
- `<mc_version>d` (e.g. **`26.3d`**) — active **development** branch for Minecraft `<mc_version>`
- `<mc_version>r` (e.g. **`26.3r`**) — verified **release** branch for Minecraft `<mc_version>`
