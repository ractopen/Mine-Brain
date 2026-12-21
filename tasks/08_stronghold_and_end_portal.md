# Task 08: Stronghold & End Portal (`08_stronghold_and_end_portal`)

Travel to the Stronghold, neutralize Silverfish, anchor a Bed right outside the portal room, activate the End Portal, and step into The End.

## Entry Condition
- `ender_eye >= 14`, full armor, `shield`, `water_bucket`, `bow` + `32+` arrows (or snowballs), `64+` cobble, `16+` food, `1+` `bed`.

## Exit Condition
- Spawn point anchored on a `bed` directly outside the End Portal room.
- `dimension == "minecraft:the_end"`.

## Exact Commands

```bash
# 1. Restore Overworld Baritone settings
horizon-mine-rs baritone set allowWaterBucketFall true
horizon-mine-rs baritone set allowParkour true

# 2. Locate Stronghold
# Cheat-assisted fast path:
horizon-baritone ctl command "locate structure minecraft:stronghold"
# (In DragonRun world: [-208, ~, -1696])
horizon-mine-rs baritone goto <sx> <sz>

# Legit fallback: throw eye_of_ender from 2 points ~150 blocks apart and intersect yaw rays.

# 3. Find End Portal room inside Stronghold
horizon-mine-rs baritone goto end_portal_frame

# 4. CRITICAL: Break Silverfish spawner FIRST, then place & click Bed outside portal room!
horizon-baritone ctl find-block spawner 12
horizon-baritone ctl select diamond_pickaxe
horizon-baritone ctl break <sp_x> <sp_y> <sp_z>
horizon-baritone ctl place <bx> <by> <bz> --item white_bed
horizon-baritone ctl interact <bx> <by> <bz>

# 5. Fill empty end_portal_frame blocks with ender_eye and enter End Portal
horizon-baritone ctl select ender_eye
horizon-baritone ctl interact <fx> <fy> <fz>   # repeat for each empty frame
horizon-mine-rs baritone goto end_portal
```

## Edge Cases & Logic Gaps Handled
1. **Bed Anchor Is Mandatory:** Never jump into the End Portal without clicking a Bed right outside the room. A single bad Dragon knockback into the void turns a wipe into a 15-second runback when your Bed is 10 steps away.
2. **Silverfish Chain-Aggro:** Always break the Silverfish `spawner` on the stairs *before* fighting or placing eyes — hitting one Silverfish wakes nearby infested stone blocks.
3. **Lava Pool Under Portal:** Pour `water_bucket` over the lava under the End Portal (turns it to obsidian) and scoop the water back up before jumping in so you never fall into lava if pushed.
4. **Full HP & Food Before Entry:** Eat to `20/20` HP and `20/20` Food before stepping into the portal blocks.

## Next Task
-> [09_end_crystals_and_dragon.md](09_end_crystals_and_dragon.md)
