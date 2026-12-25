---
name: minecraft-ai
description: >-
  Authoritative Minecraft 1.21-26.3 survival mechanics, AltoClef/Utility-AI game-agent
  architecture patterns, and Horizon-Native protocol invariants for Mine-Brain. Use this
  skill whenever designing, debugging, or optimizing Mine-Brain tasks, pathfinding,
  mining, crafting, smelting, survival reflexes, combat, Nether progression, or End
  Dragon fights.
---

# Minecraft Autonomous AI Engineering Skill (`Mine-Brain`)

Use this skill before editing Rust AI logic (`crates/mb-ai/`, `crates/mb-pathfinder/`, `crates/mb-transport/`) or HTN task definitions (`tasks/*.json`) so every decision aligns with exact Minecraft 1.21-26.3 mechanics and proven autonomous Game-AI architecture.

## Reference Modules (Load On Demand)

- **Minecraft 1.21-26.3 Mechanics Reference**: [mc_mechanics.md](./references/mc_mechanics.md)
  - Harvest tiers, tool matching, ore Y-level distributions, air-exposure rules, smelting/fuel math, light/mob-spawn rules, hunger/oxygen/combat/shield/creeper physics, Nether portal casting, Blaze/Stronghold/End Dragon mechanics, and MC 26.3 passable blocks.
- **Autonomous Game-AI Architecture & Horizon-Native Playbook**: [game_ai_architecture.md](./references/game_ai_architecture.md)
  - AltoClef task chains, priority interrupts, inventory-first goal pruning, blackboard caching, target-blacklisting hysteresis, occlusion peeling, opportunistic multitasking, portable station reclaim, and `horizon-ctl` protocol invariants.

## Mandatory Pre-Change Checklist

Before shipping any task JSON or Rust AI change, verify all 7 gates:

1. **Inventory-First Goal Pruning**: Does the step check whether the player already holds the target item OR materials for a strictly superior tier (e.g., `cobblestone >= 3` skips `wooden_pickaxe`; `iron_pickaxe` skips `stone_pickaxe`)?
2. **Harvest-Tier & Tool Correctness**: Never mine a block with a tool tier that drops nothing (e.g., `iron_ore` needs stone+, `diamond_ore`/`gold_ore` needs iron+, `obsidian` needs diamond+). Switch tools in 0ms via `ToolCache` before every `break_block`.
3. **Priority Reflex Safety**: Long-running loops (walking, tunneling, mining, smelting, crafting) must yield to higher-priority survival reflexes: drowning (`air < 90`), lava/fire escape, falling/cliff sneak, creeper blast-block + sprint-away, hostile defense (never charge zombies unshielded/unarmored), and food/regen management (`food < 18` halts natural regen; `food <= 6` disables sprint).
4. **Anti-Thrashing Hysteresis & Occlusion Peeling**: Never re-target the same coordinates after 0 progress. If line-of-sight to a reachable block is blocked, ray-peel 1-2 safe non-liquid occluding blocks before retrying; if still 0 blocks mined, blacklist the coordinate.
5. **Zero-Waste Resource & Time Economy**:
   - Always reclaim newly placed `crafting_table` and `furnace` when no hostile is within 10 blocks (collect output `302`, unused fuel `301`, and remaining input `300` first).
   - Scale smelt waits to actual input count (`10s * count + 3s`) and opportunistically mine nearby veins or chop nearby wood during long smelts (`>= 14s`).
   - Light dark tunnels (`block_light == 0`) with torches to prevent behind-the-back mob spawns.
6. **Horizon-Native Protocol Compliance**:
   - Strip `[prop=val]` blockstate suffixes from `horizon-ctl blocks`.
   - Use `goto --near 0.3` (not `0.85`) for single-block step-ups and verify `after.y > cur.y`.
   - Use `sky_light >= 8` + walkable neighbor check for surface detection under shaded forest canopies.
   - Never call `close_screen` when `screen == "dead"` (use `respawn` first).
7. **Mine-Brain Repo Gates**:
   - Every `.rs` file `<= 350` lines; zero `.unwrap()`/`.expect()` outside `#[cfg(test)]`; `cargo fmt --all`; zero clippy warnings; zero generic emojis anywhere.
   - Offload release builds to GitHub Actions (`minebrain-linux-x86_64`) on 7.5 GiB RAM host and hot-swap `~/.local/bin/minebrain`.

## Validation Workflow

1. Run `cargo fmt --all`, `wc -l` on modified `.rs` files (`<= 350`), and `python3 -m json.tool` on modified `tasks/*.json`.
2. Push to `main`, wait for green CI (`Format`, `Clippy`, `Test`, `Build`), and hot-swap `~/.local/bin/minebrain`.
3. Visually verify live execution via `horizon-ctl screenshot /tmp/ws2_frame.png` + `read_file`, plus `state`, `inventory`, and `ws2_runner.log`.
