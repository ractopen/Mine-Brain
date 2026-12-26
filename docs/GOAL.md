# Project Goal & Roadmap (`GOAL.md`)

## Objective

Build a lean, 100% pure-Rust, MIT-licensed autonomous Minecraft player for **vanilla Horizon (Minecraft: Java Edition 26.3 / 1.21.11)** on **Linux** that plays Survival **from an empty-handed spawn to defeating the Ender Dragon and entering the Exit Portal** — with zero Baritone or third-party pathing mods.

---

## End-to-End Stage Pipeline

| Stage | Goal | Key Capabilities |
| :--- | :--- | :--- |
| `00_get_wood` | Wood bootstrap | Direct tree chopping, plank/stick/table crafting, wooden pickaxe. |
| `01_stone_bootstrap` | Stone kit & loot | Nearest-first stone mining, full stone kit + furnace, risk-gated structure chest scan. |
| `02_food_coal_bed` | Food, coal & bed | Dual-furnace smelting with productive side-tasks, same-color bed crafting, Overworld night sleep. |
| `03_iron_age` | Fast iron kit | Iron pickaxe, offhand shield, bucket, flint & steel, clustered hotbar (`0..8`). |
| `04_diamonds_and_obsidian` | Diamond gear & obsidian | Safe `Y=-50` dive, diamond pickaxe/sword, `golden_boots`, dry-shore water-quenched 10 obsidian (or quench-first Ruined Portal repair). |
| `05_nether_portal` | Nether entry | Surplus backup stash chest, 4x5 cornerless portal builder (X/Z axis), verified ignition & entry. |
| `06_nether_fortress_and_blazes` | Blaze rods | Fortress locate, lava-safe bridging, Ghast fireball deflect, 7 Blaze Rods. |
| `07_ender_pearls_and_eyes` | Pearls & Eyes | Warped Forest 3x3 canopy Enderman farm / Piglin bartering, return portal, 14 Eyes of Ender + bow/arrows. |
| `08_stronghold_and_end_portal` | End entry | Stronghold locate, spiral descent, flat-floor spawn bed, End Portal filling. |
| `09_end_crystals_and_dragon` | Victory | Ballistic End Crystal sniping + caged pillar blast-shielding, breath dodge, perch melee, Exit Portal. |

---

## Milestones

- [x] Lean 4-crate pure-Rust workspace (`v0.5.0`), MIT licensed, zero Baritone
- [x] Persistent Unix/TCP NDJSON socket, incremental `WorldCache`, slab/stair 3D A\*, ballistics & MLG clutch
- [x] 20 Hz priority reflex layer, interruptible actions, flight-recorder telemetry, and hot-reloadable `params.json`
- [x] Offline regression test suite (`21+` unit tests) & GitHub Actions CI/Release pipelines
- [ ] Full uninterrupted Spawn -> Nether -> Stronghold -> **Ender Dragon Kill** verified live on WS2
