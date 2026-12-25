# Pure-Rust Hybrid Game-AI Architecture (`ARCHITECTURE.md`)

**Mine-Brain** is a pure-Rust, MIT-licensed 8-crate Cargo workspace combining **four complementary game-AI layers** with pluggable motor backends (Horizon socket/CLI, Baritone, optional external MCP HTTP, or the clean-room pure-Rust `mb-physics` + `mb-pathfinder` native motor).

---

## Layered Architecture Overview

```mermaid
flowchart TD
    L0["Layer 0: Hardline Rules (rules/mc-26.3/rules.json, crates/mb-rules/)"]
    L1["Layer 1: Sub-Second Reflex Arbiter (crates/mb-ai/src/ai/brain.rs)"]
    L2["Layer 2: Utility AI + Aim/MLG (crates/mb-ai/src/ai/combat.rs, crates/mb-ai/src/actions/tools.rs)"]
    L3A["Layer 3A: GOAP Planner (crates/mb-ai/src/ai/goap.rs + rules/mc-26.3/goap_actions.json)"]
    L3B["Layer 3B: HTN Workflows (crates/mb-ai/src/ai/task_engine.rs + tasks/*.json)"]
    L4["Layer 4: Transport, Baritone & Native Motor (crates/mb-transport/, crates/mb-physics/, crates/mb-pathfinder/, crates/mb-core/src/runlog.rs)"]

    L0 --> L1
    L0 --> L2
    L0 --> L3A
    L1 -->|Preempts on danger| L4
    L2 -->|Scores Combat / Tools / Recovery| L1
    L3A -->|Dynamic craft & resource chains| L3B
    L3B -->|Executes milestones| L4
    L4 -->|JSONL Telemetry & Incidents| L2
```

---

## Workspace Crates

| Crate | Path | Role |
| :--- | :--- | :--- |
| `mb-core` | [`crates/mb-core/src/`](../crates/mb-core/src/) | Shared domain types, per-world memory, and incident-aware JSONL telemetry (`runlog.rs`). |
| `mb-rules` | [`crates/mb-rules/src/`](../crates/mb-rules/src/) | Versioned Layer-0 rule-pack loader (`rules/mc-26.3/`, `rules/mc-1.21.11/`) with schema validation. |
| `mb-transport` | [`crates/mb-transport/src/`](../crates/mb-transport/src/) | `CtlClient` trait, persistent loopback NDJSON socket (`horizon_socket.rs`), `horizon-ctl` CLI fallback (`horizon_cli.rs`), and optional external MCP HTTP client (`mcp_http.rs`). |
| `mb-physics` | [`crates/mb-physics/src/`](../crates/mb-physics/src/) | Clean-room Minecraft player tick kinematics (gravity, drag, friction, jump, sprint-jump) and AABB collision. |
| `mb-pathfinder` | [`crates/mb-pathfinder/src/`](../crates/mb-pathfinder/src/) | Clean-room 3D binary-heap A* supporting walk, diagonal, step-up, 1-3 block jumps, lava/void avoidance, tool-aware mining, pillaring, and bridging. |
| `mb-ai` | [`crates/mb-ai/src/`](../crates/mb-ai/src/) | Layer-1 reflex arbiter, Layer-2 utility combat & tool economics, WindMouse aim/ballistics/MLG, GOAP + HTN engine, Baritone bridge, and `NativePhysicsController`. |
| `mb-cli` | [`crates/mb-cli/src/`](../crates/mb-cli/src/) | Headless `minebrain` binary (`status`, `goap`, `dragon-plan`, `dragon-run`, `log`, `bench`, `deaths`, `mcp`, `--backend socket|cli|mcp|native`). |
| `mb-gui` | [`crates/mb-gui/src/`](../crates/mb-gui/src/) | Pure-Rust Linux native `minebrain-gui` built with `eframe`/`egui` and JSON themes under [`themes/`](../themes/). |

---

## Layer-by-Layer Responsibilities

### Layer 0 — Hardline Game Rules (`rules/mc-26.3/rules.json`, `rules/mc-1.21.11/rules.json`)
Immutable Minecraft physics laws stored in pure JSON (zero recompilation for new versions):
- **Harvest Tier Laws (`harvest_rules`):** Enforced as a hard gate before every `bmine` and inside `mb-pathfinder` (`obsidian` requires `diamond+`, `diamond_ore`/`gold_ore` require `iron+`, `iron_ore` requires `stone+`, `stone`/`coal_ore` require `wooden+`).
- **Mob Profiles (`mob_profiles`):** Sight/aggro distance, base vs shielded threat weight, ranged/blast flag, and `avoid_only` flag (`creeper`, `warden`, `piglin_brute`, `ghast`).
- **Reflex Thresholds (`reflex_thresholds`):** HP abort floor, eat triggers, Creeper evade/ambush radii, win/flee power ratios, Nether water evaporation, and Piglin `golden_boots` rule.

