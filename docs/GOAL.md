# Project Goal & Vision (`GOAL.md`)

## Objective
Build a modular, 100% pure-Rust, MIT-licensed autonomous Minecraft player for **Horizon (Minecraft: Java Edition 26.3 / 1.21.11)** on **Linux** that combines **native Baritone (`baritone-rs`)**, optional external MCP HTTP, and a clean-room pure-Rust pathfinder (`mb-physics` + `mb-pathfinder`) to play Survival **from a fresh spawn to killing the Ender Dragon and entering the Exit Portal**.

---

## Core Architecture

1. **Multi-Backend Motor Layer (`crates/mb-transport/`, `crates/mb-physics/`, `crates/mb-pathfinder/`):**
   - Drives Horizon via persistent NDJSON socket, `horizon-ctl` CLI (`HORIZON_SOCKET` for isolated instances), optional external MCP HTTP, or `--backend native` (`NativePhysicsController`).
2. **Declarative JSON Task Engine (`tasks/*.json` + `crates/mb-ai/src/ai/task_engine.rs`):**
   - Editable JSON workflows (`00_get_wood.json` .. `09_end_crystals_and_dragon.json`, plus `recover_loot.json`) with `skip_if`, `if`/`else`, and `"next"` chaining (`minebrain run-task`, `minebrain run-chain`).
3. **Smart Survival Decision Systems (`crates/mb-ai/`):**
   - **Tactical Combat, Aim & MLG:** 16m threat scoring, headroom jump-crits, directional offhand shield blocking, WindMouse smooth aiming, bow/pearl ballistics, and water/pearl fall clutches.
   - **Tool & Gear Economics:** Fast bootstrap, speed-vs-scarcity pickaxe selection, verified portal framing, and automatic hotbar/armor inventory hygiene.
   - **Smart Death & Loop Recovery:** Evaluates loot recovery vs clean re-gear, clears Baritone + Mors waypoints, and detects repeated non-progressing phase loops.
4. **Incident-Only Telemetry Loop (`crates/mb-core/src/runlog.rs`):**
   - Supports `MINEBRAIN_LOG_MODE=incidents` so automated testing writes compact failure/death records with 5-step breadcrumbs instead of multi-megabyte logs.

---

## Target Milestones

- [x] Pure-Rust 8-crate Cargo workspace (`v0.4.0`), MIT licensed, zero Python files
- [x] Clean-room `mb-physics`, `mb-pathfinder` (3D A* + mine/pillar/bridge), WindMouse aim/ballistics/MLG, and `--backend native`
- [x] Pure-Rust Linux `minebrain-gui` (`eframe`/`egui` + JSON themes) and GitHub Actions CI + Release workflow
- [x] Stateless low-RAM Linux testing protocol (`docs/TESTING_RULES.md`) with incident-only logging
- [ ] Full uninterrupted Survival -> Nether Portal -> Fortress Blaze Rods -> Ender Pearls -> Stronghold -> End Crystals -> **Ender Dragon Kill** verified live
