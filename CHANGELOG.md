# Changelog

Simple, scannable history of **Mine-Brain**.
Scope tags: `[ai]` `[core]` `[actions]` `[rules]` `[tasks]` `[docs]` `[scripts]` `[ui]`

---

## [0.4.1] - 2026-12-25 — Live Workspace 2 Regression Fixes & `--no-hacks`

### Fixed
- `[ai]` Fixed `bmine` punching stone bare-handed under `baritone-rs v0.1.0`: `htn_actions.rs` now calls `configure_survival()`, disables buggy `autoTool`, explicitly selects the best hotbar pickaxe before `b.mine`, and re-selects it during `wait_while` if `held` changes.
- `[ai]` Raised Baritone stall/unstick thresholds (`8 -> 12` polls before unstick, `18 -> 24` polls before stall abort) so bare-hand wood/ore breaks are not interrupted mid-swing.
- `[cli]` Added `--no-hacks` flag (`MINEBRAIN_NO_HACKS=1`, plus GUI toggle and default in `scripts/run_parallel_datasets.sh`) using a clean `NoHacks.mors` profile (`.profile load NoHacks`) instead of `.panic`.
- `[scripts]` Fixed `grep -c` arithmetic bug in `run_parallel_datasets.sh`, tuned low-RAM single-instance Workspace 2 runner (`rd=3`, `480x270` floating, `20 FPS`), and offloaded release builds to GitHub Actions.

---

## [0.4.0] - 2026-12-25 — Pure-Rust 8-Crate Workspace & MIT License

### Changed
- `[docs]` Relicensed from PolyForm Noncommercial 1.0.0 to **MIT** (TASK-001); added `MINEBRAIN_TASKS.md`, `PROGRESS.md`, and planning reports under `docs/planning/`.
- `[core]` Added `rust-toolchain.toml` and converted the repo into a Cargo workspace with 8 scaffold crates under `crates/` (TASK-002).
- `[scripts]` Added GitHub Actions CI (fmt, clippy, test on Linux/macOS/Windows) and made the codebase rustfmt/clippy clean (TASK-003).
- `[core]` Extracted `crates/mb-core` (types, memory, runlog, `TelemetrySource` trait) (TASK-004).
- `[rules]` Extracted `crates/mb-rules` with schema validation, added `rules/mc-1.21.11/` pack and `--mc-version 26.3|1.21.11` / `MINEBRAIN_MC_VERSION` (TASK-005).
- `[core]` Extracted `crates/mb-transport` (`CtlClient` with default methods over `run_raw`), added persistent loopback NDJSON socket client with reconnect/backoff and CLI fallback (`HORIZON_CTL_SOCKET`) (TASK-006).
- `[core]` Added optional external MCP HTTP client (`mb-transport/src/mcp_http.rs`, ureq keep-alive, bearer token required, loopback warning, guarded block-break with retry and tool-durability check) (TASK-007).
- `[ai]` Extracted `crates/mb-ai` (ai + actions modules, which are mutually dependent), split `task_engine` into `htn_*` modules and `combat` into `combat`/`combat_exec`, replaced blocking sleeps in `ai/` with interruptible `tick::wait` preempted by the reflex arbiter; root crate is now a thin `horizon_mine_rs` facade (TASK-008).
- `[ai]` Split all action modules (baritone, craft, dragon_run, tasks, storage, tools) into files of 350 lines or fewer; added `crates/mb-cli` (`minebrain` binary) with `--backend socket|cli|mcp` and new `bench`, `deaths`, `mcp` commands (TASK-009).
- `[core]` Removed the Python monolith (`bin/horizon-mine*`, `pyproject.toml`, Python tests); ported protocol-parsing tests to `crates/mb-ai/tests/parity.rs`; `looking-at` now falls back to the `state` field; legacy source kept at git tag `legacy-python-v0.3.0`; unported Python-only features listed in `docs/PYTHON_PARITY_GAP.md` (TASK-010).
- `[core]` Added clean-room `crates/mb-physics` (gravity, drag, friction, jump, sprint-jump, AABB collision, step-up) with tests for jump apex (about 1.252 blocks) and sprint-jump distance (about 4 blocks) (TASK-011).
- `[core]` Added clean-room `crates/mb-pathfinder` (binary-heap 3D A*: walk, diagonal, step-up, 1-3 block gap jumps, falls with damage-weighted cost, lava/void avoidance); a 64-block obstacle grid solves in under 10 ms in release builds (TASK-012).
- `[core]` Extended `mb-pathfinder` with tool-aware tunnel mining and dig-down (via `mb-rules` harvest laws), vertical pillaring, and edge bridging; paths report blocks mined and placed (TASK-013).
- `[ai]` Added clean-room WindMouse smooth camera aim (`aim_windmouse.rs`), bow/pearl ballistic pitch solver (`ballistics.rs`), and water-bucket/pearl fall-clutch timing (`mlg.rs`) with unit tests (TASK-014).
- `[ai]` Wired `NativePhysicsController` and `NativeMotorCtl` (`--backend native`) executing `mb-pathfinder` paths over `mb-physics` / low-level tick inputs without Baritone or UnionClef (TASK-015).
- `[ui]` Built pure-Rust native Linux GUI (`crates/mb-gui`, `minebrain-gui` binary on `eframe`/`egui` with Wayland/X11 support, live telemetry viewer, `G0..G11` phase sidebar, backend/version pickers, and JSON themes under `themes/`) (TASK-016).
- `[docs]` Shipped POSIX-safe Linux `setup.sh`, updated `horizon-mine.desktop`, fixed all stale paths in `docs/ARCHITECTURE.md`, aligned `README.md` and `AGENTS.md` with the 8-crate pure-Rust workspace, tuned low-RAM Horizon test runner (single instance default), and fixed G0 wooden pickaxe bootstrap (TASK-017).
- `[scripts]` Added Linux release workflow (`.github/workflows/release.yml`), updated CI with Linux GUI deps, bumped root package to `0.4.0`, and tagged `v0.4.0` (TASK-018).

