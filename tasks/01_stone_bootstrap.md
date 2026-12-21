# Task 01: Stone Bootstrap — 3-Cobble Fast Upgrade (`01_stone_bootstrap`)

Upgrade from `wooden_pickaxe` to `stone_pickaxe` after just **3 cobblestone**, cutting mining time in half, then finish the full Stone Kit + Furnace.

## Entry Condition
- Carrying `wooden_pickaxe` (never mine stone bare-handed — `7.5s/block` with 0 drops vs `1.15s/block` with wood).
- At least `3` planks / `4` sticks available.

## Exit Condition
- `stone_pickaxe` (1x — do NOT waste sticks/cobble on a 2nd stone pickaxe; upgrade to `iron_pickaxe` next).
- `stone_sword`, `stone_axe`, and `furnace` (1x, or 2–3x if extra cobble is already mined).
- Hotbar organized (`0=sword, 1=pick, 2=axe, 3=shovel, 4=food, 5=torch, 6=blocks`).

## Exact Commands

```bash
# 1. Mine ONLY 3 cobblestone with wooden_pickaxe (fast upgrade!)
horizon-mine-rs bmine 3 cobblestone stone

# 2. Immediately craft stone_pickaxe (mines 2x faster than wooden)
horizon-mine-rs craft stone_pickaxe

# 3. Mine 20+ cobblestone with stone_pickaxe (for sword, axe, 2x furnaces, building blocks)
horizon-mine-rs bmine 20 cobblestone stone

# 4. Batch-craft stone tools + furnace in one stop, then organize hotbar
horizon-mine-rs craft sticks
horizon-mine-rs craft stone_sword
horizon-mine-rs craft stone_axe
horizon-mine-rs craft furnace
horizon-mine-rs organize
```

## Edge Cases & Logic Gaps Handled
1. **No-Bare-Hand-Stone Gate:** `bmine` checks `has_any_pickaxe()` and refuses to start if no pickaxe is in inventory.
2. **Don't Trash `wooden_pickaxe`:** Keep the spent `wooden_pickaxe` in inventory to burn as **free furnace fuel** (smelts 1 item) during `03_iron_age`.
3. **Carry Your `crafting_table`:** Before digging deep underground, break and collect the surface `crafting_table` with `stone_axe` so you never craft duplicate tables.
4. **Deepslate / Blackstone Compatibility:** `src/craft.rs` accepts `cobblestone`, `cobbled_deepslate`, and `blackstone` interchangeably for stone tools and furnaces.

## Next Task
-> [02_food_coal_bed.md](02_food_coal_bed.md) (or mine nearby coal/iron first if already underground at Y=16..50!)
