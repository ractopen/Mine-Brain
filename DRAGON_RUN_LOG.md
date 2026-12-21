# Ender Dragon Run Log & From-Scratch Master Runbook (MC 26.3 Horizon + Baritone)

Complete, AI-readable & human-readable blueprint to beat **Minecraft: Java Edition 26.3 (Horizon)** from a brand-new Survival spawn (`G0`) all the way to killing the **Ender Dragon** and entering the Exit Portal (`G11`), combining **native Baritone** (`baritone 0.3.3` via precompiled Mors `0.22.0`) with **`horizon-mine-rs`** / **`horizon-ctl`**.

> **Modular Per-Task Playbooks:** Every phase and safety protocol is also split into standalone callable cards under [`tasks/`](tasks/README.md) (`horizon-mine-rs tasks` / `horizon-mine-rs task 00_get_wood`).

```yaml
status:
  world_version: "MC 26.3 (Horizon + Native Baritone 0.3.3 / Mors 0.22.0)"
  mode: "From-Scratch Survival (cheat-assisted /locate allowed; legit fallback documented)"
  baritone_prefix: "/b"
  launcher_cmd: "horizon-baritone launch --world DragonRun --wait"
  orchestrator_cmd: "horizon-mine-rs dragon-run --cheat-locate"
  current_phase: "G0 (Ready for fresh world launch)"
```

---

## Quick Launch & Live Control Commands

```bash
# 1. Start Horizon with native Baritone built in (fresh world or existing save)
horizon-baritone launch --world DragonRun --wait

# 2. Check live state & current detected Dragon Run phase (G0..G11)
horizon-mine-rs dragon-plan

# 3. Send any Baritone command from terminal (or type /b ... in-game)
horizon-mine-rs baritone help
horizon-mine-rs baritone mine 28 iron_ore deepslate_iron_ore
horizon-mine-rs baritone stop

# 4. Run the automated Dragon Run orchestrator (with /locate cheat-assist enabled)
horizon-mine-rs dragon-run --cheat-locate

# 5. Pure-legit mode (no /locate; uses Baritone exploration & Eye of Ender triangulation)
horizon-mine-rs dragon-run --no-cheat
```

---

## Global Survival Priority Order & Safety Invariants

Before any phase executes, enforce these rules:

1. **Hotbar Layout (`horizon-mine-rs organize`):**
   - `0`: Best Sword (`iron_sword` / `diamond_sword`)
   - `1`: Best Pickaxe (`stone` -> `iron` -> `diamond_pickaxe`)
   - `2`: Best Axe
   - `3`: Best Shovel
   - `4`: Best Cooked Food (`cooked_beef`, `cooked_porkchop`, `bread`)
   - `5`: Torches (`torch`)
   - `6`: Building Blocks (`cobblestone` / `netherrack`)
   - `7`: `water_bucket` (Overworld & End) / `flint_and_steel` or `ender_pearl` (Nether)
   - `8`: `bow` / `eye_of_ender` / utility
   - `500..503`: Helmet, Chestplate, Leggings, Boots (`auto_equip_gear`)
   - `504` (Offhand): `shield` (always equipped in Overworld/Nether; swap to blocks/food only if shield breaks)
2. **Horizon-CTL Protocol Invariants (Verified Live):**
   - Furnace slots: `300` (input), `301` (fuel), `302` (output).
   - Crafting table grid: `100..108`, result: `200` (player 2x2 inventory grid: `100..103`, result: `200`).
   - Always poll `horizon-ctl screen` until `!= "playing"` after `interact`; wait `>= 100ms` (2 ticks) after `click-slot` before `close`.
   - Always pass `--timeout` to `horizon-ctl goto` and `hunt`.
3. **Baritone Baseline Survival Settings (applied automatically by `configure_survival`):**
   ```text
   /b set allowSprint true
   /b set allowBreak true
   /b set allowPlace true
   /b set allowParkour true
   /b set allowParkourPlace true
   /b set allowWaterBucketFall true
   /b set avoidance true
   /b set autoTool true
   /b set enterPortal false
   ```
4. **Baritone Nether Safety Override (`configure_nether`):**
   ```text
   /b set avoidance true
   /b set mobAvoidanceCoefficient 2.5
   /b set allowWaterBucketFall false
   /b set maxFallHeightNoWater 3
   /b set allowParkour false
   ```
