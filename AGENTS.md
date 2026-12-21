# Horizon-Mine Engineering Guide & Agent Rules (`AGENTS.md`)

Authoritative, future-proof operational manual for developing **`horizon-mine-rs`** (Rust Game-AI core) and **`horizon-mine`** (optional Python GTK4/Tkinter UI) for **Horizon (Minecraft: Java Edition)** across **Linux, macOS, and Windows CMD/PowerShell**.

---

## 1. Layered Architecture & Data-First Scaling

Never dump logic into flat files or nested `if/else` spaghetti. Follow the 4-layer architecture (details in [`docs/ARCHITECTURE.md`](docs/ARCHITECTURE.md)):

```text
rules/mc-<ver>/
  rules.json          # Layer 0: Hardline MC physics (harvest tiers, mob sight/threat profiles, reflex thresholds)
  goap_actions.json   # Layer 3A: GOAP action graph (preconditions, consumes, produces, time costs)
tasks/
  00_get_wood.json .. 09_end_crystals_and_dragon.json, recover_loot.json
                      # Layer 3B: Pure executable HTN JSON workflows (skip_if, if/else, chaining)
src/
  core/               # types.rs, ctl.rs (CtlClient trait + cross-platform HorizonCtlCli), memory.rs, runlog.rs
  ai/                 # brain.rs (rules loader + Layer-1 Reflex Arbiter), combat.rs, goap.rs, task_engine.rs
  actions/            # baritone.rs, craft.rs, inventory.rs, tools.rs, tasks.rs, dragon_run.rs
  lib.rs              # Layered crate root + crate-level re-exports + unit tests
  main.rs             # Thin CLI entrypoint
docs/                 # GOAL.md, ARCHITECTURE.md, AUTOMATION_GUIDE.md, DRAGON_RUN_LOG.md
bin/ & tests/         # Thin GTK4/Tkinter wrappers (delegating heavy logic to Rust) & Python tests
```

### Scaling Rules (Future-Proofing)
- **Data over code:** New Minecraft versions (`mc-26.4`, etc.), new mobs/bosses, new harvest tiers, and new crafting/farming goals belong in **`rules/mc-<ver>/*.json`** and **`tasks/*.json`** first — only add Rust code for new engine primitives.
- **Keep `CtlClient` mockable:** Never shell out to raw `horizon-ctl` subprocesses inside AI or action modules; always call through `CtlClient` so every decision engine stays fast and unit-testable without a running game.
- **Single source of truth for tasks:** Keep `tasks/` strictly executable `.json` files; keep all human/design documentation under `docs/`.
- **Cross-platform by default:** Support Linux, macOS, and Windows (`horizon-ctl.exe`, `%LOCALAPPDATA%` / `%APPDATA%`, no POSIX-only shell assumptions inside Rust).

---

## 2. Core Game-AI & Survival Design Principles

- **Layer 0 Hardline Laws:** Always validate `GameRules::check_can_harvest()` before any mining action — mathematically prevent breaking `diamond_ore` with wood/stone, `iron_ore` with wood, `obsidian` without diamond, or `stone` bare-handed.
- **Layer 1 Reflex Preemption (`src/ai/brain.rs`):** Survival reflexes (`ImmediateEvade` for close unshielded Creepers, `LeaveImmediately` via `/b invert` when outmatched or in Creeper ambush range, `BlockOff` when cornered, directional offhand `shield` blocking, auto-eat) ALWAYS preempt active macro tasks.
- **Layer 2 Utility & Economics:**
  - **16m Sight Threat vs Combat Power:** Weigh every visible mob within 16m against live weapon tier, worn armor (`0..4`), offhand shield (`+25`), HP ratio, and adaptive win/loss memory (`learned_threat_multiplier`).
  - **Tool Economics (`src/actions/tools.rs`):** Fast-burn best pickaxe in X-Ray mode (`legitMine=false`); conserve low-durability iron/diamond picks in Legit mode (`legitMine=true`).
  - **Bootstrap Efficiency:** 3 logs -> `wooden_pickaxe` -> `6 cobble` -> `stone_axe` + `stone_pickaxe` -> bulk wood (daytime only) -> early 4-iron **`shield` + `iron_pickaxe`** -> full gear -> extra diamonds upgrade to Diamond Armor; `golden_boots` auto-equipped in Nether for Piglins.
  - **Smart Recovery & Stuck Math:** Evaluate lava/fire/void/TNT destruction, 300s despawn clock, deep-cave risk, and stuck-vs-reset speed math before chasing death loot. Always clear **both** Baritone (`/b wp clear death`) and Mors (`.waypoint remove deathN`) waypoints when done/skipped.
