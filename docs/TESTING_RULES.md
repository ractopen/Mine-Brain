# Mine-Brain Testing, Build & Anti-Loop Rules (Linux)

Rules for keeping local testing fast, low-RAM, token-efficient, and loop-free on Linux (Hyprland + Horizon + Baritone).

## 1. Offload Heavy Builds to GitHub Actions (Protect Local RAM)

This workstation has **7.5 GiB RAM**. Compiling full release binaries (especially `eframe`/`egui` and `aws-lc-sys`) locally while running Horizon causes swap thrashing.

- **Use GitHub Actions for release builds:** Push commits/tags to GitHub and let `.github/workflows/ci.yml` and `.github/workflows/release.yml` build and test the workspace.
- **Pull prebuilt binaries when testing:**
  ```bash
  gh release download v0.4.0 --repo ractopen/Mine-Brain --pattern '*linux-gnu.tar.gz' -D /tmp
  ```
- **Local checks only when strictly needed:** Run targeted checks (`CARGO_BUILD_JOBS=2 cargo test -p <crate>`) with Horizon stopped, and clean `target/` (`cargo clean`) once binaries are copied to `~/.local/bin/`.

## 2. Stateless Testing (No Cross-Run World Memory)

- **Fresh state per test run:** Point each test run at a clean world and ephemeral memory file (`MINEBRAIN_MEMORY_PATH=/tmp/minebrain_ws2_mem.json`) so the bot never cheats with coordinates from an earlier run.
- **No persistent placed-block memory:** Do not save placed/broken block positions across restarts or worlds.
- **Ephemeral in-run guard only:** Within one active process, the bot may verify blocks it just placed (such as a Nether portal frame) strictly to avoid breaking its own structure; discard that state on exit.

## 3. Token-Efficient Incident-Only Logging

Full `run_events.jsonl` logs grow to megabytes and waste AI tokens. Always test with:

```bash
export MINEBRAIN_LOG_MODE=incidents
export MINEBRAIN_LOG_PATH=~/.local/state/horizon-mine/datasets/ws2_incidents.jsonl
```

In `incidents` mode:
- Routine events (`baritone_cmd`, `goal_done`, `auto_eat`, `auto_unstick`, `task_start`, `note`, `player_hurt`) stay in a 5-entry in-memory ring buffer and are **not written to disk**.
- Disk writes happen **only** on actionable incidents:
  - `player_death`
  - `known_failure_loop`
  - `stalled` / `rejected` / `timeout` / `safety_stop`
  - `portal_failed` / `task_error`
- Each incident line attaches the last 5 buffered breadcrumbs plus position, HP, food, nearby mobs, and key inventory counts.

## 4. Anti-Loop & Baritone Logic Rules (Never Repeat Known Bugs)

1. **G0 bootstrap order (no bare-hand stone rejection):**
   - After mining logs, always craft `wooden_pickaxe` **before** calling `configure_survival` and `b.mine stone`. Otherwise `allowBreak` stays `false` and Baritone loops on `"Unable to mine when allowBreak is false"`.
2. **Mined item pickup (no abandoned drops):**
   - Keep `mineDropLoiterDurationMSThanksLouca >= 450` ms (never `50` ms) and call `ctl.collect(8)` immediately after every `b.mine` wait finishes.
3. **Watering lava awareness (obsidian & bucket state):**
   - Water placed on lava turns lava into obsidian and leaves an empty `bucket`. Never assume `water_bucket` stays full or the target cell stays lava/air; verify inventory and re-scan blocks after liquid contact.
4. **Portal build verification (never re-mine placed obsidian):**
   - Before placing obsidian in `G4`, check `find_block("nether_portal", 16)` and enter an existing lit portal if present.
   - Verify every single obsidian frame block (`ctl.block(pos) == "obsidian"`, up to 2 retries) and verify ignition produced `nether_portal`.
   - If placement or ignition fails, emit `portal_failed` and stop instead of falling back to `G3` and ordering Baritone to mine the frame it just placed.
5. **Phase-repeat loop breaker:**
   - If the same `DragonPhase` runs 3 consecutive times with unchanged `(total_item_count, occupied_slots)`, emit `known_failure_loop` and stop cleanly instead of spinning forever.
