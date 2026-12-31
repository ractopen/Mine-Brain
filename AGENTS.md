# Mine-Brain Engineering & Autonomous Training Guide (`AGENTS.md`)

Authoritative manual for developing and training **Mine-Brain** (100% pure-Rust, MIT-licensed, Horizon-Native Game-AI) on **Linux** for the latest **Horizon Stable** release (**Minecraft: Java Edition 26.4.1+**).

> **Branch Policy:** `main` and `dev/mc-26.4` track the latest Horizon Stable release. Older `dev/mc-26.3` is archived since Horizon moved to 26.4.1+.

---

## 1. Lean 4-Crate Architecture (Zero Baritone)

```text
crates/
  mb-protocol/   # Persistent Unix/TCP NDJSON socket, 20 Hz diff InputController, HorizonClient trait, run_state.json
  mb-world/      # Incremental WorldCache, slab/stair 3D A*, ballistics, MLG clutch, rules & recipes
  mb-brain/      # 20 Hz tick loop (100% autonomous by default; LLM optional backup), Blackboard, Reflexes, Stages 00..09
  mb-cli/        # Terminal-first `minebrain` binary (`tui`, `run`, `status`, `bench`, `recover`)
params.json      # Hot-reloaded tuning knobs (zero-compile parameter iteration)
scripts/         # WS2 watcher & token-light digest (`scripts/ws2_digest.sh`)
```

### Hard Engineering Rules
- **Fast local dev builds:** `[profile.dev.package."*"] opt-level = 2` keeps local `cargo build -p mb-cli` at ~0.15s and `cargo test --workspace` at ~0.5s. Do NOT run `--release` locally while Horizon is running.
- **Git identity:** Commit and push in this repo strictly as `ractopen <197402134+ractopen@users.noreply.github.com>`.
- **Zero Baritone / Zero `/kill`:** 100% Horizon-Native socket control. In cheat/training mode (`cheat_locate=true`), `/locate` and passive-animal `/summon` are allowed; never use `/kill`.
- **Zero panics & zero generic emojis:** Never use `.unwrap()` or `.expect()` outside `#[cfg(test)]`. Never put generic decorative emojis in code, logs, UI, commits, or docs.
- **Clean-room MIT Rust:** Keep modules concise and mockable via `HorizonClient` (`MockClient`) so every fix is unit-testable offline.

---

## 2. Verified Horizon Socket Invariants

- **Transport:** Persistent Unix socket (`/run/user/1000/horizon-control.sock` by default when present, or `HORIZON_SOCKET` override). Always pass float tile centers `(x + 0.5, y, z + 0.5)` to `goto` (integer NW corners fail).
- **20 Hz Raw Input:** Prefer `InputController` (`key <k> down|up`, `mouse <m> down|up`, `look <yaw> <pitch>`) for diagonal movement, sprint-jumping, and 50 ms reflex preemption.
- **Crafting Safety:** Always verify `slot 200` matches the exact expected item before shift-clicking; abort and clear `201..=209` on any lag mismatch.
- **Slot IDs:** Hotbar `0..=8`, main `9..=35`, crafting grid `100..=108` (`100..=103` in 2x2), craft output `200`, furnace `300` (in) / `301` (fuel) / `302` (out), armor `500..=503`, offhand `504`.
- **Hotbar cluster (`organize_and_pin`):** `0` Sword, `1` Pickaxe, `2` Axe, `3` Shovel, `4` Bow/Flint & Steel/Pearl, `5` Blocks, `6` Torch/Flex swap slot, `7` Water Bucket, `8` Food, Offhand Shield.
- **Entities & Items:** `kind == "item"` entities carry their stripped item name in `mob_type`. `mouse right down/up` controls shield; `key <k> down/up` supports concurrent movement while breaking.
- **Permanent Fullbright:** `DragonTest_WS2/datapacks/fullbright` applies particle-free infinite Night Vision every tick across Overworld, Nether, and End.

---

## 3. Autonomous "Train AI" Loop (Default Whenever Asked to Train)

When asked to **train the AI** in this repo, automatically run the continuous autonomous monitor-and-iterate loop on WS2 until **Stage 09 Victory (Ender Dragon defeated)**:

### Per-Stage Time Budgets (SLAs)
| Stage | Label | SLA |
| :--- | :--- | :--- |
| 00 | `00_get_wood` | `<= 2 min` |
| 01 | `01_stone_bootstrap` | `<= 3 min` |
| 02 | `02_food_coal_bed` | `<= 4 min` |
| 03 | `03_iron_age` | `<= 5 min` |
| 04 | `04_diamonds_and_obsidian` | `<= 12 min` |
| 05 | `05_nether_portal` | `<= 3 min` |
| 06 | `06_nether_fortress_and_blazes` | `<= 10 min` |
| 07 | `07_ender_pearls_and_eyes` | `<= 8 min` |
| 08 | `08_stronghold_and_end_portal` | `<= 6 min` |
| 09 | `09_end_crystals_and_dragon` | `<= 8 min` |

### Strict Loop Rules
1. **Monitor every 60–90s** (schedule a `75s` one-shot timer; never shell-sleep) using the token-light digest:
   ```bash
   HORIZON_SOCKET=/run/user/1000/horizon-ws2.sock ~/.local/bin/minebrain status && ./scripts/ws2_digest.sh
   ```
2. **Immediate root-cause trigger** on ANY of:
   - Stage exceeds its SLA above.
   - Position stays within a 4-block radius or oscillates for `> 30s` with no inventory/craft/combat progress.
   - Any unexpected death, HP drop loop, repeated `break_fail`/`craft_fail`/`place_fail`, or stuck screen.
3. **Root-cause fix & anti-regression gate (never loop old bugs):**
   - Inspect live socket state/blocks/entities + `~/.local/state/horizon-mine/datasets/ws2_trace.jsonl` + `ws2_runner.log` + the exact Rust code driving the action.
   - Fix the underlying logic gap cleanly (no band-aid sleeps or blind retries).
   - Add a `#[cfg(test)]` regression unit test whenever fixing a behavioral bug so future edits cannot re-introduce it.
   - Verify full gate before deploying:
     ```bash
     cargo fmt --all && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace && cargo build -p mb-cli
     ```
4. **Commit, push, and atomic live hot-swap onto WS2:**
   ```bash
   git -c user.name="ractopen" -c user.email="197402134+ractopen@users.noreply.github.com" commit -m "<msg>"
   cp target/debug/minebrain ~/.local/bin/minebrain.new && mv ~/.local/bin/minebrain.new ~/.local/bin/minebrain
   git rev-parse --short HEAD > /tmp/mb-ci/.sha && pkill -x minebrain || true
   git push origin main
   ```
   Confirm on the next tick that the stall/bug actually broke out, keep routine watcher updates to 2–3 lines, and keep iterating until Stage 09 Victory.
