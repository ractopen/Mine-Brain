# Minecraft 1.21-26.3 Survival Mechanics Reference

Authoritative mechanics verified for modern Minecraft Java (`1.21+` through `26.3` / Horizon vanilla).

## 1. Harvest Tiers & Tool Matching

Breaking a block below its minimum pickaxe tier **destroys the block with zero drops**:

| Minimum Tool Tier | Blocks Requiring This Tier |
| :--- | :--- |
| **Hand (Any)** | Logs, planks, dirt, grass, sand, gravel, clay, wool, leaves, crops, snow_layer |
| **Wooden Pickaxe+** | Stone, cobblestone, coal_ore, deepslate, furnace, sandstone, netherrack, basalt, blackstone |
| **Stone Pickaxe+** | `iron_ore`, `deepslate_iron_ore`, `copper_ore`, `deepslate_copper_ore`, `lapis_ore`, `deepslate_lapis_ore` |
| **Iron Pickaxe+** | `diamond_ore`, `deepslate_diamond_ore`, `gold_ore`, `deepslate_gold_ore`, `redstone_ore`, `deepslate_redstone_ore`, `emerald_ore`, `deepslate_emerald_ore` |
| **Diamond Pickaxe+** | `obsidian`, `crying_obsidian`, `ancient_debris`, `netherite_block`, `respawn_anchor` |

**Fastest Tool Class:**
- **Axe**: `*_log`, `*_planks`, `crafting_table`, `chest`, `bookshelf`, `fence`, `door`, `pumpkin`, `melon`.
- **Shovel**: `dirt`, `grass_block`, `coarse_dirt`, `rooted_dirt`, `podzol`, `mycelium`, `sand`, `red_sand`, `gravel`, `clay`, `soul_sand`, `soul_soil`, `snow_block`, `mud`.
- **Pickaxe**: All stone/ore/deepslate/tuff/andesite/diorite/granite/netherrack/obsidian/furnace/brick variants.
- **MC 26.3 Non-Solid Passable Blocks (zero collision, never block pathing)**: `leaf_litter`, `wildflowers`, `bush`, `short_grass`, `tall_grass`, `fern`, `large_fern`, `dead_bush`, `dandelion`, `poppy`, `torch`, `wall_torch`, `snow` (1-layer), `vine`, `glow_lichen`.

## 2. Ore Distribution Y-Levels (Caves & Cliffs / 1.21-26.3)

World height spans `Y: -64` to `Y: 320`. Deepslate begins below `Y: 0` and takes **1.5x longer** to mine than stone.

| Ore | Optimal Y-Level | Full Range | Key Notes |
| :--- | :--- | :--- | :--- |
| **Coal** | `Y: 96` (surface/hills) or `Y: 45` | `Y: 0..320` | Reduced air-exposure penalty at high Y; zero coal below `Y: 0`. |
| **Iron** | `Y: 16` (underground) or `Y: 232` (peaks) | `Y: -64..320` | Large tuff/raw-iron mega-veins spawn below `Y: 0`; stone/iron veins above `Y: 0`. |
| **Copper** | `Y: 48` | `Y: -16..112` | Abundant in Dripstone Caves. |
| **Lapis Lazuli** | `Y: 0` | `Y: -64..64` | Peaks at stone/deepslate transition. |
| **Gold** | `Y: -16` (Overworld), `Y: 15..117` (Nether) | `Y: -64..32` | Badlands spawns gold up to `Y: 256`; Nether gold nuggets drop from `nether_gold_ore`. |
| **Redstone** | `Y: -59` | `Y: -64..15` | Co-located with diamonds. |
| **Diamond** | `Y: -59` | `Y: -64..16` | Strong air-exposure penalty: enclosed 1x2 branch mines spaced 2 blocks apart outperform open caves per block, though deep flooded/dripstone caverns give fast early 3-5 diamond grabs. |
| **Ancient Debris** | `Y: 15` (Nether) | `Y: 8..119` | Blast-resistant & lava-proof; bed-mining or TNT at `Y: 15` is fastest. |

## 3. Smelting & Fuel Economy

- **Smelt duration**: Exactly **10 seconds (200 ticks)** per item in a standard Furnace (`5s` in Blast Furnace / Smoker).
- **Fuel capacities**:
  - 1 `coal` / `charcoal` = **8 items** (80s)
  - 1 `planks` / `log` / `crafting_table` = **1.5 items** (15s)
  - 1 `stick` = **0.5 items** (5s)
  - 1 `coal_block` = **80 items** (800s)
  - 1 `lava_bucket` = **100 items** (1000s, returns empty bucket in slot `301`)
- **Rule**: Never wait a hardcoded 160s when smelting 3 items, and never cut a 26-item smelt short without collecting slot `300` (input) and slot `301` (unused fuel) before reclaiming the furnace.

