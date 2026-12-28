<div align="center">

![Mine-Brain Banner](assets/banner.svg)

[![Rust](https://img.shields.io/badge/100%25-Pure%20Rust-f97316?style=for-the-badge&logo=rust&logoColor=white)](Cargo.toml)
[![Minecraft](https://img.shields.io/badge/Minecraft-26.4.1%20(Horizon%20Latest)-5cc94c?style=for-the-badge&logo=minecraft&logoColor=white)](https://github.com/ractopen/Mine-Brain)
[![Platform](https://img.shields.io/badge/OS-Linux-3b82f6?style=for-the-badge)](setup.sh)
[![License](https://img.shields.io/badge/License-MIT-a855f7?style=for-the-badge)](LICENSE)

### An autonomous Minecraft survival AI written in 100% pure Rust.

Drop it into a fresh survival world and watch it gather resources, fight mobs, build a Nether Portal, raid a Fortress, find the Stronghold, and take on the **Ender Dragon** — completely on its own.

[Goal & Roadmap](docs/GOAL.md) · [Architecture](docs/ARCHITECTURE.md) · [Testing Guide](docs/TESTING_RULES.md) · [Agent Playbook](AGENTS.md) · [Changelog](CHANGELOG.md)

</div>

---

> **Fair-Play Notice:** Mine-Brain is meant for **singleplayer worlds and private servers where bots are allowed**. It is MIT-licensed and contains zero game assets or third-party mod code.

---

## Why Mine-Brain?

- **100% Pure Rust:** Lightweight, fast, and self-contained — no external pathing mods or heavy runtime required.
- **Reacts Like a Player:** Blocks Creepers with a shield, fights lone mobs with spacing, dodges lava and suffocation, water-clutches falls, and eats before health gets low.
- **Adapts on the Fly:** Reads the live world every tick instead of following rigid scripts — if a pickaxe breaks, food runs out, or a Ruined Portal appears nearby, it adjusts immediately.
- **Protects Its Progress:** Sweeps dropped gear after a death (skipping lava/void traps and 5-minute despawns) and stores surplus backups in a tracked stash chest.
- **Zero-Compile Tuning:** Tweak survival thresholds and goals live in [`params.json`](params.json) while the bot is running.

---

## From Spawn to Ender Dragon

```mermaid
flowchart LR
    S0["00–02<br/>Wood, Stone<br/>Food & Bed"] --> S3["03–04<br/>Iron Kit, Diamonds<br/>Gold & Obsidian"]
    S3 --> S5["05–06<br/>Nether Portal &<br/>Fortress Blazes"]
    S5 --> S7["07–08<br/>Ender Pearls, Eyes<br/>& Stronghold"]
    S7 --> S9["09<br/>End Crystals &<br/>Ender Dragon"]
```

---

## Quick Start (Linux)

Requires **Rust >= 1.85** and the latest **Horizon** Stable Minecraft instance (Mine-Brain tracks Horizon's latest updates, currently **Minecraft 26.4.1+**).

- **Terminal-first**: Runs directly as a TUI (`minebrain tui`) or headless CLI (`minebrain run`) — no GUI wrapper needed.
- **100% Autonomous**: Runs on pure deterministic Rust logic by default; optional LLM backup is off unless enabled (`--llm` or `[L]` in TUI).

```bash
# 1. Clone and install
git clone https://github.com/ractopen/Mine-Brain.git
cd Mine-Brain
./setup.sh

# 2. Check connection
minebrain status

# 3. Open the terminal TUI (or run headless)
minebrain tui
minebrain run
```

---

## Documentation

Deep dives and developer guides live in [`docs/`](docs/):

- **[Goal & Roadmap](docs/GOAL.md)** — Stage-by-stage progression and project milestones.
- **[Architecture](docs/ARCHITECTURE.md)** — Crate layout, tick loop, voxel cache, and pathfinder internals.
- **[Testing & Training](docs/TESTING_RULES.md)** — Low-RAM Linux testing and telemetry setup.
- **[Agent Playbook](AGENTS.md)** — Autonomous SLA monitoring and hot-swap workflow.
- **[Contributing](CONTRIBUTING.md)** — Formatting, linting, testing, and PR guidelines.

---

## License

Licensed under the **[MIT License](LICENSE)** — Copyright (c) 2026 **ractopen**.
