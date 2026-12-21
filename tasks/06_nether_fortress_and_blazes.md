# Task 06: Nether Fortress & Blaze Rods (`06_nether_fortress_and_blazes`)

Locate the nearest Nether Fortress, travel safely with Nether Baritone settings, and farm `7+` Blaze Rods (target `8`).

## Entry Condition
- Inside `minecraft:the_nether`, `nether_portal` waypoint saved, Nether Baritone settings active (`allowWaterBucketFall false`, `allowParkour false`, `mobAvoidanceCoefficient 2.5`), `shield` in offhand `504`.

## Exit Condition
- `blaze_rod >= 7` (target `8` -> `16 blaze_powder` for 14+ Eyes of Ender).

## Exact Commands

```bash
# 1. Locate nearest Nether Fortress
# Cheat-assisted fast path:
horizon-baritone ctl command "locate structure minecraft:fortress"
# -> Parse [fx, ~, fz], then navigate with Baritone:
horizon-mine-rs baritone goto <fx> <fz>

# Legit fallback (if cheats off):
# horizon-mine-rs baritone explore   # until `horizon-baritone ctl find-block nether_bricks 48` hits

# 2. Once at Fortress, locate Blaze spawner
horizon-baritone ctl find-block spawner 64
horizon-mine-rs bgoto <sx> <sy> <sz>

# 3. Farm Blazes with sword + shield (stay near cover; pause to eat if HP <= 14)
horizon-baritone ctl select iron_sword   # or diamond_sword
horizon-baritone ctl hunt blaze --timeout 30
horizon-baritone ctl collect 12
```

## Edge Cases & Logic Gaps Handled
1. **Wither Skeletons (2.4 blocks tall):** Place a 2-block-high cobblestone archway (`Y+2`) across the Fortress corridor — Wither Skeletons cannot walk underneath 2-high doorways, letting you melee them safely with zero Wither effect.
2. **Ghast Fireballs:** Use `cobblestone` (blast-resistant) rather than `netherrack` for bridges and shelters. Duck into a 2-deep wall alcove if targeted while crossing open terrain.
3. **Blaze Firebursts:** Keep `shield` in offhand `504`; retreat behind a pillar while burning and eat cooked meat so HP never dips below `12/20`.
4. **Hidden Lava Pockets in Netherrack:** Nether has single-block lava pockets inside walls — never sprint blindly while digging tunnels (`allowParkour false`, `avoidance true`).

## Next Task
-> [07_ender_pearls_and_eyes.md](07_ender_pearls_and_eyes.md)