5. **Eating, Auto-Fight & HP Watchdog (`src/baritone.rs::wait_while`):**
   - **Auto-Fight Nearby Hostiles (`<= 6.5m`):** Automatically detects nearby hostiles (`zombie`, `skeleton`, `spider`, `blaze`, `wither_skeleton`, `silverfish`, etc.) via `horizon-ctl entities`, pauses Baritone (`/b pause`), selects best sword, executes `horizon-ctl hunt <mob> --timeout 15` + `collect 6`, and resumes (`/b resume`). Keeps neutral mobs (`enderman`, `piglin`, `zombified_piglin`) unprovoked and avoids blind melee against `creeper`/`warden`.
   - Pause Baritone (`/b pause`), eat when `food <= 12` or (`health <= 14` and `food < 20`), then `/b resume`.
   - Emergency abort (`/b stop`) if `health <= 8.0` or on player death.

---

## End-to-End Progression Roadmap (`G0` -> `G11`)

| Phase | Goal | Take First / Priority Order | Primary Commands | Edge Cases & Recovery |
| :--- | :--- | :--- | :--- | :--- |
| **G0** | **Spawn Bootstrap** | 1. 8+ Logs (`oak/birch/spruce`) -> Planks + Sticks + `crafting_table` + `wooden_pickaxe`.<br>2. 20+ `cobblestone` -> `stone_pickaxe`, `stone_axe`, `stone_sword`, `furnace`. | `/b mine 8 oak_log birch_log spruce_log`<br>`/b mine 20 stone` | Never punch stone bare-handed. If spawned on ocean/desert island with no trees, run `/b explore` or `/locate biome minecraft:forest` then `/b goto X Z`. |
| **G1** | **Food, Coal & Bed** | 1. Hunt cows/pigs/sheep (`16+` raw meat + `3` wool).<br>2. Mine `12+` `coal_ore` (or smelt logs into charcoal).<br>3. Smelt meat (`300`/`301`/`302`), craft `bed`, right-click bed to set spawn. | `horizon-ctl hunt cow --timeout 25`<br>`horizon-ctl hunt sheep --timeout 25`<br>`/b mine 12 coal_ore` | If night falls before a bed is crafted, dig a 1x2x3 hideout, seal entrance with cobble, and smelt underground rather than fighting skeletons unarmored. |
| **G2** | **Iron Age & Survival Kit** | 1. Mine `28+` `iron_ore` (`31` ideal for spare pickaxe).<br>2. Mine `gravel` until `1+` `flint`.<br>3. Smelt all `raw_iron` -> craft in strict order: `iron_pickaxe` (3) -> `shield` (1) -> `bucket` (3) -> `iron_sword` (2) -> `flint_and_steel` (1) -> full Iron Armor (`5+8+7+4 = 24`, or 18+ if starting with chest/legs/helm).<br>4. Fill `water_bucket` from nearest water source. | `/b mine 28 iron_ore deepslate_iron_ore`<br>`/b mine 6 gravel`<br>`horizon-mine-rs organize` | **Craft order matters:** `iron_pickaxe` + `shield` + `water_bucket` BEFORE full armor so you survive creepers/lava immediately. If `iron_ore` is scarce near surface, drop to `Y=16` (`/b goto 16` or let Baritone branch-mine). |
| **G3** | **Diamond & Obsidian Prep** | 1. Mine `5+` `diamond_ore` / `deepslate_diamond_ore` (`Y=-58` ideal) -> craft `diamond_pickaxe` (3) + `diamond_sword` (2).<br>2. Gather `10+` `obsidian` (pour `water_bucket` over lava source blocks, mine with `diamond_pickaxe`).<br>3. Optional speedrun skip: cast portal directly with lava pool + `water_bucket` (0 diamonds needed, though Diamond Pick/Sword makes Nether/End safer).<br>4. Stockpile `64+` cobble, `32+` torches, `1` `bow` + `32+` `arrow` (or `16+` snowballs/eggs for End Crystals), and `1` piece of Gold Armor (`golden_boots` = 4 gold ingots) to pacify Piglins! | `/b mine 5 diamond_ore deepslate_diamond_ore`<br>`/b mine 10 obsidian`<br>`/b mine 4 gold_ore deepslate_gold_ore` | **Lava under obsidian:** Always keep water flowing over the block next to the obsidian you break so freshly broken obsidian doesn't drop into lava below. **Never enter Nether without a spare `flint_and_steel` or fire charge** in case a Ghast blows out the portal. |
| **G4** | **Build & Light Nether Portal** | 1. Find flat ground near base/bed (`Y >= 63`).<br>2. Build 4x5 frame (10 obsidian, corners optional).<br>3. Light inside bottom block with `flint_and_steel`.<br>4. Record Overworld portal coords `(ox, oy, oz)` in waypoint (`/b wp save ow_portal`), then walk into portal until `dimension == "the_nether"`. | `horizon-ctl place X Y Z --item obsidian`<br>`horizon-ctl select flint_and_steel`<br>`horizon-ctl interact X Y Z` | Wait 5s inside purple portal blocks without moving until `horizon-ctl state` reports `dimension: "the_nether"`. Immediately save `/b wp save nether_portal` upon arrival! |
| **G5** | **Nether Safety & Fortress Discovery** | 1. Apply Nether Baritone settings (no water bucket, no risky parkour, high mob avoidance).<br>2. Equip `golden_boots` if Piglins are nearby.<br>3. **Cheat-assisted fast path:** `horizon-ctl command "locate structure minecraft:fortress"` -> parse `[fx, ~, fz]` -> `/b goto fx fz`.<br>4. **Legit fallback:** `/b explore` along `+X`/`-X` axis (Fortresses generate in quadrants) until `horizon-ctl find-block nether_bricks 48` hits. | `horizon-ctl command "locate structure minecraft:fortress"`<br>`/b goto <fx> <fz>`<br>`/b goto nether_bricks` | **Nether Lava Oceans & Ghasts:** Never bridge across open lava without sneaking/crouching or letting Baritone build solid 1-wide guard paths. If a Ghast aggros, deflect fireball or duck into a 2-deep netherrack alcove until it leaves. Carry `64+` cobble (Ghast-proof!). |
| **G6** | **Blaze Rod Farming (`7+` Rods)** | 1. Inside Fortress, find `spawner` (`horizon-ctl find-block spawner 64`).<br>2. Clear roof/walls to create a 2-block-high safe peek corridor with Shield raised.<br>3. Kill Blazes (`horizon-ctl hunt blaze --timeout 30`) + `horizon-ctl collect 12` until `blaze_rod >= 7` (target `8` for extra Eyes of Ender). | `/b goto spawner`<br>`horizon-ctl hunt blaze --timeout 30`<br>`horizon-ctl collect 12` | **Wither Skeletons:** Build a 2-block-high doorway (`cobblestone` at head+2) — Wither Skeletons are 2.4 blocks tall and cannot walk under 2-high arches, giving free safe melee kills! **Fire damage:** Retreat behind a wall & eat to stay above 14 HP when set on fire. |
| **G7** | **Ender Pearl Gathering (`14+` Pearls)** | Choose fastest available route:<br>- **Route A (Warped Forest Endermen — safest):** `horizon-ctl command "locate biome minecraft:warped_forest"` -> `/b goto X Z` -> build a 3x3 roof 2 blocks above ground (Endermen are 3 blocks tall and cannot hit under a 2-high roof!) -> stare/aggro & kill Endermen (`horizon-ctl hunt enderman`).<br>- **Route B (Piglin Bartering):** Mine Nether Gold Ore, craft `gold_ingot` (32+), drop to Piglins while wearing `golden_boots`.<br>- **Route C (Overworld Night/Cleric):** Hunt Endermen in flat plains/desert at night. | `horizon-ctl command "locate biome minecraft:warped_forest"`<br>`/b goto <wx> <wz>`<br>`horizon-ctl hunt enderman --timeout 30` | **Never fight Endermen in open terrain** without a 2-high roof or a water pool — they deal heavy damage and teleport behind you. Always collect `14–16` pearls (Stronghold portal can need up to 12 Eyes + 2–3 may shatter if locating legit). |
| **G8** | **Return & Craft Eyes of Ender** | 1. Return to saved `nether_portal` waypoint (`/b wp goto nether_portal` or `/b goto nether_portal`).<br>2. Step back into Overworld.<br>3. Craft `blaze_rod` -> `blaze_powder` (1 rod = 2 powder -> 14+ powder).<br>4. Craft `blaze_powder` + `ender_pearl` -> `14+` `eye_of_ender`.<br>5. Final End Kit Check: Full Iron/Diamond Armor, Shield, Sword, Bow + 32+ Arrows (or snowballs), `water_bucket`, `64+` cobble, `16+` cooked food, `1` Bed (to set spawn right outside End Portal room!), optional `4–6` extra Beds for Dragon perch damage. | `/b wp goto nether_portal`<br>`horizon-mine-rs organize` | If portal was destroyed by a Ghast, relight with `flint_and_steel` (or kill a Ghast/Blaze for fire charge materials). Double-check `water_bucket` is refilled before leaving Overworld! |
| **G9** | **Stronghold & End Portal** | 1. **Cheat-assisted fast path:** `horizon-ctl command "locate structure minecraft:stronghold"` -> `/b goto <sx> <sz>` -> dig down carefully / `/b goto end_portal_frame`.<br>2. **Legit fallback:** Throw `eye_of_ender`, record `(x1, z1, yaw1)`, walk 150 blocks perpendicular, throw again `(x2, z2, yaw2)`, intersect rays -> `/b goto <ix> <iz>`.<br>3. Inside Portal Room: **break the Silverfish `spawner` FIRST** (`horizon-ctl break`), place & click a **Bed** right outside the room (respawn anchor!), clear lava below portal or cover it with cobble.<br>4. Right-click all empty `end_portal_frame` blocks with `ender_eye` -> step into lit `end_portal`. | `horizon-ctl command "locate structure minecraft:stronghold"`<br>`/b goto <sx> <sz>`<br>`/b goto end_portal_frame`<br>`horizon-ctl break <spawner>`<br>`horizon-ctl interact <frame>` | **NEVER forget the Bed outside the portal room!** If you die in the End, respawning 10 steps from the portal turns a wipe into a 15-second recovery. **Never jump into the End Portal while holding low HP or missing blocks/water bucket.** |
| **G10** | **End Island & End Crystals** | 1. **Spawn Platform Check:** If spawned over void on the 5x5 obsidian platform, bridge carefully (`sneak` + `cobblestone`) or throw an `ender_pearl` to the main End Island. If spawned underground inside End Stone, dig straight up staircase.<br>2. **Uncaged Crystals (8 towers):** Shoot from ground with `bow` + `arrow` (or snowballs).<br>3. **Caged Crystals (2 towers with iron bars):** Pillar up with `cobblestone` (keep `water_bucket` ready for dragon knockback!), break 1 iron bar, **place a solid block between you and the crystal at foot level** to absorb explosion damage, then punch/break the crystal.<br>4. Verify `horizon-ctl entities --radius 128` reports `0` `end_crystal` entities remaining. | `horizon-ctl entities --radius 128`<br>`horizon-ctl select bow`<br>`horizon-ctl look-at X Y Z`<br>`horizon-ctl use-item` | **Dragon Knockback Edge Case:** Always place water at the base of the obsidian tower before pillaring up, OR keep `water_bucket` in slot `7` for MLG landing. **Endermen Aggro:** Keep pitch below eye level or pour water at your feet — Endermen hate water and will teleport away instantly! |
| **G11** | **Ender Dragon Fight & Exit Portal** | 1. Stay near the central Bedrock Fountain `(0, y, 0)` (keep a 1x1 water puddle nearby as an Enderman-proof safe zone).<br>2. **Dodging Dragon Breath:** Watch `entities` for `area_effect_cloud` (purple acid) — immediately move 4+ blocks away; it deals rapid magic damage that ignores armor.<br>3. **Perch Phase (Main Damage Window):** When Dragon swoops down and perches at `(0, y, 0)`, run underneath its body/tail (away from head breath) and spam melee crits with Sword (or place a block + Bed at head level with blast protection block between you and Bed).<br>4. **Flying Phase:** Shoot with Bow when hovering, eat to stay `>= 16 HP`.<br>5. Once `ender_dragon` entity disappears and XP rains down, collect XP and walk into the lit central `end_portal` -> **Minecraft Completed!** | `/b goto 0 0`<br>`horizon-ctl entities --radius 96`<br>`horizon-ctl attack <dragon_id>`<br>`/b goto end_portal` | **Do not hit the Dragon's head while perched** (its breath attack hits directly in front of the fountain) — attack from under its torso/wings. **If low HP (`<= 10`),** sprint 15 blocks out, block behind a pillar, eat to full, and wait for the next perch cycle. |

