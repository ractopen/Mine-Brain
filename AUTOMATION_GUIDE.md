# Horizon Auto-Miner: Minecraft 26.3 Automation Guide & Spec

## Goal

Operate **Horizon** (Minecraft: Java Edition 26.3) directly from the menu (`horizon-mine-gui`) with full situational awareness—live HP, hunger, coordinates, progress, quick-play buttons, and autonomous mining, farming, combat, fleeing, torching, resupply, and death recovery.

---

## Architecture Overview

```
horizon-mine-gui (GTK4 / Libadwaita)
  ├── Quick-Play Bar: Eat | Torch | Collect | Fight | Home | Respawn
  ├── Live HUD Poller (state, HP, food, pos, chat commands)
  └── AutoMiner Worker Thread (bin/horizon-mine)
        ├── Main Loop: state -> combat/flee -> eat -> torch -> scan -> navigate -> mine -> collect -> replant
        └── Background Watchdog Thread: polls horizon-ctl events for hurt/damage/death & pause -> calls ctl.stop()
              │
              ▼
        horizon-ctl (Horizon Automation Socket)
```

---

## Official Minecraft 26.3 Mechanics & Tool Interaction

### 1. Movement, Sprinting, Parkour & Pillars
- **Official MC 26.3 Mechanic:**
  - Sprinting requires `food > 6` (more than 3 drumsticks).
  - Players can step up 1 block, jump 1 block up, sprint-jump up to 3–4 block horizontal gaps, and drop 3 blocks without taking fall damage.
  - Block coordinates use `floor(x), floor(y), floor(z)` (e.g., `-10.3` is block `-11`, not `-10`).
- **How `horizon-mine` Interacts:**
  - `floor_pos()` floors all player coordinates so negative X/Z worlds align accurately.
  - `goto_with_reroute()` uses `horizon-ctl goto --near 2.2 --sprint` when `auto_sprint` is enabled and `food > 6`.
  - If `goto` fails, it opens blocking `*_door` / `*_trapdoor` / `*_fence_gate`, clears obstructing leaves/vines/cobwebs (`clear_obstructing_leaf()`), checks line-of-sight (`looking_at()`), tries adjacent standable offsets, attempts `try_parkour_toward()` (1–3 block sprint-jump), or tunnels (`step_tunnel_toward()`).
  - **Pillar-Up & Safe Descent:** `horizon-ctl goto` only pathfinds down drops of up to 3 blocks. When `try_pillar_up()` places blocks to reach high logs/ores, it records them in `_pillar_stack` and `try_descend_pillar()` mines them back down afterward so the player is never stranded.

### 2. Mining, Tool Tiers & Block Breaking
- **Official MC 26.3 Mechanic:**
  - Breaking ores/stone with the wrong item (e.g. cobblestone or bare hand after placing a block) yields zero drops.
  - Tools break at 0 durability, leaving an empty hand.
  - Copper tools (`copper_*`), Stone, Iron, Diamond, Netherite, and Gold tiers exist.
- **How `horizon-mine` Interacts:**
  - `TOOL_TIERS` includes `netherite`, `diamond`, `iron`, `copper`, `stone`, `golden`, and `wooden` tiers.
  - Before `safe_break_block()`, `AutoMiner` **re-selects the active tool** (`_selected_tool` tracking) because `try_plug_adjacent_liquids()`, `try_pillar_up()`, `try_auto_torch()`, and `auto_eat` switch the held item.
  - `safe_break_block()` inspects `break_block`'s `held` reply; if the tool broke (`""` / `"air"`), `_selected_tool` is cleared so the next iteration pulls a spare or runs `resupply_missing_tool()` (scanning chests, smelting `raw_iron`, or crafting at a `crafting_table`).

### 3. Trees (Poplar, Pale Oak, Mangrove, 2x2 & Deformed)
- **Official MC 26.3 Mechanic:**
  - Includes standard trees (`oak`, `birch`, `spruce`, `jungle`, `acacia`, `dark_oak`, `cherry`, `mangrove`, `pale_oak`), **26.3 Poplar trees** (`poplar_log` with red/orange/yellow poplar leaves in Dappled Forests), and Nether trees (`crimson_stem`, `warped_stem` with `nether_wart_block` / `warped_wart_block` + `shroomlight`).
  - Large oaks, acacias, and giant 2x2 trunks branch diagonally or span multiple columns.
