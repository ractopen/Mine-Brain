# Task 04: Diamonds, Gold Boots & Obsidian (`04_diamonds_and_obsidian`)

Prepare for the Nether and End with `diamond_pickaxe` + `diamond_sword`, `golden_boots` (for Piglin pacification), `10+ obsidian` (or a surface lava-pool cast), and ranged ammo (`bow` + `arrow`s or snowballs) for End Crystals.

## Entry Condition
- Full Iron Kit from `03_iron_age` (`iron_pickaxe`, `shield`, `water_bucket`, `flint_and_steel`, full iron armor).

## Exit Condition
- `diamond_pickaxe` (3 diamonds) + optional `diamond_sword` (2 diamonds).
- `>= 10` `obsidian` (OR standing beside a surface lava pool with `water_bucket` for speedrun casting).
- `golden_boots` (`4 gold_ingot`) ready for Nether Piglins.
- `>= 64` `cobblestone` (Ghast-proof!), `>= 16` food, `bow` + `32+` arrows (or snowballs/blocks).

## Exact Commands

```bash
# 1. Descend to diamond layer (Y=-58) and mine 5+ diamonds
horizon-mine-rs baritone goto -58
horizon-mine-rs bmine 5 diamond diamond_ore deepslate_diamond_ore

# 2. Mine 4+ gold ore for golden_boots (pacifies Piglins in Nether)
horizon-mine-rs bmine 4 raw_gold gold_ore deepslate_gold_ore

# 3. Craft diamond_pickaxe (+ diamond_sword if >= 5 diamonds) and smelt gold -> golden_boots
horizon-mine-rs craft diamond_pickaxe
horizon-mine-rs craft diamond_sword
horizon-mine-rs smelt raw_gold 45
horizon-mine-rs craft golden_boots

# 4. Mine 10+ obsidian (after pouring water_bucket over lava source blocks)
horizon-mine-rs bmine 10 obsidian obsidian
```

## Edge Cases & Logic Gaps Handled
1. **Lava Under Obsidian:** Always keep water flowing over the block adjacent to the obsidian you break so the dropped obsidian is pushed into water instead of burning in lava underneath.
2. **Speedrun 0-Diamond Lava-Pool Skip:** If a surface lava pool (`>= 10` lava source blocks) is found near base, you can cast the 4x5 Nether Portal directly using `water_bucket` + `cobblestone` mold without mining obsidian first (saves 5–10 min, though `diamond_pickaxe` is still great for End/Nether speed).
3. **Ruined Portal Shortcut:** Run `horizon-baritone ctl command "locate structure minecraft:ruined_portal"` — often contains pre-built obsidian, gold armor, flint & steel, and enchanted tools!
4. **Deepslate Durability:** Mining at `Y=-58` consumes durability fast; `iron_pickaxe` (`250` uses) handles `5 diamonds` easily, then switch immediately to `diamond_pickaxe` (`1561` uses).

## Next Task
-> [05_nether_portal.md](05_nether_portal.md)