---

## Live Run Execution Log (`DragonRun` World — Exact Commands Used)

### Session Bootstrap & Live Checks
```bash
# Precompiled Horizon + Native Baritone (Mors 0.22.0 / baritone 0.3.3)
horizon-baritone launch --world DragonRun --wait
horizon-mine-rs status
# -> Pos: (-23, 79, -10) | HP: 20.0/20 | Food: 20/20 | Dim: minecraft:overworld | Held: hand

horizon-mine-rs baritone help
# -> [baritone-rs] /b goto, /b mine, /b explore, /b follow, /b surface, /b tunnel, /b elytra, /b set

horizon-baritone ctl command "locate structure minecraft:stronghold"
# -> The nearest minecraft:stronghold is at [-208, ~, -1696] (1696 blocks away)
```

### G0 — Spawn Bootstrap (Wood -> Wooden Pickaxe -> Stone Kit + Furnace)
```bash
horizon-mine-rs baritone set allowSprint true
horizon-mine-rs baritone set allowBreak true
horizon-mine-rs baritone set allowPlace true
horizon-mine-rs baritone set autoTool true
horizon-mine-rs baritone mine 10 oak_log birch_log
# -> Mined 10x oak_log in 42s; stopped at (-24, 70, -10)
horizon-mine-rs baritone stop

horizon-mine-rs craft planks
horizon-mine-rs craft planks
horizon-mine-rs craft planks
horizon-mine-rs craft sticks
horizon-mine-rs craft crafting_table
horizon-mine-rs craft wooden_pickaxe
# -> Crafted wooden_pickaxe at crafting_table (-23, 71, -10)

horizon-mine-rs baritone mine 24 stone
# -> Mined 24x cobblestone in 70s (dug down to y=48, earned [Stone Age])
horizon-mine-rs baritone stop
horizon-baritone ctl close
horizon-mine-rs craft planks && horizon-mine-rs craft planks
horizon-mine-rs craft sticks && horizon-mine-rs craft sticks
horizon-mine-rs craft crafting_table
horizon-mine-rs craft stone_pickaxe
horizon-mine-rs craft stone_axe
horizon-mine-rs craft stone_sword
horizon-mine-rs craft furnace
horizon-mine-rs organize
# -> [DONE] G0 complete at (-22, 48, -13), HP 20/20, Food 20/20
```

