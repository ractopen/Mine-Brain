# Project Goal & Vision (`GOAL.md`)

## Objective
Build a modular, cross-platform (**Linux, macOS, and Windows CMD/PowerShell**) autonomous Minecraft player for **Horizon (Minecraft: Java Edition 26.3)** that combines **native Baritone (`baritone-rs`)** with our external Rust decision engine (`horizon-mine-rs`) to play Survival **from a brand-new empty-handed spawn all the way to killing the Ender Dragon and entering the Exit Portal**.

---

## Core Architecture

1. **Native Baritone Execution Layer (`horizon-baritone`):**
   - Handles tick-perfect A* pathfinding, tunneling, bridging, pillaring, water-bucket MLG, and X-Ray (`legitMine false`) or Legit (`legitMine true`) mining.
   - Controlled via `horizon-ctl` (`horizon-ctl.exe` on Windows) without requiring local Rust compilation of Horizon (uses precompiled native builds).
2. **Declarative JSON Task Engine (`tasks/*.json` + `src/task_engine.rs`):**
   - Every progression step (`00_get_wood.json` -> `09_end_crystals_and_dragon.json`, plus `recover_loot.json`) is an editable JSON workflow with `skip_if` guards, `if`/`else` branching, and `"next"` chaining.
   - Makes every stage independently callable (`horizon-mine-rs run-task <id>`) or chainable end-to-end (`horizon-mine-rs run-chain 00_get_wood`).
3. **Smart Survival Decision Systems:**
   - **Tactical Combat (`src/combat.rs`):** 16m aggro-sight Threat Score vs Player Combat Power (`CritFight` with headroom-aware jump-crits + zero-DPS-loss directional offhand `shield` blocking, vs `BlockOff` barriers, vs `Avoid` / Creeper blast-block + backpedal).
   - **Tool & Gear Economics (`src/tools.rs`, `src/craft.rs`):** 3-wood fast bootstrap -> `stone_axe` + `stone_pickaxe` -> fast bulk wood -> early 4-iron `shield` + `iron_pickaxe` -> speed-vs-scarcity pickaxe selector (fast-burn in X-Ray mode, conservation in Legit mode), extra-diamond armor upgrades, Nether `golden_boots` for Piglins, and wood-aware `crafting_table` pickup.
   - **Inventory Hygiene (`src/inventory.rs`):** Automatic hotbar sorting (`0=sword, 1=pick, 2=axe, 3=bow/shovel, 4=food, 5=ender_eye/pearl/torch, 6=blocks, 7=water_bucket, 8=flint_and_steel`), armor/shield equipping, clutter eviction, and partial-stack merging after every action.
   - **Smart Death & Stuck Recovery (`src/baritone.rs`):** Evaluates lava/fire/void/TNT destruction, 300s despawn timer, deep-cave risk, and stuck-vs-reset speed math; clears both Baritone and Mors death waypoints automatically.
4. **Iterative Telemetry Loop (`src/runlog.rs`):**
   - Logs every command, HP drop, mob encounter, combat decision, craft, stall, and death to `~/.local/state/horizon-mine/run_events.jsonl` (`horizon-mine-rs log 20`) so every live playtest directly drives the next code/JSON improvement.

---

## Target Milestones

- [x] Precompiled Horizon + native Baritone bridge (`horizon-baritone` + `horizon-mine-rs baritone`)
- [x] Declarative cross-platform JSON Task Engine (`tasks/00_get_wood.json` .. `tasks/09_end_crystals_and_dragon.json` + `recover_loot.json`)
- [x] Tactical 16m threat-score combat, headroom jump-crits, directional auto-shield, Creeper evasion
- [x] Automatic hotbar/inventory organizer, station alcove carving, smart death/stuck evaluators, and structured JSONL telemetry
- [ ] Full uninterrupted Survival -> Nether Portal -> Fortress Blaze Rods -> Ender Pearls -> Stronghold -> End Crystals -> **Ender Dragon Kill** verified live
- [ ] Cut first verified release branch (`26.3r`) once end-to-end Dragon Kill is complete