- **How `horizon-mine` Interacts:**
  - `verify_tree_and_height()` runs a **26-connected 3D BFS** (up to 64 logs, `dx/dz <= 5`, `dy in -10..+24`) to capture full 2x2 trunks and crooked/branching canopies, verifying canopy leaves/wart blocks at the top, and sorts logs bottom-up.
  - `try_replant()` plants matching saplings/propagules/fungi (`LOG_TO_SAPLING`) on valid `SAPLING_SOILS` (`dirt`, `grass_block`, `podzol`, `mud`, `muddy_mangrove_roots`, `crimson_nylium`, `warped_nylium`, etc.) after stepping off the target block if needed.

### 4. Crops & Stem Farming
- **Official MC 26.3 Mechanic:**
  - Age-gated crops: `wheat` (7), `carrots` (7), `potatoes` (7), `beetroots` (3), `nether_wart` (3), `cocoa` (2), `torchflower_crop` (2), `pitcher_crop` (4), `sweet_berry_bush` (3).
  - Stem crops (`sugar_cane`, `bamboo`, `cactus`) regrow from their bottom root block.
- **How `horizon-mine` Interacts:**
  - `is_mature_crop()` checks `age=<max>` via `block_state()` when `mature_crops_only` is enabled, and skips the bottom root block for `STEM_HARVEST_BLOCKS` so farms stay planted.

### 5. Combat, Fleeing & Mob Behavior
- **Official MC 26.3 Mechanic:**
  - **Hostile mobs** attack on sight (`zombie`, `skeleton`, `bogged`, `stray`, `spider`, `creeper`, `breeze`, `witch`, `pillager`, etc.).
  - **Flee-only threats:** `creeper` (explodes at close range), `creaking` (invulnerable while its `creaking_heart` is intact), and `warden` (extremely lethal).
  - **Neutral mobs** (`enderman`, `zombified_piglin`, `piglin`, `iron_golem`, `wolf`, `bee`) stay passive unless provoked.
- **How `horizon-mine` Interacts:**
  - Background watchdog polls `horizon-ctl events` and interrupts `goto`/`break` immediately on `hurt`/`damage`.
  - `handle_combat_and_flee()` queries `horizon-ctl entities`:
    - **Auto-Flee:** Sprints away from `FLEE_ONLY_MOBS` (`creaking`, `warden`), nearby `creeper` (within `creeper_flee_radius`), or any threat when `health <= flee_hp`.
    - **Auto-Fight:** Equips best weapon (`WEAPON_TIERS`, including `copper_sword` and `mace`) and runs `horizon-ctl hunt`.
    - Ignores unprovoked `NEUTRAL_MOBS`.

### 6. Lighting, Hazards & Dropped Items
- **Official MC 26.3 Mechanic:**
  - Hostile mobs spawn at block light 0; caves are dark (`sky <= 7`).
  - Environmental hazards include `lava`, `fire`, `magma_block`, `powder_snow`, `sweet_berry_bush`, `cactus`, `wither_rose`, `campfire`, and falling `sand`/`gravel` ceilings.
  - Broken blocks drop items that can bounce or roll down slopes/trees.
- **How `horizon-mine` Interacts:**
  - `try_auto_torch()` checks `horizon-ctl light` and places a `torch` when `block_light <= torch_below_light` and `sky_light <= 7`.
  - `step_tunnel_toward()` checks ceiling blocks for `HAZARD_BLOCKS` and `FALLING_BLOCKS`, clears `iy + 1` head clearance when digging down, and plugs adjacent lava via `try_plug_adjacent_liquids()`.
  - `_collect_fallen_drops(radius=14)` checks `entities(14, "item")` so it skips `collect` when nothing is on the ground and uses a 14-block radius when drops fall down slopes or tall trees.

### 7. Hunger, Natural Regeneration & Inventory
- **Official MC 26.3 Mechanic:**
  - Natural health regeneration requires `food >= 18`.
  - Abandoned Camps (26.3) contain `copper_chest` containers alongside standard `chest`, `trapped_chest`, and `barrel`.
- **How `horizon-mine` Interacts:**
  - `AutoMiner.run()` eats when `food < eat_below_hunger` **or** when `health < 18.0 and food < 18` (to keep regeneration active), pulling food from main inventory or scanning nearby chests (`scan_chests_for_items()`).
  - `scan_chests_for_items()` checks `chest`, `trapped_chest`, `barrel`, and `copper_chest`.
  - When inventory is full and `chest_coords` is set, it walks to the chest, deposits matching items, and resumes mining.

