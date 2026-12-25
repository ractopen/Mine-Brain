# Autonomous Game-AI Architecture & Horizon-Native Playbook

Engineering patterns distilled from AltoClef, Voyager, Utility AI, and live Mine-Brain testing on vanilla Horizon (`nightly-2026-11-15-280c0ed`, MC 26.3).

## 1. Core Game-AI Patterns (AltoClef / Utility AI / Blackboard)

### A. Inventory-First Goal Pruning (Recursive Dependency Skipping)
- Before executing any resource-gathering or crafting step, inspect the live inventory blackboard.
- **Prune lower-tier work** when higher-tier items or raw materials are already held:
  - `cobblestone/cobbled_deepslate >= 3` -> skip `wooden_pickaxe`, craft `stone_pickaxe` directly.
  - `iron_pickaxe` or `diamond_pickaxe` held -> skip wooden/stone pickaxe crafting.
  - `iron_ingot` + `raw_iron` already satisfies target -> skip mining and jump straight to smelting/crafting.
- **Monotonic Task Skip Guards (`skip_if`)**: Once a milestone is passed (e.g., `iron_pickaxe` + `coal >= 4`), earlier bootstrap tasks must remain skipped so the bot never regresses into early-game loops.

### B. Priority-Based Survival Interrupts (Blackboard Arbitration)
Evaluate reactive survival checks at a fixed cadence (`SafetyClock`, every ~1.5s) and preempt lower-priority work cleanly:
1. **Dead / Respawn**: Highest priority. Call `respawn`, never `close_screen`.
2. **Drowning / Lava / Fire**: `air < 90` or standing in lava -> immediate upward escape / water bucket / block-off.
3. **Creeper Fuse**: Creeper `< 5` blocks -> place 1 solid blast-shield block at feet + 180-degree sprint to `> 7` blocks.
4. **Hostile Melee Threat**: Raise shield / retreat if unshielded or low HP; only counter-attack when equipped and safe.
5. **Food & Regen**: Eat immediately if `food <= 14` (or `health < 16 && food < 18`). If `food < 12` with 0 food items, surface and hunt/gather food before deep caving.
6. **Tool Breakage**: Detect breakage in 0ms from `horizon-ctl break`'s returned `held` JSON field; switch to backup tool or trigger recraft before continuing.

### C. Goal Commitment, Hysteresis & Dead-End Pruning
- Never flip-flop between two targets or retry the same unreachable ore coordinate forever.
- **Contract**: Track `(target_met, blocks_mined)` from every mining attempt. If `navigate_to` fails OR `blocks_mined == 0` after reaching `goal_radius = 1`, **insert `target` into a session blacklist (`bad: HashSet<BlockPos>`)** and commit to the next closest valid target.
- When `bad.len() >= 8`, abort local search and relocate via `native_explore_step` instead of spinning in place.

### D. Line-of-Sight Occlusion Peeling
- 3D voxel scans (`blocks_box` / `find-block`) frequently detect ore 1-2 blocks behind a stone/dirt wall.
- Before blacklisting a nearby target (`dist2 <= 18.0`), ray-step from player eye `(x+0.5, y+1.5, z+0.5)` to block center `(tx+0.5, ty+0.5, tz+0.5)` and break 1-2 safe non-liquid solid blocks along the ray (`is_safe_voxel_break`), then immediately retry breaking the ore.
- **Protected Stations Rule**: Never peel or auto-break `furnace`, `blast_furnace`, `smoker`, `crafting_table`, `chest`, `barrel`, or `*_bed` during occlusion peeling or tunneling, and always poll `ctl.block(fpos) == "furnace"` in short 2s chunks during smelt waits so the bot never sleeps on a broken furnace.

### E. Opportunistic Multitasking & Zero-Waste Station Hygiene
- **Never stand idle during waits**: During furnace smelting (`wait_s >= 14`), chop nearby logs (if on surface and short on wood) or vein-mine nearby `coal_ore`/`iron_ore` within 8 blocks, returning to the furnace before completion.
- **Portable Stations**: Always reclaim newly placed `crafting_table` and `furnace` once work finishes (provided no hostile mob is within 10m). For furnaces, shift-click output (`302`), unused fuel (`301`), and remaining input (`300`) before breaking the furnace.
- **Inventory Mind & Anti-Repickup Pruning**: Never let mining clutter (`cobblestone`/`cobbled_deepslate` > 2 stacks, `diorite`/`granite`/`andesite`/`tuff`/`gravel`/`leaf_litter`, obsolete lower-tier tools, duplicate worn armor) hit 0 free slots. Whenever `free_slots < 6`, throw excess stacks into nearby `lava` (incinerator) or 180-degrees away at `pitch = -18` so drops arc 3.5+ blocks away, and walk directly over broken ore/obsidian instead of calling `collect(6)` over the thrown trash pile.
- **Tunnel Pickup**: Grab exposed high-value ores (`coal_ore`, `iron_ore`, `diamond_ore`) along tunnel walls instead of walking past them.

## 2. Horizon-Native Protocol Invariants (Vanilla MC 26.3)

Mine-Brain runs 100% natively on vanilla Horizon (`horizon-ctl` + `crates/mb-pathfinder`), with zero `baritone-rs` or Mors client dependency:

1. **Persistent Pipe (`script --keep-going`)**: Keep a single stdin/stdout `horizon-ctl script --keep-going` child process open in `HorizonCtlCli` for `< 1ms` RPC turnaround (auto-respawn on EOF).
2. **Blockstate Normalization**: `horizon-ctl blocks` returns strings with namespace AND state properties (e.g., `"minecraft:oak_log[axis=y]"`). Always pass through `clean_block_name()` to strip both `minecraft:` and `[...]`.
3. **Voxel Caching (`VoxelCache`)**: Fetch a `24x24x24` `blocks_box` in 1 RPC and feed `crates/mb-pathfinder` directly; invalidate only when leaving the cached margin or after breaking/placing blocks.
4. **Tool Caching (`ToolCache`)**: Track the currently selected hotbar slot locally so consecutive same-material breaks cost **0 extra `select`/`inventory` RPCs**.
5. **Step-Up Precision**: `goto --near 0.85` reports `arrived: true` from an adjacent lower block without climbing. Single-block staircase step-ups MUST use `--near 0.3` and verify `after.y > cur.y`.
6. **Canopy-Safe Surface Detection**: Under thick forest canopies, `sky_light` is `10..11` (not `15`), while caves are `0..3`. Treat `sky_light >= 8` PLUS at least 1 walkable/step-up cardinal neighbor (to reject 1x1 pits) as open sky.
7. **Aquifer & Lava Safety**: Before breaking any block in a staircase or vein, check all 6 neighbors in the cached `blocks_box` for `water`/`flowing_water`/`lava`/`flowing_lava` so tunnels never flood or burn.
8. **Death Screen Safety**: Calling `close_screen` while `screen == "dead"` leaves the client in a zombie `health=0, screen="playing"` state. Always check `health <= 0 || screen == "dead"` and send `respawn`.
