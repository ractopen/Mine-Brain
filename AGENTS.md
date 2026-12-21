# Horizon-Mine Project Rules (`AGENTS.md`)

Optimized, scalable rules for developing `horizon-mine-rs` (Rust) and `horizon-mine` (Python/GTK4).

## Architecture & Scalability (Rust-First, 4-Layer Modular Layout)
- **Target `horizon-mine-rs` for all new automation logic:**
  - `src/core/` — `types.rs`, `ctl.rs` (`CtlClient` trait + `HorizonCtlCli`), `memory.rs`, `runlog.rs` (JSONL telemetry).
  - `src/ai/` — `brain.rs` (hardline JSON rules + Layer-1 Reflex Arbiter), `combat.rs` (crit/shield/block-off), `goap.rs` (GOAP planner), `task_engine.rs` (HTN JSON runner).
  - `src/actions/` — `baritone.rs`, `craft.rs`, `inventory.rs`, `tools.rs`, `tasks.rs`, `dragon_run.rs`.
  - `rules/mc-26.3/` — Versioned `rules.json` & `goap_actions.json`.
  - `tasks/` — Pure executable JSON workflows (`00_get_wood.json` .. `09_end_crystals_and_dragon.json`, `recover_loot.json`).
  - `docs/` — `GOAL.md`, `ARCHITECTURE.md`, `AUTOMATION_GUIDE.md`, `DRAGON_RUN_LOG.md`.
- **Keep `bin/horizon-mine-gui` thin:** UI/UX only; delegate heavy logic to `horizon-mine-rs` / `horizon-mine`.

## Horizon-CTL Protocol Invariants (Verified Live)
- **Container & Station Slots:** Furnace uses `300` (input), `301` (fuel), `302` (output). Crafting grid is `100..108`, result `200`, armor `500..503`, offhand `504`.
- **UI Timing:** After `interact`, poll `screen` until `screen != "playing"`. Wait ~2 ticks (`0.1s`) after `click_slot` before `close`.
- **Navigation & Tunneling:** Always pass `--timeout` (e.g. `15s`) to `goto`. Tunnel cardinally (1 axis `X` or `Z` at a time) with 3-block vertical clearance when stepping up/down.
- **Climbing:** `horizon-ctl jump` blocks until landing—use a 1x3 staircase or `key space down` + `wait` + `place` + `key space up` to pillar up.
- **Tool State:** Reset `_selected_tool` **before** calling `place(..., item=...)` so failed placements don't leave blocks/saplings in hand.

## Verification & Documentation Gate
1. After Rust edits: run `cargo test && cargo build --release` (keep `~/.local/bin/horizon-mine-rs` symlinked to `target/release/horizon-mine-rs`).
2. After Python/GUI edits: run `python3 -m unittest discover -s tests -v`.
3. Update `CHANGELOG.md` for every feature/fix iteration, and update `DRAGON_RUN_LOG.md` after live progression milestones.
4. Zero generic emojis in code, UI, logs, or docs.
