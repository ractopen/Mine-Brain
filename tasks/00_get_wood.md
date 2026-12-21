# Task 00: Get Wood (`00_get_wood`)

Gather initial wood logs efficiently without wasting time or leaving duplicate crafting tables behind.

## Entry Condition
- Fresh spawn or low wood (`logs * 4 + planks < 16`).
- Game screen must be `"playing"` (close chat/menus first via `horizon-baritone ctl close`).

## Exit Condition
- `>= 6` logs total during daytime (or `>= 4` logs if nighttime so we get underground fast).
- `wooden_pickaxe` + `crafting_table` crafted (1 table total; carry it when relocating).

## Exact Commands

```bash
# 1. Close any open chat/UI screen
horizon-baritone ctl close

# 2. Chop 6 logs of any nearby tree type (soft-block bare-hand allowed, combat-protected)
horizon-mine-rs bmine 6 oak_log,birch_log,spruce_log,dark_oak_log,acacia_log,poplar_log oak_log birch_log spruce_log

# 3. Craft 12 planks (3 logs) + 4 sticks + 1 crafting_table + 1 wooden_pickaxe
horizon-mine-rs craft planks
horizon-mine-rs craft planks
horizon-mine-rs craft planks
horizon-mine-rs craft sticks
horizon-mine-rs craft crafting_table
horizon-mine-rs craft wooden_pickaxe
```

## Edge Cases & Logic Gaps Handled
1. **Baritone `allowBreak` Tick Race:** `bmine` sets `/b set allowBreak true` and waits `200ms` (4 ticks) before sending `/b mine` so Baritone never rejects with `"Unable to mine when allowBreak is false"`.
2. **Mixed Forests:** Always pass a comma-separated inventory list (`oak_log,birch_log,...`) to `bmine` so Baritone does not over-mine when chopping mixed oak + birch trees.
3. **No Trees Nearby (Ocean / Desert / Plains Spawn):**
   - Cheat-assisted fast path: `horizon-baritone ctl command "locate biome minecraft:forest"` -> `horizon-mine-rs bgoto <x> 70 <z>`.
   - Legit fallback: `horizon-mine-rs baritone explore` until `horizon-baritone ctl find-block oak_log 48` returns hits.
4. **Nighttime Spawn:** Cap target to `4` logs, craft `wooden_pickaxe` immediately, and go to `01_stone_bootstrap` underground rather than roaming dark woods empty-handed.
5. **Station Conservation:** If wood drops below 16 plank-equivalents (`< 4` logs), `horizon-mine-rs craft` automatically breaks and picks up a newly placed `crafting_table` with the best axe.

## Next Task
-> [01_stone_bootstrap.md](01_stone_bootstrap.md)