### Layer 1 — Preemptive Reflex Arbiter (`crates/mb-ai/src/ai/brain.rs`)
Interrupts active macro waits via `crates/mb-ai/src/tick.rs` the instant survival is threatened:
1. **`ImmediateEvade`:** Unshielded Creeper within `5.5m` -> pause, place blast block, backpedal.
2. **`LeaveImmediately`:** Outmatched by incoming mob swarm OR unshielded Creeper within ambush range -> `/b invert`.
3. **`BlockOff`:** Seal narrow tunnels with cobble/dirt when low HP or outnumbered.
4. **`EngageWin`:** Engage only when `player_power >= threat * win_ratio` (jump-crits + directional offhand `shield`).
5. **Auto-Eat & Safety Abort:** Pause -> eat -> resume when `food <= 12` or `hp <= 14`; hard stop on `hp <= 8.0`.

### Layer 2 — Continuous Utility AI, Aim & Recovery (`crates/mb-ai/src/ai/combat.rs`, `crates/mb-ai/src/actions/tools.rs`, `crates/mb-ai/src/actions/baritone_recovery.rs`)
- **Combat Power vs 16m Sight Threat:** Weights weapon tier, worn armor (`0..4`), offhand shield (`+25`), HP ratio, and adaptive win/loss memory (`learned_threat_multiplier`).
- **Aim, Ballistics & Clutch (`crates/mb-ai/src/ai/aim_windmouse.rs`, `ballistics.rs`, `mlg.rs`):** Smooth WindMouse camera trajectories, bow/ender-pearl pitch solving, and water/pearl fall-clutch timing.
- **Tool Economics (`crates/mb-ai/src/actions/tools.rs`):** Speed-vs-scarcity pickaxe selection for X-Ray vs Legit modes.
- **Death-Loot Recovery & Stuck Math (`crates/mb-ai/src/actions/baritone_recovery.rs`):** Filters lava/fire/void/TNT loss and 300s despawn clock; compares escape time vs clean re-gear time.

### Layer 3 — Hybrid GOAP + HTN Macro Planner
- **GOAP (`crates/mb-ai/src/ai/goap.rs` + `rules/mc-26.3/goap_actions.json`):** Backward-chaining lowest-cost planner (`minebrain goap iron_armor`, `minebrain goap dragon_defeated`).
- **HTN Workflows (`crates/mb-ai/src/ai/task_engine.rs` + `tasks/*.json`):** Declarative JSON workflows (`tasks/00_get_wood.json` .. `tasks/09_end_crystals_and_dragon.json`, `tasks/recover_loot.json`).

### Layer 4 — Motor Control, Inventory Hygiene & Telemetry
- **Motor Control:** Native Baritone bridge (`crates/mb-ai/src/actions/baritone.rs`), pure-Rust native motor (`crates/mb-ai/src/actions/native_motor.rs`), or optional external MCP HTTP (`crates/mb-transport/src/mcp_http.rs`).
- **Inventory Hygiene (`crates/mb-ai/src/actions/inventory.rs`):** Deterministic hotbar sorting, armor/shield equipping, clutter eviction, and stack merging.
- **Telemetry (`crates/mb-core/src/runlog.rs`):** Structured JSONL logging (`minebrain log 20`, `minebrain deaths 10`), with token-efficient `MINEBRAIN_LOG_MODE=incidents` support documented in [`docs/TESTING_RULES.md`](TESTING_RULES.md).

---

## Scaling to Future Minecraft Versions
- **New Minecraft Version (e.g. `26.4`):** Add `rules/mc-26.4/rules.json` and `rules/mc-26.4/goap_actions.json`, register the version in `crates/mb-rules/src/lib.rs`, and run `cargo test --workspace`.
- **New Mob / Boss:** Add 1 JSON entry to `mob_profiles` in `rules/mc-26.3/rules.json`.
- **New Goal / Route:** Add 1 JSON task card in `tasks/` or 1 action in `rules/mc-26.3/goap_actions.json`.
