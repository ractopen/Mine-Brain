# Task 09: End Crystals, Ender Dragon & Exit Portal (`09_end_crystals_and_dragon`)

Safely reach the main End Island, destroy all 10 End Crystals (including the 2 caged towers), defeat the Ender Dragon, and walk through the Exit Portal.

## Entry Condition
- Inside `minecraft:the_end`, `water_bucket` in slot `7`, `64+` blocks in slot `6`, `bow` + arrows (or snowballs), best sword, full armor, cooked food.

## Exit Condition
- `0` `end_crystal` entities remaining.
- `ender_dragon` defeated.
- Player enters central lit `end_portal` -> Victory!

## Exact Commands

```bash
# 1. Inspect End spawn platform (void bridge vs underground End Stone)
horizon-mine-rs status
horizon-baritone ctl blocks

# 2. Scan all End Crystals and Ender Dragon
horizon-baritone ctl entities --radius 128

# 3. Destroy uncaged crystals from ground with bow/arrows (or snowballs)
horizon-baritone ctl select bow
horizon-baritone ctl look-at <cx> <cy> <cz>
horizon-baritone ctl use-item

# 4. For caged crystals (2 towers with iron_bars):
#    - Pour water_bucket at tower base first (MLG knockback safety!)
#    - Pillar up with cobblestone (Baritone /b goto <cx> <cy-2> <cz>)
#    - Break 1 iron bar -> place 1 solid cobble at foot level between you & crystal -> punch crystal

# 5. Dragon Fight Loop (camp near central bedrock fountain (0, y, 0))
horizon-mine-rs baritone goto 0 0
# Attack under Dragon torso/tail during perch (avoid head breath!):
horizon-baritone ctl select diamond_sword
horizon-baritone ctl attack <dragon_entity_id>

# 6. Once ender_dragon entity disappears, collect XP and enter central Exit Portal
horizon-baritone ctl collect 16
horizon-mine-rs baritone goto end_portal
```

## Edge Cases & Logic Gaps Handled
1. **Obsidian Spawn Platform Over Void:** Always sneak (`--sneak`) when bridging from the 5x5 obsidian platform to the main island, OR throw a spare `ender_pearl` onto the island while watching out for the Dragon's swoop! If spawned buried inside End Stone, dig a 1x3 staircase up first.
2. **Caged Crystal Explosion Self-Kill:** An End Crystal explosion can one-shot you at point-blank range if your feet are exposed. ALWAYS place a solid cobblestone block between your feet and the crystal before breaking it (reduces explosion damage by ~80%).
3. **Dragon Knockback Launch:** Keep `water_bucket` in slot `7` (or pre-place a water pool at the base of the pillar you're climbing) so being flung 40 blocks into the air is a clean zero-damage water landing.
4. **Endermen Aggro:** Keep camera pitch slightly downward when walking around the island. If an Enderman aggros, dump `water_bucket` at your feet — Endermen immediately teleport away from water.
5. **Dragon Breath (`area_effect_cloud`):** Purple acid clouds ignore armor and deal rapid magic damage. Check `entities` for `area_effect_cloud` and step `>= 4` blocks clear immediately; attack the Dragon from underneath its wings/tail rather than in front of its head while perched.

## Run Complete!
Log final stats, total time, and any new edge cases in [../DRAGON_RUN_LOG.md](../DRAGON_RUN_LOG.md).
