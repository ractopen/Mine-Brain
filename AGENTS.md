# Mine-Brain Engineering Guide & Agent Rules (`AGENTS.md`)

Operational manual for developing **Mine-Brain** (100% pure-Rust, MIT-licensed Game-AI workspace) on **Linux** for **Horizon (Minecraft: Java Edition 26.3 / 1.21.11)**.

---

## 1. Layered Workspace Architecture

```text
rules/mc-<ver>/
  rules.json          # Layer 0: Hardline MC physics (harvest tiers, mob profiles, reflex thresholds)
  goap_actions.json   # Layer 3A: GOAP action graph (preconditions, consumes, produces, time costs)
tasks/
  00_get_wood.json .. 09_end_crystals_and_dragon.json, recover_loot.json
                      # Layer 3B: Declarative HTN JSON workflows
crates/
  mb-core/            # Domain types, world memory, incident-aware JSONL runlog
  mb-rules/           # Versioned rule-pack loader & schema validation
  mb-transport/       # CtlClient trait, NDJSON socket, horizon-ctl CLI, optional MCP HTTP
  mb-physics/         # Clean-room player kinematics & AABB collision
  mb-pathfinder/      # Clean-room 3D A* (walk, jump, step-up, mine, pillar, bridge)
  mb-ai/              # Reflex, Utility, Aim/MLG, GOAP, HTN, Baritone & NativePhysicsController
  mb-cli/             # `minebrain` CLI binary
  mb-gui/             # `minebrain-gui` native Linux egui desktop panel
themes/               # JSON themes for `minebrain-gui`
scripts/              # Low-RAM Workspace 2 test runner (`run_parallel_datasets.sh`)
docs/                 # GOAL.md, ARCHITECTURE.md, TESTING_RULES.md, DRAGON_RUN_LOG.md
```

### Hard Engineering Rules
- **Build on GitHub Actions, test locally:** Do NOT run full `cargo build --release --workspace` locally while Minecraft/Horizon is running on this 8 GB host. Let GitHub Actions (`.github/workflows/ci.yml` and `.github/workflows/release.yml`) compile release archives, and pull prebuilt binaries via `gh release download` when testing. Use `CARGO_BUILD_JOBS=2 cargo test -p <crate>` for targeted local checks, and `cargo clean` to avoid multi-GB `target/` bloat.
- **Clean-room MIT Rust only:** Never copy or translate GPL-3.0 code (such as UnionClef). Implement physics, pathfinding, aim, and ballistics strictly from first principles.
- **File-size cap:** Keep every `.rs` source file `<= 350` lines.
- **Zero panics in production:** Never use `.unwrap()` or `.expect()` outside `#[cfg(test)]`.
- **Keep `CtlClient` mockable:** Route all game I/O through `CtlClient` so every AI layer stays unit-testable offline.
- **Zero generic emojis:** Never use decorative emojis in code, UI, logs, commits, or docs.

---

## 2. Verified Horizon-CTL & Native Baritone Invariants

- **Slot IDs:** Furnace `300` (input), `301` (fuel), `302` (output). Crafting grid `100..108` (`100..103` in 2x2), result `200`. Armor `500..503`, offhand `504`.
- **UI & Timing:** Close stray screens (`screen != "playing"`) before inventory/interact calls; poll `screen` after `interact`; wait `>= 120ms` after `click-slot` before `close`.
- **Baritone Sync & Drops:** Wait `>= 200ms` after changing `/b set allowBreak`; craft `wooden_pickaxe` before `b.mine stone`; keep `mineDropLoiterDurationMSThanksLouca >= 450` and call `ctl.collect(8)` after `b.mine`; fail-fast on `"Unable to mine"` / `"No path to the goal"`.
- **Entities & Combat:** `horizon-ctl hunt` requires the numeric entity ID. `horizon-ctl mouse right down/up` controls offhand shield blocking.

---

## 3. Testing, Anti-Loop & Verification

- Follow [`docs/TESTING_RULES.md`](docs/TESTING_RULES.md) for stateless testing, `MINEBRAIN_LOG_MODE=incidents`, portal/lava/pickup guards, and low-RAM Workspace 2 execution.
- Let GitHub Actions CI run the full `fmt` / `clippy` / `test --workspace` gate on every push to `main`.
