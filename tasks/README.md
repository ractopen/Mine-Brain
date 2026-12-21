# Horizon-Mine Modular Task Library (`tasks/`)

Self-contained, callable task playbooks for beating **Minecraft: Java Edition 26.3 (Horizon + Native Baritone)** from scratch. Each task can be run independently or chained end-to-end (`00` -> `09`), and every file documents exact entry/exit criteria, commands, and verified edge cases.

## Progression Chain (`00` -> `09`)

| # | Task File | Goal | Key Exit Proof |
| :--- | :--- | :--- | :--- |
| 00 | [00_get_wood.md](00_get_wood.md) | Chop initial logs & keep 1 carried `crafting_table` | `>= 6` logs (`4` at night) + `wooden_pickaxe` |
| 01 | [01_stone_bootstrap.md](01_stone_bootstrap.md) | 3-Cobble fast upgrade -> full stone kit + furnace | `stone_pickaxe`, `stone_sword`, `stone_axe`, `furnace` |
| 02 | [02_food_coal_bed.md](02_food_coal_bed.md) | Surface food, coal fuel, wool & bed spawn | `>= 12` coal, `>= 12` cooked food, spawn set |
| 03 | [03_iron_age.md](03_iron_age.md) | Early iron pick, parallel smelt, full survival kit | Full iron armor (`500..503`), `shield` (`504`), `water_bucket`, `flint_and_steel` |
| 04 | [04_diamonds_and_obsidian.md](04_diamonds_and_obsidian.md) | Diamond pick/sword + 10 obsidian (or lava-pool cast) + gold boots | `>= 10` obsidian (or lava pool), `golden_boots`, bow/arrows |
| 05 | [05_nether_portal.md](05_nether_portal.md) | Frame, light, waypoint & enter Nether Portal | `dimension == "minecraft:the_nether"`, both portals waypointed |
| 06 | [06_nether_fortress_and_blazes.md](06_nether_fortress_and_blazes.md) | Locate Fortress & farm Blaze Rods | `blaze_rod >= 7` (target `8`) |
| 07 | [07_ender_pearls_and_eyes.md](07_ender_pearls_and_eyes.md) | Gather Ender Pearls & craft Eyes of Ender | `ender_eye >= 14` in Overworld |
| 08 | [08_stronghold_and_end_portal.md](08_stronghold_and_end_portal.md) | Locate Stronghold, set Bed anchor, open End Portal | `dimension == "minecraft:the_end"`, Bed placed outside portal room |
| 09 | [09_end_crystals_and_dragon.md](09_end_crystals_and_dragon.md) | Destroy 10 End Crystals, kill Ender Dragon, enter Exit Portal | `ender_dragon` dead + entered central `end_portal` |

## Shared Cross-Cutting Protocols

- [common_safety_and_recovery.md](common_safety_and_recovery.md) — Auto-fight hostiles, smart death recovery (`allowBreak false` vs re-gear), No-Bare-Hand-Stone Gate, Baritone tick-commit delay, open-screen guard, and low-wood station pickup.

## Calling Tasks from CLI

```bash
horizon-mine-rs tasks                  # List all task files
horizon-mine-rs task 00_get_wood       # Print a specific task card
horizon-mine-rs dragon-plan            # Auto-detect current phase from live inventory
```