#### Live Edge Cases Discovered & Fixed in Code during G0
1. **Baritone mine count vs pickup count:** `/b mine N <block>` stops after *breaking* `N` blocks; if 1 drop bounces outside pickup range, inventory reaches `N - 1`. Always pass `N + 2` or call `horizon-ctl collect 10`.
2. **Open Chat/UI Screen Guard:** If chat or a menu is open (`screen != "playing"`), `open-inventory`/`interact`/`collect` fail with `"the chat screen is open; close it first"`. Fixed in `src/craft.rs::ensure_playing()` to auto-close stray screens before crafting/smelting.
3. **Hotbar-Only `place --item`:** Shift-clicking a crafted `crafting_table` or `furnace` lands in main inventory (`9..35`) when the hotbar is full, causing `horizon-ctl place --item` to fail. Fixed in `src/craft.rs::ensure_in_hotbar()` to swap it into hotbar slot `0..8` automatically.
4. **Entities JSON Schema:** Horizon `entities` puts the mob ID in `"type"` (`"minecraft:ender_dragon"`) and `"mob"` in `"kind"`, with numeric `"id"`. Fixed in `src/dragon_run.rs`.
5. **Station Wood-Conservation Policy:** When wood is plentiful (`logs*4 + planks >= 16`), leaving a temporary `crafting_table` behind is faster than breaking it after each craft. When wood is low (`< 16` plank equivalents), `src/craft.rs::craft_3x3()` automatically breaks and collects any newly placed `crafting_table` with the best axe so we never run out of wood underground or in the Nether.
6. **Smart Death Recovery (`src/baritone.rs::recover_from_death`):** If killed, auto-respawn via `horizon-ctl respawn`. If `death_pos` is within `<= 150` Manhattan blocks (reachable well inside the 5-min despawn timer), set `/b set allowBreak false` and `/b set allowPlace true` (so it can still pillar out of holes with dirt while walking existing tunnels instead of punching stone bare-handed), then `collect 10` and re-enable `allowBreak true`. If `> 150` blocks away (or burned in lava), skip recovery and re-gear directly.
7. **No-Bare-Hand-Stone Gate (`src/baritone.rs::has_any_pickaxe`):** Breaking stone bare-handed takes `7.5s/block` and drops nothing, vs `1.15s/block` with a `wooden_pickaxe` (6.5x faster). `configure_survival()` now automatically keeps `allowBreak false` whenever inventory has no pickaxe, enabling `allowBreak true` only for soft blocks (`*_log`, `dirt`, `sand`, `gravel`) or after a pickaxe is crafted/recovered.
8. **Baritone Setting Commit Delay & Fail-Fast Rejection Detection:** Sending `/b set allowBreak true` and `/b mine ...` back-to-back on the same tick can cause Baritone to reject with `"Unable to mine when allowBreak is false"`. Fixed by waiting `200ms` (4 ticks) after changing `allowBreak`, avoiding redundant 10-setting chat spam on every `bmine`, and fail-fast checking `ctl.messages()` after 4s of stall.
9. **Multi-Item Inventory Target Counting:** `bmine` accepts comma-separated item names (`oak_log,birch_log,spruce_log`) so mixed forests don't over-mine unnecessary trees.
10. **Nighttime Survival Rule:** If night falls before having armor/bed, mine only `4` logs -> craft `wooden_pickaxe` -> `3 cobble` -> `stone_pickaxe` + `stone_sword` -> move underground with torches (or sleep as soon as 3 wool is collected) instead of roaming dark forests empty-handed.

