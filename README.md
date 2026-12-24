<div align="center">

![Mine-Brain Banner](assets/banner.svg)

[![Minecraft](https://img.shields.io/badge/Minecraft-26.3-5cc94c?style=for-the-badge&logo=minecraft&logoColor=white)](https://github.com/ractopen/Mine-Brain)
[![Rust](https://img.shields.io/badge/Rust-Core%20Engine-f97316?style=for-the-badge&logo=rust&logoColor=white)](Cargo.toml)
[![Architecture](https://img.shields.io/badge/AI-GOAP%20%2B%20HTN%20%2B%20Utility%20%2B%20Reflex-4ef2e8?style=for-the-badge)](docs/ARCHITECTURE.md)
[![Platforms](https://img.shields.io/badge/OS-Linux%20%7C%20macOS%20%7C%20Windows-3b82f6?style=for-the-badge)](README.md)
[![License](https://img.shields.io/badge/License-PolyForm%20Noncommercial%201.0.0-a855f7?style=for-the-badge)](LICENSE)

**An autonomous, 4-layer Minecraft Survival Game-AI built in Rust.**
_Baritone is the legs. Mine-Brain is the brain — from empty-handed spawn to killing the Ender Dragon._

[Goal & Roadmap](docs/GOAL.md) • [4-Layer Architecture](docs/ARCHITECTURE.md) • [Dragon Runbook](docs/DRAGON_RUN_LOG.md) • [Changelog](CHANGELOG.md)

</div>

---

> **Fair-Play Notice:** Mine-Brain is an external automation brain designed for **singleplayer worlds and private SMPs where bots/automation are explicitly allowed**. It contains zero Mojang or Horizon source code or game assets.

---

## Future Plan Feature

- Autonomous Ender Spawn to Enderdragon [Testing]
- One Block Skyblock [On Hold]
- Auto Create Farm from schematics [On Hold]
- Presets [Testing]
- Add Macro [Testing]

---

## How Mine-Brain Thinks (4-Layer Hybrid AI)

Instead of brittle scripts or massive `if/else` chains, Mine-Brain pairs **four game-AI algorithms** on top of **Horizon + Native Baritone**:

```mermaid
flowchart LR
    L0["Layer 0<br/>Hardline MC Rules<br/>(rules/mc-26.3/rules.json)"]
    L1["Layer 1<br/>Reflex Arbiter<br/>(Evade / Leave / Shield / Eat)"]
    L2["Layer 2<br/>Utility AI + Learning<br/>(16m Threat / Tools / Recovery)"]
    L3["Layer 3<br/>GOAP + HTN Planner<br/>(goap_actions.json + tasks/*.json)"]
    L4["Layer 4<br/>Baritone + horizon-ctl<br/>(Motor Control + Telemetry)"]

    L0 --> L1
    L0 --> L2
    L0 --> L3
    L3 --> L4
    L2 --> L1
    L1 -->|Preempts on Danger| L4
    L4 -->|JSONL Telemetry| L2
```

| Layer                        | Responsibility                                                                          | Key Capabilities                                                                                                                                                                                                                                                            |
| :--------------------------- | :-------------------------------------------------------------------------------------- | :-------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| **Layer 0 — Hardline Laws**  | [`rules/mc-26.3/rules.json`](rules/mc-26.3/rules.json)                                  | Immutable harvest-tier gates (never mine diamond with wood/stone or obsidian without diamond), mob sight ranges, threat weights, and Nether/Piglin rules.                                                                                                                   |
| **Layer 1 — Reflex Arbiter** | [`src/ai/brain.rs`](src/ai/brain.rs)                                                    | Sub-second preemption: Creeper foot-block + backpedal (`ImmediateEvade`), outmatched retreat via `/b invert` (`LeaveImmediately`), corridor `BlockOff`, zero-DPS-loss directional offhand `shield` blocking, and auto-eat.                                                  |
| **Layer 2 — Utility AI**     | [`src/ai/combat.rs`](src/ai/combat.rs) / [`src/actions/tools.rs`](src/actions/tools.rs) | 16m aggro-sight Threat Score vs Player Combat Power (with adaptive win/loss memory), headroom-checked jump-crits, speed-vs-scarcity pickaxe economics, smart death-loot recovery (lava/void/TNT/300s despawn filtering), and stuck-vs-reset math.                           |
| **Layer 3 — GOAP + HTN**     | [`src/ai/goap.rs`](src/ai/goap.rs) / [`src/ai/task_engine.rs`](src/ai/task_engine.rs)   | Backward-chaining **GOAP** planner (`rules/mc-26.3/goap_actions.json`) solves any crafting/resource chain from live inventory; modular **HTN** workflows (`tasks/00_get_wood.json` .. `tasks/09_end_crystals_and_dragon.json`, `recover_loot.json`) drive major milestones. |
| **Layer 4 — Motor & Logs**   | [`src/actions/`](src/actions/) / [`src/core/runlog.rs`](src/core/runlog.rs)             | Native Baritone bridge (`/b` & `#`), auto log-to-plank & station-alcove crafting, automatic hotbar/armor/stack hygiene after every action, and structured JSONL telemetry (`run_events.jsonl`).                                                                             |

---

## Quick Start (One-Click Setup: Linux, macOS & Windows)

### 1. One-Click Install & Environment Check

Both setup scripts check Rust, detect your Horizon Launcher + native Baritone build, inspect your Horizon account mode (Paid Microsoft vs Offline Singleplayer), verify hack-client cheats remain OFF, run tests, build the Rust release binary, and initialize your default singleton instance folder (`~/.config/minebrain/instances/default/`) + custom themes directory.

**Linux / macOS:**

```bash
git clone https://github.com/ractopen/Mine-Brain.git
cd Mine-Brain
./setup.sh
```

**Windows (PowerShell):**

```powershell
git clone https://github.com/ractopen/Mine-Brain.git
cd Mine-Brain
.\setup.ps1
```

### 2. Run Mine-Brain (GUI, Headless CLI, or MCP)

```bash
# Launch the branded GTK4 control panel (cascading config, live hot-reload, customizable themes)
minebrain-gui

# Run fully autonomous headless Survival -> Ender Dragon
minebrain dragon-run

# Expose Mine-Brain as a headless JSON-RPC 2.0 MCP server for external AI agents
minebrain mcp

# Inspect live player state & auto-detected Dragon Run phase (G0..G11)
minebrain status
minebrain dragon-plan

# Dynamic GOAP lowest-cost planning from your current live inventory
minebrain goap iron_armor
minebrain goap diamond_pickaxe
minebrain goap dragon_defeated

# Inspect live JSONL telemetry (pos, HP, food, nearby mobs/attackers, events)
minebrain log 20
minebrain bench 10
minebrain deaths 5
```

_(Themes can be customized or imported as standard `.json` / `.css` files under `themes/` or `~/.config/minebrain/themes/`.)_

---

## Repository Structure

```text
Mine-Brain/
├── assets/                  # Custom SVG banner & branding assets
├── docs/                    # GOAL.md, ARCHITECTURE.md, AUTOMATION_GUIDE.md, DRAGON_RUN_LOG.md
├── rules/
│   └── mc-26.3/             # Versioned Layer-0 hardline rules.json & GOAP goap_actions.json
├── tasks/                   # Pure executable HTN JSON workflows (00_get_wood..09_dragon, recover_loot)
├── src/
│   ├── core/                # types.rs, ctl.rs, memory.rs, runlog.rs
│   ├── ai/                  # brain.rs, combat.rs, goap.rs, task_engine.rs
│   ├── actions/             # baritone.rs, craft.rs, inventory.rs, tools.rs, tasks.rs, dragon_run.rs
│   ├── lib.rs               # Layered crate root, re-exports & unit test suite
│   └── main.rs              # Thin cross-platform CLI entrypoint
├── bin/ & tests/            # Optional GUI wrappers & Python integration tests
├── AGENTS.md                # Engineering constitution for AI agents & contributors
├── CHANGELOG.md             # Simple, tagged release history
└── LICENSE                  # PolyForm Noncommercial License 1.0.0
```

---

## Git Branching Strategy

Scalable per Minecraft version:

- **`main`** — Always stable trunk.
- **`dev/mc-<version>`** (e.g. **`dev/mc-26.3`**, future `dev/mc-26.4`) — Active development for a Minecraft version.
- **`release/mc-<version>`** (e.g. **`release/mc-26.3`**) — Verified release branch for a Minecraft version (tagged `vX.Y.Z-mc26.3`).
- **`feat/<topic>`** / **`fix/<topic>`** — Short-lived branches off `dev/mc-<version>`.

---

## Testing

```bash
cargo test
python3 -m unittest discover -s tests -v
```

---

## Contributing & Community

**Any help is welcome!** Mine-Brain is built in the open to push autonomous Minecraft survival AI forward — whether you want to tune JSON rules (`rules/mc-26.3/`), share speedrun tactics (`tasks/`), report edge cases via `minebrain log`, test on Windows/macOS, or build new Rust AI modules:

- Read **[CONTRIBUTING.md](CONTRIBUTING.md)** for a quick guide on opening Issues and Pull Requests.
- Branch off `dev/mc-26.3` using `feat/<topic>` or `fix/<topic>`.

---

## License

Licensed under the **[PolyForm Noncommercial License 1.0.0](LICENSE)** — Copyright (c) 2026 **ractopen**. Free for personal, research, educational, and noncommercial use.
