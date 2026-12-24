# Python Monolith Retirement: Feature Gap

The Python CLI/GUI (`bin/horizon-mine*`) was removed in TASK-010. Its full source remains available at the git tag
`legacy-python-v0.3.0`. The Rust engine (`minebrain`) covers Layers 0-4 of the AI brain, but the following
Python-only behaviours have no Rust equivalent yet:

| Area | Python behaviour (see tag) | Planned home |
|---|---|---|
| GUI | GTK4 / Tkinter windows | `mb-gui` (TASK-016) |
| Crops | Crop maturity checks and replanting | future `mb-ai` action |
| Building | Auto bridge, pillar, plug, parkour placement | `mb-pathfinder` (TASK-013) |
| Trees | Deformed-tree BFS, leaf clearing, bottom-up log breaking | future `mb-ai` action |
| Camera | Smooth human-like look interpolation | `mb-ai` aim module (TASK-014) |
| Misc | Auto torch placement, waypoint helpers | future `mb-ai` action |

Behaviours that were ported as Rust tests (`crates/mb-ai/tests/parity.rs`): `looking-at` parsing (flat and nested
Horizon schemas), nested player-state parsing, `find-block` nearest list parsing, and durability-aware tool choice.