6. **Stall / unstick discipline:**
   - Fail fast at 4 stall polls only on hard fatal Baritone chat rejections (`"Unable to mine"`, `"Unable to do it"`). Do NOT abort at 4 polls on `"No path to the goal"` (Baritone `MineProcess` emits it when blacklisting a single unreachable vein before routing to the next vein); only abort on `"No path to the goal"` at 16 polls (after `[Unstick]` at 12).
   - Wait 12 stall polls before `[Unstick]`: normalize `base_y` if caught mid-jump, clear overhead ceiling (`base_y + 2`, `base_y + 3`) so jump-outs from 1x1 pits cannot bonk head, and clear forward soft/stone/ore blocks with the best pickaxe selected. Abort with `stalled` at 24 polls.
7. **Use `run-chain 00_get_wood` for full crafting progression:**
   - `tasks/00_get_wood.json` .. `09_end_crystals_and_dragon.json` execute full crafting, smelting, and gear upgrades (unlike raw `dragon-run` resource-gathering stubs). Run `minebrain run-chain 00_get_wood` from the repo root so `./tasks` resolves.
8. **Mine-Brain native auto-tool & shovel crafting (`autoTool false` in `baritone-rs v0.1.0`):**
   - `baritone-rs v0.1.0`'s `autoTool true` can leave an empty hotbar slot selected while breaking stone.
   - Rule: Keep `autoTool false` in `configure_survival`, craft `stone_shovel` in `01_stone_bootstrap` (5x faster dirt/gravel clearing, saves pickaxe durability), and let `tools.rs::select_tool_for_looking()` swap dynamically between hotbar shovel/axe/pickaxe based on `ctl.looking_at()`. **Never yank a throwaway building block (`cobblestone`/`dirt`/`netherrack`/`planks`) out of hand when `state.mining == false`**, otherwise Baritone cannot pillar up or bridge during `/b surface` or cave traversal.
9. **Mid-mine pickaxe breakage recovery & harvest-tier guard:**
   - When a pickaxe breaks mid-`bmine`, hotbar slot 1 becomes empty even if a backup pickaxe sits in main inventory (`9..35`).
   - Rule: Inside `bmine`'s `wait_while`, if hotbar has no pickaxe, call `organize_inventory` immediately to promote any backup pickaxe; if none remains or `GameRules::check_can_harvest` fails for the target ore (e.g. `wooden_pickaxe` on `iron_ore`), stop Baritone immediately and abort to craft a replacement instead of punching stone bare-handed.
10. **Monotonic Iron Age progression (never regress when smelting burns coal):**
    - Smelting `4 raw_iron -> 4 iron_ingot` in `03_iron_age` consumes coal (`12 -> 8`), which must not bounce the bot back into `02_food_coal_bed`.
    - Rule: `02_food_coal_bed` skips once `iron_ingot >= 4` or `iron_pickaxe+` exists (with `coal >= 4`), and `03_iron_age` decouples smelting `4 iron_ingot` from crafting `iron_pickaxe + shield` so having `4 iron_ingot` already in inventory immediately triggers wood/plank/stick gathering and `iron_pickaxe + shield` crafting.
11. **MC 26.3 `leaf_litter` / foliage `TimedOut` unstick sweep (`baritone-rs v0.1.0`):**
    - `baritone-rs v0.1.0` does not recognize MC 26.3 ground-cover blocks (`leaf_litter`, `wildflowers`, `pink_petals`, `bush`, `firefly_bush`) as passable or properly breakable, causing repeated 5s `the path was cancelled: TimedOut` loops.
    - Rule: At 5 stall polls, immediately clear any adjacent MC 26.3 1-tick ground cover (`leaf_litter`, `wildflowers`, `pink_petals`, `bush`, `firefly_bush`, `moss_carpet`) without waiting for the 12-poll heavy unstick. At 12 polls, `[Unstick]` pauses Baritone for 150ms, clears all 4-cardinal foliage + overhead ceiling + orthogonal corner walls, and backs up.
12. **Hunger conservation & chunk-exploring hunt (`rd=3`):**
    - When `food <= 10` and inventory holds zero food, `baritone_monitor.rs` sets `allowSprint false` (and allows emergency raw meat at `food <= 6`) so the bot does not sprint itself to starvation.
    - When `HuntUntil` finds no animals within 32 blocks (common at `rd=3`), it runs `/b explore` for 6 seconds between attempts to load fresh surface chunks instead of idling in place.
