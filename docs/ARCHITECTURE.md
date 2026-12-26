# Mine-Brain Architecture (`v0.5` Horizon-Native)

Mine-Brain is structured as a **4-crate pure-Rust workspace** with strict one-way dependencies (`mb-cli -> mb-brain -> mb-world -> mb-protocol`) and minimal external dependencies (`serde`, `serde_json`).

```mermaid
flowchart TB
    CLI["mb-cli<br/>Thin headless binary (run, run-chain, status, bench)"]
    BRAIN["mb-brain<br/>20 Hz Tick Loop, Blackboard, Reflexes, Reactive FSM"]
    WORLD["mb-world<br/>Incremental WorldCache, 3D A*, Ballistics, MLG, Rules"]
    PROTO["mb-protocol<br/>Persistent Unix/TCP NDJSON Socket, Snapshot & RunState"]
    HORIZON["Vanilla Horizon Client (MC 26.3 / 1.21.11)"]

    CLI --> BRAIN --> WORLD --> PROTO <--> HORIZON
```

---

## 1. Crate Responsibilities

| Crate | Role | Key Modules |
| :--- | :--- | :--- |
| [`crates/mb-protocol/`](../crates/mb-protocol/) | Single persistent NDJSON socket client, reconnect backoff, structured parsers, and world-keyed persistent state. | `socket.rs`, `client.rs`, `parse.rs`, `run_state.rs`, `types.rs` |
| [`crates/mb-world/`](../crates/mb-world/) | Pure, I/O-free Minecraft world model: chunk-indexed voxel cache, slab/stair-aware 3D A\*, projectile ballistics, fall-clutch planner, and item/recipe tables. | `cache.rs`, `astar.rs`, `blocks.rs`, `rules.rs`, `recipes.rs`, `ballistics.rs`, `mlg.rs` |
| [`crates/mb-brain/`](../crates/mb-brain/) | Non-blocking 20 Hz tick engine, unified `Blackboard`, priority `Reflex > Combat > Goal` layer, interruptible actions, inventory/stash manager, and stages `00..09`. | `engine.rs`, `blackboard.rs`, `reflex.rs`, `action.rs`, `nav.rs`, `inventory.rs`, `craft.rs`, `smelt.rs`, `loot.rs`, `portal.rs`, `portal_build.rs`, `stages_early.rs`, `stages_nether.rs`, `stages_end.rs`, `trace.rs`, `params.rs` |
| [`crates/mb-cli/`](../crates/mb-cli/) | Thin CLI entry point (`run`, `run-chain`, `status`, `bench`) reading `HORIZON_SOCKET` and `params.json`. | `main.rs` |

---

## 2. Execution Model (20 Hz Priority Loop)

Every tick (`50ms` target):
1. **Hot-reload `params.json`** on file modification (`mtime`) with zero recompile.
2. **Refresh `Blackboard`** via the persistent socket (`state`, `inventory`, `entities`, incremental `WorldCache` sync).
3. **Evaluate Priority Reflex Layer (`reflex.rs`):**
   - Respawn + unrecoverable death detection (near-lava/fire/void/cactus/explosion skip).
   - MLG water clutch (`mb-world::mlg::plan_water_clutch`).
   - Falling sand/gravel head suffocation escape.
   - Live-verified lava, fire, and `magma_block` escape.
   - Depth-aware drowning ascent (`depth * 22 + 90` air ticks) + roofed air-pocket carve.
   - Ghast fireball deflect & Dragon's Breath dodge.
   - Shielded Creeper tank-and-retreat, aimed lone-mob melee with knockback spacing, or 16m hunger-safe escape (with dead-end tunnel barricade).
   - Interruptible ranked auto-eat (`RequestEat`).
4. **Advance Interruptible `ActiveAction` (`action.rs`):** Eating, charged bow shots (`ballistics::aim_at`), and dual-furnace `SmeltWait` (with productive local mining/chopping side-tasks) advance without blocking sleeps so reflexes preempt on the exact tick a threat appears.
5. **Select & Step Reactive FSM (`select_stage`):** Re-evaluates the current stage (`RecoverLoot`, `00_WoodBootstrap` through `09_EnderDragon`) strictly from live `Blackboard` state.

---

## 3. World-Keyed Persistence & Telemetry

- **`run_state.json` (`mb-protocol/src/run_state.rs`):** Keyed by world name so new worlds never inherit stale portal waypoints, death timestamps (`285s` 5-minute despawn cutoff), looted natural chests, or protected `"stash"` backup chests.
- **Flight Recorder (`trace.rs`):** Writes compact NDJSON events (`hp_drop`, `reflex`, `nav_stall`, `nav_oscillate`, `break_ok`, `break_fail`, `action`, `breadcrumb`) for fast live debugging with [`scripts/ws2_digest.sh`](../scripts/ws2_digest.sh).