---

## Menu-Only Control (`horizon-mine-gui`)

- **Header Bar:** Preset selector, Save / Save As / Delete icons, `BG` (background daemon), `Scan` (dry-run), `Start`, `Pause`, `Stop`.
- **Live Status Strip:** Displays connection state, `(X, Y, Z)` coordinates, `HP`, `Food`, current phase, and mined progress bar.
- **Quick-Play Action Bar:** One-click **Eat**, **Torch**, **Collect**, **Fight**, **Home**, and **Respawn** buttons usable anytime from the menu.
- **Tabs:**
  1. **Mine / Farm:** Block presets, mode (`Legit Exposed` vs `X-Ray Tunnel`), tool, radius, Y-range, sapling/crop replant toggles.
  2. **Combat & Auto:** Auto-Fight, Fight Radius, Auto-Flee HP, Creeper Flee, Auto-Torch light threshold, Auto-Eat threshold & food list.
  3. **Safety & Move:** Min HP & emergency command, lava/inventory/tool guards, chest scan, auto-craft, chat listener, auto-place/bridge/pillar/plug/parkour/sprint.
  4. **Waypoints:** Save current pos, custom coords, walk to waypoint, set Post-Goto, and Auto Back-to-Death settings.
  5. **After & Log:** Post-run command, walk destination, chest deposit coords, and live activity log.

---

## Scenario Test Matrix

All automated unit tests live in [`tests/test_horizon_mine.py`](file:///home/ryme/Apps/horizon-mine/tests/test_horizon_mine.py) and can be run with:

```bash
python3 -m unittest discover -s tests -v
```

| Scenario | Expected Program Behavior | Test Coverage |
| :--- | :--- | :--- |
| Exposed ore vs buried ore | `exposed_only` skips buried blocks, mines air-exposed blocks, filters by `y_min..y_max` | `test_exposed_only_filtering_and_y_range` |
| Adjacent lava & post-run chest | Plugs or skips lava-adjacent ore, runs post-command, walks with sprint, deposits matching items | `test_lava_skip_and_post_actions_chest` |
| Plugging lava / pillaring before break | Places cobblestone then re-selects `iron_pickaxe` before `break_block` | `test_tool_reselected_after_plug_and_tunnel_sprint` |
| Low hunger & critical low HP | Pulls/eats food when hungry; stops immediately and runs emergency command at `health <= min_hp` | `test_auto_eat_and_low_hp_emergency` |
| Hostile zombie vs creeper/creaking | Equips `iron_sword` & calls `hunt` for zombie; sprint-flees from `creeper` & `creaking` | `test_auto_fight_and_auto_flee`, `test_mc26_edge_cases_creaking_stems_copper_and_nether_trees` |
| Dark cave & negative coordinates | `floor_pos(-10.3, 64.0, -0.1)` -> `(-11, 64, -1)` and places `torch` when light is low | `test_auto_torch_and_negative_floor_pos` |
| Tall, crooked & Nether trees | 3D BFS captures diagonal acacia/crimson trunks with leaves/wart blocks bottom-up | `test_verify_tree_and_height`, `test_deformed_tree_bfs_and_optimized_scan_and_collect`, `test_mc26_edge_cases_creaking_stems_copper_and_nether_trees` |
| Crops & stem farms | Skips immature crops (`age<7`), leaves `sugar_cane`/`bamboo` root block planted, replants seeds | `test_crop_maturity_and_replant_edge_cases`, `test_mc26_edge_cases_creaking_stems_copper_and_nether_trees` |
| Fallen drops & scan optimization | Stops scan early at `limit`, skips `collect` when no item entities exist, uses `collect(14)` when drops exist | `test_deformed_tree_bfs_and_optimized_scan_and_collect` |
| Missing tool resupply | Scans chests/barrels and crafts sticks/tools at `crafting_table` | `test_chest_scan_and_tool_craft` |
| Player death & recovery | Saves `Last Death` waypoint, triggers `respawn`, walks back with sprint & collects | `test_waypoints_and_death_recovery` |
| GTK4 GUI menu & preset schema | Instantiates all 5 tabs, quick-play bar, and normalizes `combat`/`lighting` preset keys | `test_gtk4_gui_smoke`, `test_preset_load_save_and_normalize` |