13. **Environmental survival reflexes (drowning, suffocation, lava/fire):**
    - `PlayerState` parses `player.air` (`0..300`). In `baritone_monitor.rs`, when `air <= 90` (`<= 4.5s` oxygen), the bot pauses Baritone, breaks solid ceiling blocks above its head (including repeatedly while rising under flooded cave roofs), swims up with `key space down` until `air >= 240`, and aborts Baritone if oxygen still drops `<= 30`.
    - When taking damage inside `lava`/`fire`, it deploys `water_bucket` if carried and jumps/backs out; when taking damage with head inside a solid block (falling gravel/sand suffocation), it selects the right tool and breaks the head block.
14. **Never call `close_screen` on the death screen (Horizon zombie-death guard):**
    - Calling `horizon-ctl close` while `screen == "dead"` dismisses the death screen without respawning, trapping Horizon in `health = 0.0, screen = "playing"` where `horizon-ctl respawn` refuses to run.
    - Rule: `TaskEngine::run_task` calls `ensure_alive()` (which invokes `ctl.respawn()`) before any step; `CloseScreen`, `ensure_playing`, and `organize_inventory` never call `close_screen()` on a `dead`/`death` screen.
15. **Bare-hand ravine/stone-cliff avoidance (`00_get_wood`):**
    - Without a pickaxe, setting `allowBreak true` for `soft_only` logs lets `baritone-rs` path through stone walls bare-handed (7.5s > 5s `TimedOut`).
    - Rule: `00_get_wood.json` surfaces to `y >= 63` first if the bot fell into a ravine/cave, and `configure_survival()` adds `stone,cobblestone,deepslate,andesite,diorite,granite,tuff` to `blocksToAvoidBreaking` (plus `blockBreakAdditionalPenalty = 8.0`) whenever `!has_any_pickaxe(ctl)`.
16. **Cliff-safe `[Unstick]` & no low-HP `safety_stop` deadlock:**
    - `[Unstick]` holds `shift` (sneak) during `move back 0.5` so it can never walk backwards off a cliff (prevented an 11-HP cliff fall).
    - `safety_stop` (`HP <= min_hp`) only aborts when taking active damage or a hostile mob is within 12 blocks. When safe at low HP with `food >= 18`, it pauses to regen; when safe at low HP with `food < 18` and no food, it disables sprinting (`maxFallHeightNoWater=2`) and keeps progressing instead of deadlocking forever at `0.2 HP`.
17. **`/b surface` open-air valley fallback (`GoalYLevel`):**
    - In an open-air ravine/valley below `min_y` (`y = 56 < 63`), `/b surface` sees the sky overhead and immediately exits with `"No higher location found"`, causing `ActionStep::Surface` to stall waiting for `y >= 63`.
    - Rule: If `/b surface` reports `"No higher location found"`, `ActionStep::Surface` immediately falls back to `/b goto <min_y>` (`GoalYLevel`) to climb out.
18. **Unshielded/unarmored no-charge combat & 250ms tool-swap polling:**
    - Never melee-charge (`CritFight`) zombies/skeletons when `!has_shield && armor_pieces == 0` (naked Stone Age); wall off (`BlockOff`) at `<= 5.5m` or `Avoid` from distance until a shield/armor is equipped.
    - Poll `select_tool_for_looking` at `250ms` in `bmine`/`surface` (with wall-clock `Instant` stall timers) so shovel/pickaxe/axe swaps happen immediately as the crosshair crosses dirt/stone/wood.
19. **Creeper & `BlockOff` retreat discipline (never walk back into a creeper/barrier):**
    - After placing a blast block against an unshielded creeper (`<= 6.5m`), turn 180 degrees away, sprint forward `1.8s`, and hold `/b invert` for `2.5s` without adding the creeper to `skip_mobs` — never immediately resume Baritone straight back into the creeper.
    - Similarly, after `BlockOff`, back up `1.0s` and invert Baritone for `2.2s` so Baritone does not immediately break through its own barrier.
20. **Direct dig-down stone bootstrap (`Descend` + Baritone vertical digging settings):**
    - Instead of wandering 50+ blocks across the surface looking for exposed cliff/cave stone, `01_stone_bootstrap.json` calls `{ "action": "descend", "max_y": 58 }` (`/b goto 58`) to dig directly down into stone right where it stands.
    - `configure_survival()` enables `allowDiagonalDescend true`, `allowDownward true`, `breakFromAbove true`, `goalBreakFromAbove true`, and disables `allowParkour false` to prevent early-game fall damage and hunger waste.
