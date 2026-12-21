# Task 03: Iron Age & Full Survival Kit (`03_iron_age`)

Gather iron + flint, smelt fast in parallel furnaces, and craft the survival kit in **strict defensive priority order**.

## Entry Condition
- `stone_pickaxe`, `stone_sword`, `>= 8` coal, `>= 8` food, `torches`.

## Exit Condition
- `iron_pickaxe` (1–2x), `iron_sword`, `shield` (offhand `504`), `water_bucket` (slot `7`), `flint_and_steel`.
- Full Iron Armor equipped (`500..503`): Helmet, Chestplate, Leggings, Boots.

## Exact Commands

```bash
# 1. Mine 30+ raw_iron (combat-protected bmine auto-fights nearby zombies/skeletons)
horizon-mine-rs bmine 30 raw_iron iron_ore deepslate_iron_ore

# 2. Mine gravel until >= 1 flint (for flint_and_steel)
horizon-mine-rs bmine 1 flint gravel

# 3. Smelt raw_iron (PRO TIP: craft a 2nd/3rd furnace from cobble to smelt 2x-3x faster!)
horizon-mine-rs smelt raw_iron 120

# 4. Batch-craft in STRICT PRIORITY ORDER (defensive essentials first!)
horizon-mine-rs craft iron_pickaxe      # 3 ingots (mine diamonds/gold/faster iron)
horizon-mine-rs craft shield            # 1 ingot + 6 planks (blocks skeletons/creepers/blazes)
horizon-mine-rs craft bucket            # 3 ingots (water MLG + lava extinguish + obsidian)
horizon-mine-rs craft iron_sword        # 2 ingots + 1 stick
horizon-mine-rs craft flint_and_steel   # 1 ingot + 1 flint
horizon-mine-rs craft iron_chestplate   # 8 ingots
horizon-mine-rs craft iron_leggings     # 7 ingots
horizon-mine-rs craft iron_helmet       # 5 ingots
horizon-mine-rs craft iron_boots        # 4 ingots

# 5. Auto-equip armor (500..503) + shield (504) and sort hotbar
horizon-mine-rs organize

# 6. Fill bucket with water from nearest water block
horizon-mine-rs baritone goto water
horizon-baritone ctl select bucket
horizon-baritone ctl use-item
```

## Edge Cases & Logic Gaps Handled
1. **Early 3-Iron Upgrade:** If `stone_pickaxe` drops below 25 durability while mining iron, smelt the first `3 raw_iron` immediately (burning old `wooden_pickaxe` as fuel) -> craft `iron_pickaxe` -> resume mining faster.
2. **Auto-Fight Underground:** `bmine` runs `wait_while()` which pauses Baritone on hostiles within `6.5m`, equips best sword, hunts & collects drops, then resumes.
3. **Flooded Caves:** Keep an eye on bubbles / `water` pockets; do not chase death loot into flooded dark caves if re-gearing on dry ground is faster (`< 60s`).
4. **Pick Up Stations:** After batch-crafting and smelting, break and collect both `crafting_table` and `furnace` before moving on.

## Next Task
-> [04_diamonds_and_obsidian.md](04_diamonds_and_obsidian.md)
