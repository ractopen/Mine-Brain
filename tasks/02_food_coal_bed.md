# Task 02: Food, Coal & Bed (`02_food_coal_bed`)

Secure sustainable food, furnace fuel, torches, and a Bed spawn point before committing to deep caves or the Nether.

## Entry Condition
- `stone_pickaxe`, `stone_sword`, `stone_axe`, `furnace`.

## Exit Condition
- `>= 12` `coal` (smelts 96 items + torches).
- `>= 12` cooked food (`cooked_beef`, `cooked_porkchop`, `cooked_mutton`, `bread`).
- `1x bed` crafted and right-clicked to set respawn point (optional during speedrun, strongly recommended before Nether/Stronghold).

## Exact Commands

```bash
# 1. Mine 12+ coal (and craft 8-16 torches for cave lighting)
horizon-mine-rs bmine 12 coal coal_ore deepslate_coal_ore
horizon-mine-rs craft torch

# 2. If underground, surface during daytime for animals
horizon-mine-rs baritone surface

# 3. Hunt passive mobs with stone_sword for raw meat + 3 wool
horizon-baritone ctl select stone_sword
horizon-baritone ctl hunt cow --timeout 25
horizon-baritone ctl hunt pig --timeout 25
horizon-baritone ctl hunt sheep --timeout 25
horizon-baritone ctl collect 10

# 4. Cook meat in furnace (slots 300=input, 301=fuel, 302=output)
horizon-mine-rs smelt beef 40
horizon-mine-rs smelt mutton 40

# 5. Craft bed if >= 3 matching wool, place and interact to set spawn
horizon-mine-rs craft bed
```

## Edge Cases & Logic Gaps Handled
1. **No Coal Found:** Smelt `oak_log` using `oak_planks` / `wooden_pickaxe` to make `charcoal` (`horizon-mine-rs smelt oak_log 15`).
2. **Mismatched Wool Colors:** A bed requires 3 wool of the *same* color (or dye); if mixed, shear/hunt until 3 match, or skip bed until a Village is found (`/locate structure minecraft:village`).
3. **Village Shortcut (Huge Speed Boost):** Run `horizon-baritone ctl command "locate structure minecraft:village"` — a nearby village gives instant **Beds**, **Hay Bales** (stack of `bread`!), and sometimes an **Iron Golem** (`3–5 iron_ingot`).
4. **Nighttime Surface Rule:** Never roam unarmored on the surface at night. Wait underground mining iron (`03_iron_age`) until sunrise or until you have a Bed/Shield.

## Next Task
-> [03_iron_age.md](03_iron_age.md)