21. **100% Horizon-Native Zero-Pause Engine (Zero Baritone / Mors Mod Required):**
    - `horizon_cli.rs` keeps a persistent `horizon-ctl script --keep-going` stdin/stdout pipe (`< 1ms` per RPC, zero per-call fork/exec overhead) pointing at the clean vanilla Horizon client (`~/.local/share/horizon-launcher/versions/*/horizon-ctl`).
    - `protocol::state::blocks_box` strips both `minecraft:` prefixes AND `[prop=val]` blockstate suffixes (Horizon's `blocks` returns e.g. `minecraft:oak_log[axis=y]` and `minecraft:leaf_litter[facing=north,segment_amount=1]`), ensuring exact matching for logs, ores, `leaf_litter`, and `grass_block`.
    - `Bmine`, `Surface`, `Descend`, `Bgoto`, `HuntUntil`, and `LocateAndGoto` execute 100% natively using `ToolCache` (0 RPCs when holding the right tool, instant breakage detection from `break`'s `held` reply), `VoxelCache` (`24x24x24` cached `blocks_box`), `SafetyClock` (`1.5s` throttled hazard checks), and `crates/mb-pathfinder` 3D A* (MC 26.3 `leaf_litter`/`wildflowers`/`bush` passable; water/lava hazards).
    - Baritone fallback is opt-in only (`MINEBRAIN_USE_BARITONE=1`).
22. **Game-AI Architecture Principles (Inventory Pruning, Opportunistic Multitasking, Station Reclaim, Occlusion Peeling & Hysteresis):**
    - **Dynamic Inventory Pruning:** `00_get_wood.json` checks if `cobblestone >= 3` and crafts `stone_pickaxe` directly instead of wasting planks on a redundant `wooden_pickaxe`; `01_stone_bootstrap.json` monotonically skips whenever `iron_pickaxe`/`diamond_pickaxe`/`netherite_pickaxe` is already held (so `ensure_station("furnace")` auto-crafts furnaces underground without regressing to surface).
    - **Portable Workshop Discipline:** `craft_3x3` and `smelt_items` always reclaim newly placed `crafting_table` and `furnace` stations (unless a hostile mob is within 10m), and `ensure_station` routes via `native_navigate_to` (zero Baritone).
    - **Proportional Opportunistic Smelting & Station Protection:** `smelt_items` scales wait time proportionally to the actual loaded stack count (`in_count * 10 + 4`, capped at `wait_s.max(270)`), opportunistically chops nearby wood or mines nearby veins while cooking (`>= 14s`), and uses a 2s watchdog sleep that bails immediately if `fpos` is no longer a `furnace`. `peel_occluding_blocks` NEVER breaks utility stations (`furnace`, `crafting_table`, `chest`, `barrel`, `*_bed`) so opportunistic mining can never smash a lit furnace mid-smelt.
    - **Occlusion Peeling, Hysteresis & Underground Surface/Descend:** `native_mine_nearby_vein` peels 1-2 solid wall blocks occluding line-of-sight to buried ore; `native_mine_ore_targets` blacklists any target where 0 blocks were mined; `native_surface_to_sky` breaks staircase blocks in line-of-sight order (`cur.y+2` -> `nx,cur.y+1` -> `nx,cur.y+2`) and steps horizontally on stuck turns; `ActionStep::Descend` carves 10-block 45-degree diagonal staircase legs rotating directions around water/lava; `03_iron_age.json` never surfaces for wood when `shield` + `stick >= 2` are already held, and `04_diamonds_and_obsidian.json` descends straight to `Y = -50` (peak diamond zone) instead of surfacing first.
    - **Fluid Source & Dry-Obsidian Mining Rule (`water[level=0]` / `lava[level=0]`):** Only `water[level=0]` fills a `bucket`, and only `lava[level=0]` turns into `obsidian`. After pouring water to cast obsidian, `horizon_portal.rs` re-scoops the `water[level=0]` source back into `water_bucket` FIRST (preventing water-push break cancels and 5x underwater slowdown), filters obsidian to blocks whose `y - 1` is NOT lava (so drops never burn), and passes `--timeout 18` to `horizon-ctl break` for 9.4s obsidian mining.
    - **Inventory Mind & Anti-Repickup Pruning (`inventory_prune.rs`):** Whenever fewer than 6 slots are free, automatically drop pure clutter (`tuff`/`diorite`/`granite`/`andesite`/`leaf_litter`/`gravel` once flint kit done), cap `cobblestone`+`cobbled_deepslate` at 2 stacks (`dirt` at 1 stack), and drop strictly obsolete tools/duplicate worn armor. Aim into nearby `lava` (incinerator) or 180-degrees away at `pitch = -18` so items arc 3.5+ blocks outside pickup range, and walk directly onto mined obsidian (`goto pos 0.5`) instead of `collect(6)` so thrown junk is never re-collected.

## 5. Continuous Logic-Gap & Edge-Case Improvement Loop

Do **not** wait for multiple deaths — a bot can do wrong things for 10+ minutes with zero deaths. Trigger root-cause analysis and a fix whenever **any** of these occur during a watcher tick:

1. **Any death** (`>= 1` `player_death`), OR
2. **Repeated friction** (`>= 2` `stalled` / `rejected` / `portal_failed` / `known_failure_loop` events), OR
3. **Zero meaningful progress** across 2 consecutive ticks (same phase/inventory or stuck underground holding the wrong tool).

### Fast Iteration Hierarchy (Zero Local RAM Waste)
- **Tier 1 — Instant Data Fix (0s build):** Fix workflow ordering, prerequisites, or rules in `tasks/*.json` or `rules/mc-26.3/*.json`. Takes effect immediately on the next `run-chain` cycle without restarting Horizon.
- **Tier 2 — Fast CI CLI Hot-Swap (~60s build on GitHub Actions):** For Rust logic fixes (`crates/mb-ai/`, `crates/mb-core/`), push to `main`. CI automatically builds ONLY `mb-cli` (skipping `eframe`/`mb-gui`) and uploads `minebrain-linux-x86_64`. Pull with:
  ```bash
  gh run download --repo ractopen/Mine-Brain --name minebrain-linux-x86_64 -D /tmp/mb-ci && install -m 755 /tmp/mb-ci/minebrain ~/.local/bin/minebrain
  ```
  Hot-swapping `~/.local/bin/minebrain` applies on the next cycle without closing Horizon.
- **Tier 3 — Full Release Tag (`v0.4.x`):** Cut only after a batch of verified improvements.

## 6. Low-RAM Workspace 2 Runner Protocol

Use [`scripts/run_parallel_datasets.sh`](../scripts/run_parallel_datasets.sh) (1 instance on Hyprland Workspace 2 by default; pass `--dual` only if plenty of RAM is free):

- Horizon flags: `--render-distance 3 --width 480 --height 270` (floated on Workspace 2 so Hyprland does not stretch the Vulkan framebuffer to 1080p).
- Clean client (`--no-hacks`, enabled by default in `run_parallel_datasets.sh` and available via `minebrain --no-hacks ...` or `MINEBRAIN_NO_HACKS=1`): writes and loads the `NoHacks.mors` profile (`.profile load NoHacks`) to disable all default-on Mors modules (`auto_reconnect`, `inventory_move`, `seed_cracker`, `anti_exploit`, `anti_vanish`, `waypoints`, `staff_alert`, `macros`) while keeping Baritone (`/b`) active without crashing Horizon (unlike `.panic`). Pass `--allow-hacks` to the runner script to opt out.
- Per-player `options.txt` & `horizon-graphics.txt`: `simulationDistance:4`, `maxFps:20`, `mipmapLevels:0`, `particles:2`, `renderClouds:"false"`, `entityShadows:false`, `resolutionScale:50`, `batteryMode:true`, `animatedTextures:false`, `sky/fog/weather:false`, `workers:1`, audio muted.
- Systemd cgroup caps: `MemoryHigh=768M`, `MemoryMax=1200M` (allows clean ~560 MB Vulkan startup without swap thrashing while capping peak RAM).
- Control commands:
  - Status: `systemctl --user status minebrain-ws2`
  - Incidents: `cat ~/.local/state/horizon-mine/datasets/ws2_incidents.jsonl`
  - Stop: `systemctl --user stop minebrain-ws2`