## 4. Survival, Light, Oxygen & Combat Physics

- **Health & Hunger**:
  - Max HP = `20.0`, max food = `20`.
  - Natural regeneration requires **`food >= 18`** (rapid regen when `food == 20` and `saturation > 0`).
  - Sprinting is disabled at **`food <= 6`**.
  - Starvation damages player at `food == 0` (down to 10 HP Easy, 1 HP Normal, 0 HP Hard).
- **Oxygen / Drowning**:
  - Max `air = 300` ticks (15s). Drowning damage (2 HP/s) starts at `air == 0`.
  - Trigger emergency swim-up / air-pocket escape as soon as **`air < 90`** (4.5s margin).
- **Light & Hostile Spawning**:
  - Hostile Overworld mobs spawn on solid blocks where **`block_light == 0`** (even in caves at daytime).
  - Placing a `torch` (light level 14) every ~10-12 blocks in tunnels eliminates rear ambush spawns.
- **Shield & Mob Counterplay**:
  - Holding `shield` in offhand and using (right-click) blocks 100% of melee damage, arrows, and creeper blasts from the front arc. Vindicator/brute axes disable shields for 5s.
  - **Creeper**: Fuse is **1.5s** when `< 3` blocks away; cancels fuse if player retreats **`> 7` blocks**. Placing 1 solid block at feet height between player and creeper absorbs ~90% of explosion damage, followed immediately by a 180-degree sprint away.
  - **Skeleton**: Strafe laterally or close distance with shield raised; never walk straight forward unshielded.
  - **Zombie / Spider**: Never charge melee if unshielded and unarmored with low HP; prioritize crafting `shield` (1 iron + 6 planks) as the #1 defensive milestone.
  - **Enderman**: Neutral unless looked at in the eyes; build a 2-block-high roof (`2` air tall, ceiling on 3rd block) so 3-tall Endermen cannot reach the player.
  - **Piglin (Nether)**: Wear at least 1 piece of **Gold Armor** (boots = 4 gold ingots) to prevent Piglin aggro; never open chests or mine gold near Piglins without cover.

## 5. Speedrun / Progression Milestones (Iron -> Nether -> End)

1. **Iron Kit Budget** (exact ingot counts):
   - Phase 1 (Survival core): `iron_pickaxe` (3) + `shield` (1) = **4 ingots**.
   - Phase 2 (Full progression kit): `bucket` (3) + `iron_sword` (2) + `flint_and_steel` (1) + full iron armor (`8+7+5+4 = 24`) = **30 ingots** (34 total).
2. **Nether Portal Casting (Speedrun method, zero diamond pickaxe required)**:
   - Minimum valid interior = `2 wide x 3 tall` (frame `4x5` = **10 obsidian** skipping corners).
   - **Fluid Source & Dry-Obsidian Mining Rule**: Only **`water[level=0]`** can be scooped with a `bucket` (flowing `level=1..7` cannot), and only **`lava[level=0]`** + water produces **`obsidian`** (flowing `lava[level=1..7]` + water produces cobblestone). After turning lava to obsidian, **re-scoop the `water[level=0]` source back into `water_bucket` BEFORE mining** (flowing water pushes the player and cancels/slows 9.4s obsidian breaks 5x-25x), and check `y - 1` below each obsidian block so only solid-bottom (`!lava`) obsidian is mined (`--timeout 18`).
   - **Portal Orientation & Ignition Rule**: Always orient the 4x5 portal plane perpendicular to the player (`z = oz`) with a cleared front gallery (`z = oz - 1`), ignite via **`horizon-ctl place (ox+1, oy+1, oz) --item flint_and_steel`** (targets the interior air block -> clicks the TOP face of bottom obsidian instead of `interact`, which clicks the front face and lights fire outside the portal!), and detect existing unlit 4x5 frames so restarts ignite & enter instead of re-mining the finished frame.
3. **Nether Objectives**:
   - Locate Nether Fortress -> collect **6-7 `blaze_rod`** (12-14 `blaze_powder`).
   - Collect **12+ `ender_pearl`** (Enderman 2-high roof trap or Piglin gold bartering).
   - Craft **12-14 `ender_eye`**.
4. **Stronghold & End Dragon**:
   - Throw `ender_eye` triangulation -> dig down into Stronghold -> fill remaining End Portal frames (never dig straight down into lava beneath the portal).
   - In The End: bring `water_bucket` (MLG + Enderman repellent), `blocks` (64+ cobble), `bow` + arrows (or snowballs/blocks to pillar), `beds` (optional one-cycle), and carved pumpkin or shield.
   - Destroy **10 End Crystals** (2 iron-barred cages require breaking/exploding through bars), then damage Dragon on the bedrock fountain perch (immune to arrows while perched; melee/axe crits or shielded bed-blasts).
