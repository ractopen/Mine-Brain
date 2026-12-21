# Shared Safety, Recovery & Efficiency Protocols (`common_safety_and_recovery`)

Cross-cutting rules enforced automatically in `horizon-mine-rs` (`src/baritone.rs`, `src/craft.rs`, `src/inventory.rs`, `src/main.rs`) across every task `00` -> `09`.

## 1. No-Bare-Hand-Stone Gate (`src/baritone.rs::has_any_pickaxe`)
- Breaking stone bare-handed takes `7.5s/block` and drops nothing (`wooden_pickaxe` is `1.15s/block`, 6.5x faster).
- `configure_survival()` automatically sets `/b set allowBreak false` whenever inventory contains no pickaxe.
- `bmine` permits bare-hand breaking **only** for soft blocks (`*_log`, `*_leaves`, `dirt`, `grass_block`, `sand`, `gravel`, `clay`) and refuses to start on stone/ore/obsidian until a pickaxe is crafted.

## 2. Baritone Setting Commit Delay & Fail-Fast Rejection
- After changing `allowBreak` or `autoTool`, always wait `>= 150–200ms` (3–4 ticks) before sending `/b mine` or `/b goto` so Baritone commits the setting first.
- `wait_while()` checks `horizon-ctl messages` after 4s of stall for `"Unable to mine"`, `"No path to the goal"`, or `"Unable to do it"` and aborts immediately instead of hanging 25s.

## 3. Auto-Fight Nearby Hostiles (`src/baritone.rs::find_nearby_hostile`)
- During every `bmine` / `bgoto` / `dragon-run` wait loop:
  - Scans `horizon-ctl entities` for hostile mobs within `<= 6.5` blocks (`zombie`, `skeleton`, `spider`, `cave_spider`, `husk`, `drowned`, `stray`, `wither_skeleton`, `blaze`, `silverfish`, `witch`, `slime`, `hoglin`, etc.).
  - Automatically runs `/b pause` -> equips best sword -> `horizon-ctl hunt <mob> --timeout 15` -> `collect 6` -> `/b resume`.
  - **Never** provokes neutral mobs (`enderman`, `piglin`, `zombified_piglin`, `iron_golem`) and avoids blind melee against `creeper` / `warden`.

## 4. Smart Death Recovery (`src/baritone.rs::recover_from_death`)
- On death (`HP <= 0` or `screen` contains `"death"`):
  1. Immediately respawn (`horizon-ctl respawn`).
  2. Evaluate recovery cost vs re-gearing cost:
     - **Recover** if death point is `<= 150` blocks away, dry/reachable (not lava/void/flooded cave), and carried valuable gear (iron/diamond/obsidian/rods/pearls). Walk back with `/b set allowBreak false` + `/b set allowPlace true` so empty hands follow existing tunnels and pillar out of pits without punching stone.
     - **Skip recovery & re-gear** if `> 150` blocks away, unreachable without digging stone bare-handed, flooded, or only basic stone tools were lost (`< 60s` to re-gear cleanly from `00_get_wood` -> `01_stone_bootstrap`).

## 5. Open-Screen & Hotbar Guards (`src/craft.rs`)
- `ensure_playing()` closes any stray chat or menu screen (`horizon-ctl close`) before `open-inventory`, `interact`, or `collect`.
- `ensure_in_hotbar()` swaps `crafting_table` / `furnace` from main inventory (`9..35`) into hotbar (`0..8`) before `horizon-ctl place --item`.

## 6. Wood-Aware Station Pickup (`src/craft.rs::wood_plank_equivalents`)
- When wood is plentiful (`logs * 4 + planks >= 16`), leaving a temporary `crafting_table` during batch crafting saves time.
- When wood is low (`< 16` plank equivalents), any newly placed `crafting_table` is automatically broken and collected with the best axe right after crafting.

## 7. No-Deep-Cave-Without-Food-And-Shield Gate (`tasks/04_diamonds_and_obsidian.json`)
- Never descend to deep caves (`Y < 0`) with `0` cooked food or without a `shield` in offhand (`504`): winning 3+ consecutive fights without food leaves HP unable to regenerate and leads to avoidable deaths.
- Always secure `shield` + `>= 8` cooked food + `water_bucket` before deep diamond/obsidian runs or entering the Nether.
