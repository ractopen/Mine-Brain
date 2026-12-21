# Horizon-Mine Project Rules (`AGENTS.md`)

Optimized, scalable rules for developing `horizon-mine-rs` (Rust) and `horizon-mine` (Python/GTK4).

## Architecture & Scalability (Rust-First)
- **Target `horizon-mine-rs` for all new automation logic:**
  - `src/types.rs` — Core structs (`BlockPos`, `PlayerState`, `InventorySlot`, `Preset`), durability math.
  - `src/ctl.rs` — `CtlClient` trait + `HorizonCtlCli`. Never hardcode raw subprocesses inside tasks; always go through `CtlClient` so tasks stay mockable and testable.
  - `src/memory.rs` — Persistent per-world `WorldMemory` (`~/.local/state/horizon-mine/world_memory.json`) for break stats and station coordinates.
  - `src/tools.rs` — `ToolSet` block-to-tool mapping, durability-aware selection, and cost-benefit `should_craft_tool()`.
  - `src/inventory.rs` — `auto_equip_gear()` (`500..504`) and `organize_inventory()`.
  - `src/tasks.rs` — Implement new goals as `Task` trait structs and chain them via `GoalRunner` (with 5s `check_once` health/stuck monitoring). Split into `src/tasks/<domain>.rs` as modules grow.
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
