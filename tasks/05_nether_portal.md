# Task 05: Build, Waypoint & Enter Nether Portal (`05_nether_portal`)

Build a safe 4x5 Nether Portal on flat ground near your Bed, save waypoints on **both sides**, and enter the Nether safely.

## Entry Condition
- `>= 10` `obsidian`, `flint_and_steel` (bring a spare flint + iron ingot if possible!), `golden_boots`, `64+` `cobblestone`, `shield`, `16+` cooked food.

## Exit Condition
- `dimension == "minecraft:the_nether"`.
- Both `ow_portal` and `nether_portal` waypoints saved in Baritone.

## Exact Commands

```bash
# 1. Surface to flat ground (Y >= 63) and save Overworld portal waypoint
horizon-mine-rs baritone surface
horizon-mine-rs baritone wp save ow_portal

# 2. Equip golden_boots in slot 503 BEFORE entering the Nether (prevents instant Piglin aggro)
horizon-mine-rs organize

# 3. Frame 4x5 portal (10 obsidian, corners omitted) & light with flint_and_steel
# (or let `horizon-mine-rs dragon-run` execute G4 automatically)
horizon-baritone ctl select flint_and_steel
horizon-baritone ctl interact <ox> <oy> <oz>

# 4. Walk into lit purple portal blocks and wait 5s for dimension switch
horizon-mine-rs baritone goto nether_portal

# 5. IMMEDIATELY upon entering the Nether, save return waypoint & switch Baritone to Nether safety
horizon-mine-rs baritone wp save nether_portal
horizon-mine-rs baritone set avoidance true
horizon-mine-rs baritone set mobAvoidanceCoefficient 2.5
horizon-mine-rs baritone set allowWaterBucketFall false
horizon-mine-rs baritone set maxFallHeightNoWater 3
horizon-mine-rs baritone set allowParkour false
```

## Edge Cases & Logic Gaps Handled
1. **Portal Over Lava Ocean:** Immediately check blocks around your Nether spawn (`horizon-baritone ctl blocks`) before moving — build a `3x3` cobblestone safety cage around the Nether portal so a Ghast cannot knock you off or extinguish the portal.
2. **Water Evaporates in Nether:** Disable `allowWaterBucketFall` immediately upon arrival so Baritone never tries to MLG-water-bucket off a Nether cliff!
3. **Extinguished Portal Recovery:** Always carry `flint_and_steel` (never drop it). If lost, craft Fire Charge from `blaze_powder + coal + gunpowder` (Ghast drop).

## Next Task
-> [06_nether_fortress_and_blazes.md](06_nether_fortress_and_blazes.md)