---

## [0.3.0] - 2026-12-21 — Mine-Brain 4-Layer AI & Native Baritone (`dev/mc-26.3`)

### Added
- `[rules]` Hardline MC 26.3 physics & harvest-tier rules (`rules/mc-26.3/rules.json`) preventing illegal bare-hand/wrong-tier mining.
- `[ai]` Layer-1 Reflex Arbiter (`src/ai/brain.rs`) with `ImmediateEvade` (Creeper blast-block + backpedal), `LeaveImmediately` (`/b invert`), `BlockOff`, `EngageWin`, and adaptive win/loss threat memory.
- `[ai]` 16m aggro-sight tactical combat (`src/ai/combat.rs`) with headroom-aware jump-crits and zero-DPS-loss directional offhand `shield` blocking.
- `[ai]` Dynamic GOAP lowest-cost planner (`src/ai/goap.rs` + `rules/mc-26.3/goap_actions.json`, CLI: `minebrain goap <goal>`).
- `[ai]` Declarative HTN JSON workflow engine (`src/ai/task_engine.rs`) with `skip_if`, `if`/`else`, `is_daytime`/`is_nighttime`, and chaining (`minebrain run-task`, `minebrain run-chain`).
- `[tasks]` Modular executable JSON playbooks (`tasks/00_get_wood.json` .. `tasks/09_end_crystals_and_dragon.json`, `tasks/recover_loot.json`).
- `[actions]` Native Baritone bridge (`src/actions/baritone.rs`, `/b` & `#`), smart death-loot evaluator (lava/void/TNT/300s despawn), stuck-vs-reset calculator, and dual Baritone + Mors death waypoint cleanup.
- `[actions]` Verified 2x2/3x3 crafting & furnace smelting (`src/actions/craft.rs`) with auto log-to-plank conversion, mixed-plank support, tunnel wall-alcove carving, and hostile-aware station pickup.
- `[core]` Live structured JSONL telemetry logger (`src/core/runlog.rs`, CLI: `minebrain log [count]`) and cross-platform Windows/macOS/Linux `horizon-ctl` discovery.
- `[docs]` Custom Minecraft SVG banner (`assets/banner.svg`), customized `README.md`, `docs/GOAL.md`, `docs/ARCHITECTURE.md`, and upgraded `AGENTS.md`.

### Changed
- `[actions]` Upgraded `organize_inventory()` to auto-run after every craft/mine/goto/collect, evict hotbar clutter, merge partial stacks, safely return swapped armor, and prioritize `golden_boots` in the Nether.
- `[actions]` Replaced static pickaxe selection with a speed-vs-scarcity calculator (`pick_economical_pickaxe`) supporting X-Ray fast-burn mode and Legit durability conservation.
- `[scripts]` Renamed project/CLI to **`minebrain`** (keeping `horizon-mine-rs` binary alias) and switched license to **PolyForm Noncommercial 1.0.0** (`ractopen`).

### Refactored
- `[core]` Reorganized flat `src/` into layered modules (`src/core/`, `src/ai/`, `src/actions/`), moved all guides into `docs/`, and versioned rules under `rules/mc-26.3/`.

### Fixed
- `[core]` Resolved numeric entity IDs for `horizon-ctl hunt` and parsed Horizon's `"styled"` chat array and `time_of_day`.
- `[actions]` Added `200ms` tick-commit delay after `/b set allowBreak`, uncapped probabilistic drops (`gravel -> flint`), and auto-closed stray chat/menu screens before inventory actions.

### Removed
- `[tasks]` Removed redundant `tasks/*.md` duplicates so `tasks/*.json` is the single source of truth.
- `[tasks]` Removed unnecessary torch-crafting step from `02_food_coal_bed.json`.

---

## [0.2.0] - 2026-12-03 — Rust Core Foundation

### Added
- `[core]` Initial `horizon-mine-rs` Rust crate (`types`, `ctl`, `memory`, `tools`, `inventory`, `tasks`, `main`).
- `[actions]` Enchantment-aware effective durability (`unbreaking`), hunger-aware sprint/jump calculator, and task ETA estimator.
- `[docs]` Created `docs/AUTOMATION_GUIDE.md` and `docs/DRAGON_RUN_LOG.md`.

### Fixed
- `[actions]` Fixed furnace slot IDs (`300`/`301`/`302`), container-open screen polling, cardinal tunneling, and `goto --timeout`.

---

## [0.1.0] - 2026-12-03 — Initial Watchdog & GTK4/Tkinter UI

### Added
- `[ui]` Native GTK4/Libadwaita control panel (`bin/horizon-mine-gui`), Tkinter fallback (`bin/horizon-mine-tk`), and terminal TUI (`bin/horizon-mine`).
- `[scripts]` Background event watchdog (`horizon-ctl events`), auto-replant, waypoints, and MC 26.3 block/item support.
