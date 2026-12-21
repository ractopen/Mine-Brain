# Task 07: Ender Pearls & Eyes of Ender (`07_ender_pearls_and_eyes`)

Collect `14–16` Ender Pearls safely, return to the Overworld, and craft `14+` Eyes of Ender.

## Entry Condition
- `blaze_rod >= 7` (target `8`).

## Exit Condition
- Back in `minecraft:overworld` with `ender_eye >= 14` (covers up to 12 empty portal frames + spares).

## Exact Commands

```bash
# Route A (Fastest & Safest): Warped Forest Endermen
horizon-baritone ctl command "locate biome minecraft:warped_forest"
horizon-mine-rs baritone goto <wx> <wz>
# Build a 3x3 roof at Y+2 (2 blocks above floor — Endermen are 3 blocks tall and CANNOT enter!)
# Aggro Endermen from under the roof, then melee & collect:
horizon-baritone ctl hunt enderman --timeout 30
horizon-baritone ctl collect 12

# Route B (Alternative): Piglin Bartering
# Ensure golden_boots are equipped, mine nether_gold_ore -> smelt gold_ingot (32+), drop to Piglins

# Return to Overworld via saved Nether portal waypoint
horizon-mine-rs baritone wp goto nether_portal
horizon-mine-rs baritone goto nether_portal

# Craft Blaze Powder (1 rod = 2 powder) and Eyes of Ender (1 pearl + 1 powder)
horizon-mine-rs craft blaze_powder
horizon-mine-rs craft ender_eye
```

## Edge Cases & Logic Gaps Handled
1. **Never Fight Endermen in Open Space:** Endermen deal heavy damage and teleport behind you. Always stand under a **2-block-high roof** (`3x3` ceiling at `player.y + 2`) OR inside a **2x2 water pool** in the Overworld.
2. **Collect `14–16` Pearls (Not 12):** An End Portal can require up to 12 Eyes to activate, and 2–3 extra Eyes are needed if locating the Stronghold legit (20% shatter chance per throw) — plus 1–2 spare pearls help bridge the End spawn platform!
3. **Portal Refill Check:** Before leaving for the Stronghold, verify your `water_bucket` is full, armor is repaired/equipped, and you are carrying **1 Bed** (for the Stronghold respawn anchor) + `bow` + `32+` arrows + `64+` cobble + `16+` cooked food.

## Next Task
-> [08_stronghold_and_end_portal.md](08_stronghold_and_end_portal.md)
