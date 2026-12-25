# Mine-Brain Testing & Logic Gap Rules (Linux)

Rules for running repeatable, low-RAM, low-token automated tests of `minebrain` on Linux (Hyprland + Horizon + Baritone).

## 1. Stateless Testing (No Cross-Run World Memory)

- **Fresh state per test run**: Never let the bot reuse saved chest, portal, or coordinate memory from an earlier run. Point each test instance at a fresh world and ephemeral memory path (`MINEBRAIN_MEMORY_PATH=/tmp/...`) so every run proves genuine discovery and execution from scratch.
- **No persistent block-placement cheat memory**: Do not persist placed/broken block coordinates across restarts or between worlds.
- **Ephemeral in-run guard only**: Within a single active process, the bot may verify blocks it just placed (such as a Nether portal frame) strictly to prevent breaking its own structure during the same session. Once the process exits, that runtime state is discarded.

## 2. Token-Efficient Incident-Only Logging

Full tick-by-tick `run_events.jsonl` logs grow to megabytes and waste AI tokens. Run automated tests with:

```bash
export MINEBRAIN_LOG_MODE=incidents
export MINEBRAIN_LOG_PATH=~/.local/state/horizon-mine/datasets/ws2_incidents.jsonl
```

In `incidents` mode:
- Routine events (`baritone_cmd`, `goal_done`, `auto_eat`, `auto_unstick`, `task_start`, `note`, `player_hurt`) stay in a 5-entry in-memory ring buffer and are **not written to disk**.
- Disk writes happen **only** on actionable failures:
  - `player_death`
  - `known_failure_loop` (same phase repeated without inventory progress)
  - `stalled` / `rejected` / `timeout` / `safety_stop`
  - `portal_failed` / `task_error`
- Each incident line includes the last 5 buffered breadcrumbs in `detail`, plus position, HP, food, nearby mobs, and key inventory counts.

## 3. Known Baritone & Execution Logic Gaps (Track & Guard)

1. **Mined items left behind (`mineDropLoiterDurationMSThanksLouca`)**:
   - Setting loiter to `50` ms (1 tick) makes Baritone walk away before item entities settle and get picked up.
   - Rule: Keep `mineDropLoiterDurationMSThanksLouca >= 450` ms and call `ctl.collect(8)` right after `b.mine` completes.
2. **G0 stone mining without wooden pickaxe (`allowBreak false`)**:
   - Calling `b.configure_survival` before crafting `wooden_pickaxe` resets `allowBreak` to `false`, causing Baritone to reject `mine stone`.
   - Rule: Craft `wooden_pickaxe` right after gathering logs in `G0` before re-applying `configure_survival` and mining cobblestone.
3. **Watering lava without tracking obsidian / bucket state**:
   - When Baritone or a survival reflex places water on lava, lava turns into obsidian and `water_bucket` becomes an empty `bucket`.
   - Rule: Never assume `water_bucket` stays full after lava contact; check inventory after obsidian/lava phases and re-scan blocks after liquid interaction.
4. **Portal build failure -> re-mining placed obsidian**:
   - Blindly calling `ctl.place` 10 times without checking placement or ignition causes `detect_phase` to see `obsidian < 10`, drop back to `G3DiamondAndObsidian`, and order Baritone to mine the obsidian blocks it just placed.
   - Rule: Check for an existing lit `nether_portal` first; verify every placed frame block (`ctl.block(pos) == "obsidian"` with retries); verify ignition produced `nether_portal`; if build fails, emit `portal_failed` and stop rather than falling back to mining your own frame.
5. **Infinite retry loops on rejected/unprogressing phases**:
   - Rule: Detect 3 consecutive executions of the same phase with unchanged inventory, emit `known_failure_loop`, and halt cleanly.

## 4. Low-RAM Linux Test Runner (8 GB Host Safe)

Running two Horizon Vulkan instances plus parallel Rust compilation exceeds 7.5 GiB RAM. Use `./scripts/run_parallel_datasets.sh`:

- **Default (1 instance, Workspace 2):**
  - Launches `minebrain-ws2.service` on Hyprland Workspace 2 (`DragonTest_WS2`, seed `1024`).
  - Minimal RAM/VRAM profile: `--render-distance 3`, `simulationDistance:4`, `--width 480 --height 270`, `maxFps:20`, `mipmapLevels:0`, `particles:2`, `renderClouds:"false"`, `entityShadows:false`, `resolutionScale:50`, `batteryMode:true`, `animatedTextures:false`, `sky/fog/weather:false`, `workers:1`, audio muted.
  - Systemd memory guardrail: `MemoryHigh=384M`, `MemoryMax=640M`.
  - Always build Rust with `CARGO_BUILD_JOBS=2` while Horizon is running.
- **Optional Dual Mode (`./scripts/run_parallel_datasets.sh --dual`):**
  - Adds a second isolated instance (`minebrain-ws3.service`, `DragonTest_WS3`, seed `2048`) on Workspace 3 when sufficient RAM is free.
- **Stop anytime:** `systemctl --user stop minebrain-ws2 minebrain-ws3`