#### Live Waste Audit & Speedrun Optimizations (Applied Going Forward)
Audit performed mid-G2 at `(-19, 48, -18)`:
- **Placed & Left Behind:** 2 `crafting_table`s (`(-23, 71, -10)` on surface, `(-20, 48, -18)` underground); 0 `furnace`s left behind.
- **Dropped Items:** 0 player-dropped tools/ores/stations (only 5 natural leaf-decay / glow-squid drops within 64 blocks).
- **Optimizations to cut 10+ minutes off future runs:**
  1. **3-Cobble Fast Upgrade:** Mine only `3 cobblestone` with `wooden_pickaxe`, craft `stone_pickaxe` immediately, then mine the remaining stone/coal/iron 2x faster.
  2. **Single Carried `crafting_table`:** Craft 1 table at spawn and break+collect it when relocating (0 duplicate tables crafted).
  3. **Batch Crafting & Multi-Furnace Smelting:** Craft `2–3` furnaces (`16–24` cobble) and split `raw_iron` + raw meat across them simultaneously (~90s instead of ~440s); craft the entire Iron Kit in a single table open.
  4. **Zero Redundant Stone Picks:** Don't craft a 2nd `stone_pickaxe` once you have 1 (`131` durability) — smelt the first `3 raw_iron` into an `iron_pickaxe` (burning the spent `wooden_pickaxe` as free furnace fuel!).
  5. **Lava-Pool Portal Cast Shortcut:** If a surface lava pool is found, cast the Nether Portal directly with `water_bucket` instead of mining 10 obsidian by hand.

---

## Previous Live Verification Findings (Kept for Reference)

- Verified `horizon-ctl` furnace slot IDs (`300`/`301`/`302`), crafting grid (`100..108`, result `200`), armor (`500..503`), and offhand (`504`).
- Verified `interact()` requires polling `screen() != "playing"` before `click-slot`.
- Verified precompiled **Mors 0.22.0 + Baritone 0.3.3** (`versions/native-2caa528-17a7035c98a2`) bundles `libbaritone.so`, `horizon-client`, and `horizon-ctl` with zero local Rust compilation required.
