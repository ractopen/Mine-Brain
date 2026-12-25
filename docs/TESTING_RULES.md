# Mine-Brain Testing & Logic Gap Rules (Linux)

Rules for running repeatable, low-token automated tests of `minebrain` on Linux (Hyprland + Horizon + Baritone).

## 1. Stateless Testing (No Cross-Run World Memory)

- **Fresh state per test run**: Never let the bot reuse saved chest, portal, or coordinate memory from an earlier run. Point each test instance at a fresh world (or wiped `world_memory.json`) so every run proves genuine discovery and execution from scratch.
- **No persistent block-placement cheat memory**: Do not persist placed/broken block coordinates across restarts or between worlds.
- **Ephemeral in-run guard only**: Within a single active process, the bot may track blocks it just placed (such as a Nether portal frame or crafting station) strictly to prevent breaking its own structure during the same session. Once the process exits, that runtime guard is discarded.

## 2. Token-Efficient Incident-Only Logging

Full tick-by-tick `run_events.jsonl` logs grow to megabytes and burn tokens during AI debugging. For automated testing, run with:

```bash
export MINEBRAIN_LOG_MODE=incidents
export MINEBRAIN_LOG_PATH=~/.local/state/horizon-mine/datasets/<run_id>_incidents.jsonl
```

In `incidents` mode:
- Routine events (`baritone_cmd`, `goal_done`, `auto_eat`, `task_start`, `note`, `player_hurt`) are kept only in a 5-entry in-memory ring buffer and **not written to disk**.
- Disk writes happen **only** on actionable failures:
  - `player_death`
  - `known_failure_loop` (same phase/goal repeated without inventory progress)
  - `stalled` / `rejected` / `timeout` / `safety_stop`
  - `portal_failed` / `task_error`
- Each incident line includes the last 5 buffered breadcrumbs in `detail`, plus position, HP, food, nearby mobs, and key inventory counts.

## 3. Known Baritone & Execution Logic Gaps (Track & Guard)

1. **Mined items left behind (`mineDropLoiterDurationMSThanksLouca`)**:
   - Setting loiter to `50` ms (1 tick) makes Baritone walk away before item entities settle and get picked up.
   - Rule: Keep `mineDropLoiterDurationMSThanksLouca >= 450` ms and always call `ctl.collect(8)` right after `b.mine` completes.
2. **Watering lava without tracking obsidian / bucket state**:
   - When Baritone or a survival reflex places water on lava, lava turns into obsidian and the water bucket becomes an empty `bucket` (or leaves flowing water over the obsidian).
   - Rule: Never assume `water_bucket` is still full after lava contact; verify inventory before relying on `allowWaterBucketFall`, and re-scan blocks after liquid interaction instead of assuming the target cell stayed lava or air.
3. **Portal build failure -> re-mining placed obsidian**:
   - Blindly calling `ctl.place` 10 times without checking placement or ignition causes `detect_phase` to see `obsidian < 10`, drop back to `G3DiamondAndObsidian`, and order Baritone to mine the obsidian blocks it just placed.
   - Rule: Check for an existing lit `nether_portal` first; verify every placed frame block (`ctl.block(pos) == "obsidian"` with retries); verify ignition created `nether_portal`; if build fails, emit `portal_failed` and stop the loop rather than falling back to mining your own frame.
4. **Infinite retry loops on rejected/unprogressing phases**:
   - Repeating the same phase with identical inventory burns time and tokens.
   - Rule: Detect 3 consecutive executions of the same phase with zero inventory delta (or 2 consecutive errors), emit `known_failure_loop`, and halt or reset cleanly.

## 4. Parallel Dual-Dataset Protocol (Hyprland Workspaces 2 & 3)

Run two independent instances simultaneously to collect two distinct datasets without lock or log collisions:

| Instance | Workspace | World | Control Socket | Incident Log |
|---|---|---|---|---|
| Run A | Workspace 2 | `DragonTest_WS2` (seed 1024) | `/run/user/1000/horizon-ws2.sock` | `~/.local/state/horizon-mine/datasets/ws2_incidents.jsonl` |
| Run B | Workspace 3 | `DragonTest_WS3` (seed 2048) | `/run/user/1000/horizon-ws3.sock` | `~/.local/state/horizon-mine/datasets/ws3_incidents.jsonl` |

Each `minebrain` process sets:
- `HORIZON_SOCKET=/run/user/1000/horizon-ws{2,3}.sock`
- `MINEBRAIN_LOG_MODE=incidents`
- `MINEBRAIN_LOG_PATH=~/.local/state/horizon-mine/datasets/ws{2,3}_incidents.jsonl`
- `MINEBRAIN_MEMORY_PATH=/tmp/minebrain_ws{2,3}_mem.json` (stateless scratch memory)
