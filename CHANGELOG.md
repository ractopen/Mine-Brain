# Changelog

All notable iterations on `horizon-mine` and `horizon-mine-rs` are documented here.

## [0.3.0] - 2026-12-21 (Native Baritone Backend + From-Scratch Dragon Run)

### Added
- **Precompiled Horizon + Native Baritone Setup (`horizon-baritone`)**: Installed precompiled Mors `0.22.0` (`baritone 0.3.3` via `libbaritone.so`) prepared against local MC 26.3 assets, with `/home/ryme/.local/bin/horizon-baritone` wrapper and `find_horizon_ctl()` preferring `native-*` builds.
- **Baritone Bridge (`src/baritone.rs`)**: `BaritoneClient` supporting both `/b ...` (Mors / `baritone-rs`) and `#...` (`luhnox/horizon-baritone` / `presto`), survival & Nether safety profiles, automatic hunger/HP pause-eat-resume watchdog, nearby hostile auto-fight (`<= 6.5m`), smart death recovery (`recover_from_death`), No-Bare-Hand-Stone Gate (`has_any_pickaxe`), fail-fast rejection check, and `/locate structure` parser.
- **Crafting & Smelting (`src/craft.rs`)**: Verified 2x2/3x3 crafting + furnace smelting (`300`/`301`/`302`) with open-screen guard, hotbar swap for stations, reach check (`<= 4.2m`), and wood-aware crafting table pickup (`< 16` plank equivalents).
- **Live Telemetry Logger (`src/runlog.rs`)**: Structured JSONL event logging (`~/.local/state/horizon-mine/run_events.jsonl`) capturing player pos/HP/food/held, nearby mobs (`<= 16m`), damage drops, combat, crafting, stalls, and rejections, viewable via `horizon-mine-rs log [count]`.
- **Modular Task Library (`tasks/`)**: Split Dragon Run playbooks (`00_get_wood.md` through `09_end_crystals_and_dragon.md` + `common_safety_and_recovery.md`) callable via `horizon-mine-rs tasks` and `horizon-mine-rs task <name>`.
- **From-Scratch Ender Dragon Orchestrator (`src/dragon_run.rs`)**: Resumable `G0`–`G11` progression state machine (`detect_phase`, `DragonRunTask`, `summarize_plan`) wired into `horizon-mine-rs baritone`, `horizon-mine-rs dragon-plan`, and `horizon-mine-rs dragon-run [--cheat-locate|--no-cheat] [--prefix /b|#] [--dry-run]`.
- **Expanded `CtlClient` (`src/ctl.rs`)**: Added `chat`, `command`, `messages`, `entities`, `hunt`, `use_item`, `interact`, `screen`, and `attack`.
- **Master Dragon Runbook (`DRAGON_RUN_LOG.md`)**: Rewrote into a complete start-to-finish (`G0`–`G11`) command guide covering priority order, cheat-assisted `/locate` vs legit fallbacks, and survival/Nether/End edge cases.

## [0.2.0] - 2026-12-03 (Rust Core + Live Dragon-Run Fixes)

### Added
- **Modular Rust Crate (`horizon-mine-rs`)** at `Cargo.toml` / `src/`:
  - `src/types.rs`: `BlockPos::from_f64` (negative-coordinate flooring), `InventorySlot` with `remaining_durability()`, `Preset` builtins (`iron-exposed`, `iron-xray`, `coal-exposed`, `diamond-xray`).
  - `src/ctl.rs`: `CtlClient` trait + `HorizonCtlCli` wrapper with `--timeout` support.
  - `src/memory.rs`: Persistent per-world `WorldMemory` (`world_memory.json`) for break-time/drop stats and station coordinates.
  - `src/tools.rs`: Baritone `ToolSet` per-block tool selection, durability-aware healthy tool preference, and `should_craft_tool()` cost-benefit check.
  - `src/inventory.rs`: `auto_equip_gear()` (`500..504`) and `organize_inventory()` hotbar sorter.
  - `src/tasks.rs`: Extensible `Task` trait + `MineTask` (cardinal tunneling, `avoidBreaking`, vein continuation) + `GoalRunner` (5-second health/stuck-goto monitor).
  - `src/main.rs`: CLI (`status`, `organize`, `watch [seconds]`, `dry-run`, `mine`).
- **Durability Awareness & Per-World Memory** in `bin/horizon-mine`:
  - Tracks `remaining_durability` from `horizon-ctl inventory` `damage` values and skips nearly-broken tools (`<= 2` uses) when a healthier alternative exists.
  - Persists per-world `break_stats` to `~/.local/state/horizon-mine/world_memory.json`.
- **Smart Tool-Crafting Calculator**: `should_craft_tool()` + `_needs_iron_tier()` avoids wasting 30s smelting iron for incidental soft blocks or stone-tier ores.
- **Hunger-Aware Sprint & Jump Calculator**: `should_sprint()` and `should_sprint_jump()` in both Rust (`src/tools.rs`) and Python (`bin/horizon-mine`) conserve hunger when `food` is low without spare food in bag, and skip sprinting on tiny `<= 2`-block hops.
- **Enchantment-Aware Durability, Advance Break Guard & Task ETA**: Added `effective_durability()` (`unbreaking` multiplier), `efficiency`/`fortune`/`mending` tool scoring, `tool_will_break_soon()` pre-mine guard, proactive replacement crafting when durability `<= 8`, and `estimate_task_seconds()` / `format_eta()` in `src/types.rs`, `src/tools.rs`, `src/tasks.rs`, and `bin/horizon-mine`.
- **Documentation**: Created `AUTOMATION_GUIDE.md` (MC 26.3 mechanics + test matrix) and `DRAGON_RUN_LOG.md` (AI-readable Ender Dragon progression log).

### Fixed (from Live Horizon Playtesting)
- Fixed `horizon-ctl` furnace slot IDs (`300`/`301`/`302` instead of `600`/`601`/`602`) and polled `screen() == "container"` on `interact`.
- Fixed `step_tunnel_toward()` diagonal corner blocking (switched to 1-axis cardinal tunneling + 3-block vertical clearance + vertical pillar-up when directly under target).
- Fixed `goto()` 60s hang by passing `--timeout 15`.
- Fixed `place()` leaving `dirt`/sapling in hand on `CtlError` by resetting `_selected_tool = None` before `place()`.
- Fixed `xray_tunnel` `"no face visible"` loop by clearing the occluding stone block via `looking_at()`.
- Fixed tree chopping back-and-forth by walking under the trunk first, deferring sapling replant until tree completion, and skipping `goto` when already within reach under the trunk.

## [0.1.0] - 2026-12-03 (Watchdog, Combat/Flee, Auto-Torch & GTK4 UX)

### Added
- Concurrent background watchdog (`horizon-ctl events`) for instant `hurt`/pause interruption.
- `handle_combat_and_flee()` (`auto_fight`, `auto_flee`, `FLEE_ONLY_MOBS` for `creeper`/`creaking`/`warden`, `NEUTRAL_MOBS` safety).
- `try_auto_torch()` using `horizon-ctl light`.
- MC 26.3 ("Wilderness Bound") support: `poplar_log`, `red_shrub`, `copper_chest`, `copper_*` tools, `mangrove_log`, stem crop root preservation.
- GTK4/Libadwaita UI overhaul (`bin/horizon-mine-gui`): Quick-Play action bar (`Eat`, `Torch`, `Collect`, `Fight`, `Organize`, `Home`, `Respawn`) and 5-tab layout.