- **Inventory & Station Hygiene:**
  - Auto-run `organize_inventory()` after every `craft`, `bmine`, `bgoto`, `collect`, and JSON task (hotbar `0=sword, 1=pick, 2=axe, 3=bow/shovel, 4=food, 5=ender_eye/pearl/torch, 6=blocks, 7=water_bucket/bucket, 8=flint_and_steel/bed`; evict clutter; merge partial stacks; return swapped armor to `src`).
  - Auto-convert logs -> planks when recipes need planks; auto-craft `crafting_table`/`furnace` if none is within 20m; carve a 1-block wall alcove in tight tunnels; skip breaking temporary `crafting_table` if any hostile is within 10m.

---

## 3. Verified Horizon-CTL & Native Baritone Invariants

- **Slot IDs:** Furnace `300` (input), `301` (fuel), `302` (output). Crafting grid `100..108` (`100..103` in 2x2), result `200`. Armor `500..503`, offhand `504`.
- **UI & Timing:** Close stray screens (`screen != "playing"`) before inventory/interact calls; poll `screen` after `interact`; wait `>= 120ms` after `click-slot` before `close`.
- **Baritone Sync:** Wait `>= 200ms` (4 ticks) after changing `/b set allowBreak` before issuing `/b mine`; fail-fast on `"Unable to mine"` / `"No path to the goal"` chat rejections.
- **Entities & Combat:** `horizon-ctl entities` stores mob ID in `"type"` (`"minecraft:zombie"`) and numeric `"id"`. `horizon-ctl hunt` requires the **numeric entity ID** (never a mob name string). `horizon-ctl mouse right down/up` controls offhand shield blocking.
- **Probabilistic Drops:** Uncap Baritone block count for probabilistic drops (e.g., `flint` from `gravel`) and stop via `wait_while` the moment inventory meets the target.

---

## 4. Telemetry-Driven Iteration Loop

Every live failure must turn into a permanent fix + unit test:
1. Run live and inspect `horizon-mine-rs log 20` (`~/.local/state/horizon-mine/run_events.jsonl` captures `pos`, `hp`, `food`, `nearby_mobs`, damage drops, reflex actions, crafts, and stalls).
2. Fix the root cause in JSON rules/tasks or Rust layers, and add a unit test in `src/lib.rs` locking in the behavior.
3. Update `CHANGELOG.md` and `docs/DRAGON_RUN_LOG.md` after major milestones.

---

## 5. Git Branching & Verification Gate

- **Branch Naming:**
  - `main` — stable trunk
  - `dev/mc-<version>` (e.g. `dev/mc-26.3`) — active development per Minecraft version
  - `release/mc-<version>` (e.g. `release/mc-26.3`) — verified release per Minecraft version
  - `feat/<topic>` / `fix/<topic>` — short-lived branches off `dev/mc-<version>`
- **Pre-Commit Verification Gate:**
  1. Rust changes: `cargo test && cargo build --release` (keep `~/.local/bin/horizon-mine-rs` symlinked to `target/release/horizon-mine-rs`).
  2. Python/GUI changes: `python3 -m unittest discover -s tests -v`.
  3. Zero generic emojis in code, UI, logs, commits, or docs.
