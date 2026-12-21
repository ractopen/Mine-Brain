# Future-Proof Hybrid Game-AI Architecture (`ARCHITECTURE.md`)

`horizon-mine-rs` combines **four complementary game-AI algorithms** layered on top of **Horizon + Native Baritone**, so every game situation — from 50ms Creeper reflexes to full Survival -> Ender Dragon planning — is handled by the algorithm best suited to it.

---

## Layered Architecture Overview

```mermaid
flowchart TD
    L0["Layer 0: Hardline Physics & Domain Rules (rules/minecraft_26_3.json)"]
    L1["Layer 1: Sub-Second Reflex Arbiter (src/brain.rs)"]
    L2["Layer 2: Utility AI + Adaptive Learning (src/combat.rs, src/tools.rs, src/baritone.rs)"]
    L3A["Layer 3A: GOAP Dynamic Planner (src/goap.rs + rules/goap_actions.json)"]
    L3B["Layer 3B: HTN Milestone Workflows (src/task_engine.rs + tasks/*.json)"]
    L4["Layer 4: Native Baritone + horizon-ctl Motor Control & Telemetry (src/runlog.rs)"]

    L0 --> L1
    L0 --> L2
    L0 --> L3A
    L1 -->|Preempts on danger| L4
    L2 -->|Scores Combat / Tools / Recovery| L1
    L3A -->|Dynamic craft & resource chains| L3B
    L3B -->|Executes milestones| L4
    L4 -->|JSONL Events & Win/Loss Feedback| L2
```

---

## Layer-by-Layer Responsibilities

### Layer 0 — Hardline Game Rules (`rules/minecraft_26_3.json`)
Immutable Minecraft `26.3` physics laws stored in pure JSON (zero recompilation to update for new MC versions):
- **Harvest Tier Laws (`harvest_rules`):** Enforced as a hard gate before every `bmine` (`obsidian` requires `diamond+`, `diamond_ore`/`gold_ore` require `iron+`, `iron_ore` requires `stone+`, `stone`/`coal_ore` require `wooden+`, logs/dirt allow `hand`).
- **Mob Profiles (`mob_profiles`):** Sight/aggro distance (`16m`–`64m`), base vs shielded threat weight, ranged/blast flag, `avoid_only` flag (`creeper`, `warden`, `piglin_brute`, `ghast`), and tactical counter tag.
- **Reflex Thresholds (`reflex_thresholds`):** HP abort floor, eat triggers, Creeper evade/ambush radii, win/flee power ratios, Nether water evaporation, and Piglin `golden_boots` rule.

### Layer 1 — Preemptive Reflex Arbiter (`src/brain.rs`)
Interrupts any active macro task the instant survival is threatened:
1. **`ImmediateEvade`:** Unshielded Creeper within `5.5m` -> pause Baritone, place foot-level blast block, backpedal out of fuse range.
2. **`LeaveImmediately`:** Outmatched by incoming mob swarm (`player_power < threat * 0.85`) OR unshielded Creeper within `13m` ambush range -> preempt Baritone with **`/b invert`** to leave immediately!
3. **`BlockOff`:** Seal narrow tunnels with cobble/dirt when low HP or outnumbered.
4. **`EngageWin`:** Only fight when `player_power >= threat * 1.15` (headroom-checked jump-crits + zero-DPS-loss directional offhand `shield` blocking).
5. **Auto-Eat & Safety Abort:** Pause -> eat -> resume when `food <= 12` or `hp <= 14`; hard stop on `hp <= 8.0`.

### Layer 2 — Continuous Utility AI + Adaptive Learning (`src/combat.rs`, `src/tools.rs`, `src/baritone.rs`)
Numeric scoring functions (pure, fast, 100% unit-tested) for every mid-level trade-off:
- **Combat Power vs 16m Sight Threat:** Weights weapon tier, armor pieces (`0..4`), offhand shield (`+25`), and HP ratio against every visible mob within `16m`, scaled by `learned_threat_multiplier(wins, losses)` (`0.75x..1.60x`).
- **Tool Economics (`pick_economical_pickaxe`):** `mining_speed + efficiency_bonus - scarcity_penalty` (zero scarcity penalty in X-Ray fast-burn mode; conserves low-durability iron/diamond picks in Legit mode).
- **Death-Loot Recovery Evaluator (`evaluate_death_recovery`):** Filters lava/fire/void/TNT destruction, 300s despawn clock, deep-cave risk, and gear value; auto-clears both Baritone and Mors `deathN` waypoints.
- **Stuck-vs-Reset Calculator (`evaluate_stuck_vs_reset`):** Compares escape time (`1.1s` pillar, `1.5s` pickaxe, `7.5s` bare-hand) against `~55s` clean re-gear time (never resets with valuable gear).

### Layer 3 — Hybrid GOAP + HTN Macro Planner
Combines the adaptability of **GOAP** with the reliability of **HTN**:
- **GOAP (`src/goap.rs` + `rules/goap_actions.json`):** Backward-chaining lowest-cost planner. Given live inventory and any goal (`horizon-mine-rs goap iron_armor`, `horizon-mine-rs goap diamond_pickaxe`, `horizon-mine-rs goap dragon_defeated`), it dynamically computes the cheapest action chain and skips steps already satisfied in your bag.
- **HTN Workflows (`src/task_engine.rs` + `tasks/*.json`):** Modular, human-editable JSON task cards (`00_get_wood.json` .. `09_end_crystals_and_dragon.json`, plus `recover_loot.json`) supporting `skip_if`, `if`/`else`, `is_daytime`/`is_nighttime`, `cheat_locate_enabled`, and `"next"` chaining.

### Layer 4 — Motor Control, Inventory Hygiene & Telemetry Loop
- **Motor Control:** Precompiled **Horizon + Native Baritone** (`horizon-baritone`) driven over `horizon-ctl` / `horizon-ctl.exe` (Linux, macOS, Windows CMD/PowerShell).
- **Inventory Hygiene (`src/inventory.rs`):** Automatic hotbar layout (`0=sword, 1=pick, 2=axe, 3=bow/shovel, 4=food, 5=ender_eye/pearl/torch, 6=blocks, 7=water_bucket, 8=flint_and_steel`), armor/shield equipping (with automatic `golden_boots` priority in the Nether), clutter eviction, and stack merging after every action.
- **Telemetry (`src/runlog.rs`):** Structured JSONL log (`~/.local/state/horizon-mine/run_events.jsonl`, viewed via `horizon-mine-rs log 20`) closing the loop between live playtesting and iterative tuning.

---

## Scaling to Future Minecraft Versions & Mods
- **New Minecraft Version (e.g. `26.4`):** Cut branch `26.4d`, copy/update `rules/minecraft_26_3.json` -> `rules/minecraft_26_4.json` and `rules/goap_actions.json`, run `cargo test`.
- **New Mob / Boss (e.g. Wither, Warden, Trial Chamber Breeze):** Add 1 JSON row to `mob_profiles` in `rules/minecraft_26_3.json` — Layer 1 & Layer 2 immediately adapt without rewriting combat code.
- **New Goal / Farm / Speedrun Route:** Add 1 JSON task card in `tasks/` or 1 action in `rules/goap_actions.json`.
