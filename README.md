<div align="center">

![Mine-Brain Banner](assets/banner.svg)

[![Minecraft](https://img.shields.io/badge/Minecraft-26.3%20%7C%201.21.11-5cc94c?style=for-the-badge&logo=minecraft&logoColor=white)](https://github.com/ractopen/Mine-Brain)
[![Rust](https://img.shields.io/badge/Rust-Pure%20Rust%20Workspace-f97316?style=for-the-badge&logo=rust&logoColor=white)](Cargo.toml)
[![Architecture](https://img.shields.io/badge/AI-GOAP%20%2B%20HTN%20%2B%20Utility%20%2B%20Reflex-4ef2e8?style=for-the-badge)](docs/ARCHITECTURE.md)
[![Platform](https://img.shields.io/badge/OS-Linux-3b82f6?style=for-the-badge)](setup.sh)
[![License](https://img.shields.io/badge/License-MIT-a855f7?style=for-the-badge)](LICENSE)

**A 100% pure-Rust, MIT-licensed 4-layer autonomous Minecraft Game-AI for vanilla Horizon.**
_From empty-handed survival spawn to killing the Ender Dragon — 100% Horizon-Native (`horizon-ctl` + clean-room Rust 3D A* `mb-pathfinder`), with zero Baritone or Mors mod required._

[Goal & Roadmap](docs/GOAL.md) | [Architecture](docs/ARCHITECTURE.md) | [Testing Rules](docs/TESTING_RULES.md) | [Dragon Runbook](docs/DRAGON_RUN_LOG.md) | [Changelog](CHANGELOG.md)

</div>

---

> **Fair-Play Notice:** Mine-Brain is an external automation brain designed for **singleplayer worlds and private SMPs where bots/automation are explicitly allowed**. It contains zero Mojang, Horizon, or GPL source code or game assets.

---

## How Mine-Brain Thinks (4-Layer Hybrid AI)

```mermaid
flowchart LR
    L0["Layer 0<br/>Hardline MC Rules<br/>(rules/mc-26.3/rules.json)"]
    L1["Layer 1<br/>Reflex Arbiter<br/>(Evade / Leave / Shield / Eat)"]
    L2["Layer 2<br/>Utility AI + Aim/MLG<br/>(16m Threat / Tools / Recovery)"]
    L3["Layer 3<br/>GOAP + HTN Planner<br/>(goap_actions.json + tasks/*.json)"]
    L4["Layer 4<br/>Horizon-Native + Rust 3D A*<br/>(Socket / CLI / mb-pathfinder / MCP)"]

    L0 --> L1
    L0 --> L2
    L0 --> L3
    L3 --> L4
    L2 --> L1
    L1 -->|Preempts on Danger| L4
    L4 -->|Incident JSONL Telemetry| L2
```

| Layer | Implementation | Key Capabilities |
| :--- | :--- | :--- |
| **Layer 0 — Hardline Laws** | [`rules/mc-26.3/rules.json`](rules/mc-26.3/rules.json) & [`crates/mb-rules/`](crates/mb-rules/) | Versioned harvest-tier laws (`26.3`, `1.21.11`), mob sight ranges, threat weights, and Nether/Piglin rules. |
| **Layer 1 — Reflex Arbiter** | [`crates/mb-ai/src/ai/brain.rs`](crates/mb-ai/src/ai/brain.rs) | Sub-second interruptible tick preemption: Creeper blast-block + sprint evade, corridor `BlockOff`, offhand shield blocking, drowning/suffocation/lava escape, and auto-eat. |
| **Layer 2 — Utility, Aim & MLG** | [`crates/mb-ai/src/ai/combat.rs`](crates/mb-ai/src/ai/combat.rs) / [`crates/mb-ai/src/ai/aim_windmouse.rs`](crates/mb-ai/src/ai/aim_windmouse.rs) / [`crates/mb-ai/src/actions/tools.rs`](crates/mb-ai/src/actions/tools.rs) | 16m threat scoring with unshielded/unarmored safety guards, WindMouse smooth aiming, bow/pearl ballistic pitch solver, water/pearl fall clutches, and 0ms exact per-block tool selection. |
| **Layer 3 — GOAP + HTN** | [`crates/mb-ai/src/ai/goap.rs`](crates/mb-ai/src/ai/goap.rs) / [`crates/mb-ai/src/ai/task_engine.rs`](crates/mb-ai/src/ai/task_engine.rs) | Backward-chaining GOAP planner (`rules/mc-26.3/goap_actions.json`) and modular HTN JSON task cards (`tasks/00_get_wood.json` .. `tasks/09_end_crystals_and_dragon.json`). |
| **Layer 4 — Horizon-Native Engine** | [`crates/mb-transport/`](crates/mb-transport/) / [`crates/mb-physics/`](crates/mb-physics/) / [`crates/mb-pathfinder/`](crates/mb-pathfinder/) / [`crates/mb-ai/src/actions/horizon_path.rs`](crates/mb-ai/src/actions/horizon_path.rs) | Persistent loopback NDJSON socket to vanilla Horizon (`horizon-ctl`), bulk `blocks` (`32x32x32` voxel box) + `light` sky-light checks, clean-room 3D A* tunneling/pillaring/bridging (MC 26.3 `leaf_litter`-aware), safe 2x1 staircase stone digging, direct tree chopping & vein mining, optional external MCP HTTP, and incident-only JSONL telemetry. Zero Baritone or Mors mod required. |

---

## Quick Start (Linux)

### 1. Build & Install (`minebrain` + `minebrain-gui`)

Requires Rust `>= 1.85` (edition 2024).

```bash
git clone https://github.com/ractopen/Mine-Brain.git
cd Mine-Brain
./setup.sh
```

`setup.sh` builds both release binaries (`CARGO_BUILD_JOBS=2` by default to keep RAM usage low), symlinks `minebrain` and `minebrain-gui` into `~/.local/bin`, installs JSON themes into `~/.config/minebrain/themes/`, and configures Horizon for background control (`pauseOnLostFocus:false`, `agentControl:true`).

### 2. Run Mine-Brain (CLI, Native GUI, or Low-RAM Background Test)

```bash
# Launch the pure-Rust egui control panel (Wayland/X11 + JSON themes)
minebrain-gui

# Run full autonomous HTN progression (00_get_wood -> 09_end_crystals_and_dragon) on vanilla Horizon
minebrain run-chain 00_get_wood

# Select transport backend (socket | cli | mcp | native) or Minecraft rule pack (26.3 | 1.21.11)
minebrain --backend socket --mc-version 26.3 status
minebrain --backend cli dragon-plan

# Dynamic GOAP lowest-cost planning from live inventory
minebrain goap iron_armor
minebrain goap diamond_pickaxe
minebrain goap dragon_defeated

# Inspect telemetry, deaths, or benchmark transport latency
minebrain log 20
minebrain deaths 10
minebrain bench 50
minebrain mcp status

# Launch low-RAM background test instance on Hyprland Workspace 2 (incident-only logs)
./scripts/run_parallel_datasets.sh
```

Themes can be customized as JSON files in [`themes/`](themes/) or `~/.config/minebrain/themes/`.

---

## Repository Structure

```text
Mine-Brain/
├── assets/                  # SVG banner and branding assets
├── crates/
│   ├── mb-core/             # Core types, world memory, incident-aware JSONL runlog
│   ├── mb-rules/            # Versioned Layer-0 rule loader (mc-26.3, mc-1.21.11)
│   ├── mb-transport/        # CtlClient trait, NDJSON socket, horizon-ctl CLI, optional MCP HTTP
│   ├── mb-physics/          # Clean-room Minecraft player kinematics & AABB collision
│   ├── mb-pathfinder/       # Clean-room 3D A* (walk, jump, step-up, mine, pillar, bridge)
│   ├── mb-ai/               # Reflex, Utility, Aim/MLG, GOAP, HTN, Baritone & native motor
│   ├── mb-cli/              # `minebrain` headless CLI binary
│   └── mb-gui/              # `minebrain-gui` native Linux egui control panel
├── docs/                    # GOAL.md, ARCHITECTURE.md, TESTING_RULES.md, DRAGON_RUN_LOG.md
├── rules/                   # mc-26.3/ and mc-1.21.11/ JSON rule & GOAP packs
├── scripts/                 # Low-RAM Linux test runner (`run_parallel_datasets.sh`)
├── tasks/                   # Declarative HTN JSON workflows (00_get_wood..09_dragon, recover_loot)
├── themes/                  # JSON GUI themes (`obsidian-dark.json`, `emerald-light.json`)
├── setup.sh                 # POSIX-safe Linux build & install script
├── CHANGELOG.md             # Release history
└── LICENSE                  # MIT License
```

---

## Verification & Testing

```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

See [`docs/TESTING_RULES.md`](docs/TESTING_RULES.md) for stateless testing rules, token-efficient incident-only logging (`MINEBRAIN_LOG_MODE=incidents`), and low-RAM Horizon tuning.

---

## Contributing

Read [`CONTRIBUTING.md`](CONTRIBUTING.md) before opening Issues or Pull Requests. All contributions must keep source files at `<= 350` lines, avoid `.unwrap()`/`.expect()` outside tests, and stay 100% clean-room MIT-licensed Rust.

---

## License

Licensed under the **[MIT License](LICENSE)** — Copyright (c) 2026 **ractopen**.
