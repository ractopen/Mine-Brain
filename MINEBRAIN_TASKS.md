Mine-Brain Pure-Rust Rewrite & MIT Relicensing — Resumable AI Task Pack
How to use with a small AI prompt quota: Drop this file into the root of ractopen/Mine-Brain alongside a PROGRESS.md file. In every new AI session (or after your usage resets), paste ONLY this 1-line prompt:
Read MINEBRAIN_TASKS.md and PROGRESS.md. Execute ONLY the next unchecked TASK-XXX, run its verification command, update PROGRESS.md with status + next task ID, and stop.

Global Rules for Every AI Session (NEVER VIOLATE)
100% Clean-Room Original Rust (MIT License): NEVER copy, paste, or translate Java/Python source code from 3ndetz/unionclef or any GPL-3.0 codebase. Implement algorithms (A*, AABB physics, WindMouse math, ballistic arcs) strictly from first principles and public Minecraft mechanics so ractopen owns 100% of the code under the MIT License.
Strict File-Size Cap: Keep every .rs source file <= 350 lines. Split into focused submodules whenever a file approaches 300 lines.
Zero Panics in Production Code: Never use .unwrap() or .expect() outside #[cfg(test)].
One Task Per Prompt: Complete only one TASK-XXX per turn unless the user asks for more. Always run the task's verification command before marking it [x] in PROGRESS.md.

PROGRESS.md Starter Template (Create on First Run)
```markdown
# Mine-Brain Rewrite Progress
- Current Next Task: DONE (all 18 tasks completed)
- Completed Tasks: (none yet)
- Blockers / Notes: (none)
```


Phase 1 — License Migration (MIT) & Cargo Workspace Foundation
[x] TASK-001: Relicense Repository to MIT
Goal: Transfer Mine-Brain from PolyForm Noncommercial 1.0.0 to MIT License.
Files: LICENSE, Cargo.toml, README.md.
Actions:
Replace LICENSE with standard MIT License text (Copyright (c) 2026 ractopen).
Update Cargo.toml: replace license-file = "LICENSE" with license = "MIT".
Update README.md license badge and footer from PolyForm Noncommercial 1.0.0 to MIT.
Verify: grep -i "PolyForm" LICENSE Cargo.toml README.md returns 0 matches; cargo check passes.
[x] TASK-002: Pin Rust Toolchain & Create Cargo Workspace Root
Goal: Convert single-crate repo into a clean Cargo workspace with pinned Rust edition 2024 toolchain.
Files: rust-toolchain.toml, root Cargo.toml, empty scaffold crates/mb-core/Cargo.toml.
Actions:
Add rust-toolchain.toml (channel = "1.85.0" or "stable" with components = ["rustfmt", "clippy"]).
Configure root [workspace] with resolver = "2", shared [workspace.package] (version = "0.4.0", edition = "2024", license = "MIT"), and members list (crates/mb-core, crates/mb-rules, crates/mb-transport, crates/mb-ai, crates/mb-physics, crates/mb-pathfinder, crates/mb-cli, crates/mb-gui).
Verify: cargo metadata --no-deps succeeds cleanly.
[x] TASK-003: Add GitHub Actions CI Workflow
Goal: Catch regressions automatically on every commit/PR.
Files: .github/workflows/ci.yml.
Actions: Create CI workflow running cargo fmt --all -- --check, cargo clippy --workspace --all-targets -- -D warnings, and cargo test --workspace on Linux, macOS, and Windows.
Verify: Local cargo fmt --check && cargo clippy -- -D warnings && cargo test passes.

Phase 2 — Modular Core, Rules & Fast Persistent Transport
[x] TASK-004: Extract crates/mb-core (Types, Memory, Runlog)
Goal: Move src/core/{types.rs, memory.rs, runlog.rs} into crates/mb-core.
Constraint: Every file <= 350 lines; zero .unwrap() outside tests.
Verify: cargo test -p mb-core.
[x] TASK-005: Extract crates/mb-rules & Multi-Version Rule Packs
Goal: Create crates/mb-rules to load versioned Layer-0 JSON rules (rules/mc-26.3/ and rules/mc-1.21.11/).
Actions: Support --mc-version 26.3 | 1.21.11, validate JSON schemas on load, and add unit tests for harvest-tier laws.
Verify: cargo test -p mb-rules.
[x] TASK-006: Extract crates/mb-transport (CtlClient Trait + Persistent Socket)
Goal: Eliminate subprocess-per-tick Command::new("horizon-ctl") latency.
Files: crates/mb-transport/src/{lib.rs, trait_ctl.rs, horizon_socket.rs, horizon_cli.rs}.
Actions:
Move CtlClient trait into trait_ctl.rs.
Implement persistent localhost TCP/Unix socket client (horizon_socket.rs, NDJSON line protocol, reconnect with backoff) while keeping horizon_cli.rs as fallback.
Verify: cargo test -p mb-transport with mock loopback TCP server test (< 2 ms round-trip).
[x] TASK-007: Add Optional External MCP HTTP Client (mb-transport/src/mcp_http.rs)
Goal: Allow Mine-Brain to optionally drive any external Minecraft MCP server (such as a user-installed UnionClef JAR on 127.0.0.1:25350/mcp) over HTTP IPC with zero GPL code in this repo.
Actions:
Use ureq (blocking HTTP/1.1 keep-alive) to map CtlClient onto MCP JSON-RPC tools (getGameState, getBlocksAround, gotoXYZ, mineBlock, bridgeTo, buildBlocks).
Default strictly to 127.0.0.1:25350, require Authorization: Bearer <token>, and warn if a non-loopback host is configured.
Add guardrails for block-break confirmation (retry if block still solid) and tool-durability checks.
Verify: cargo test -p mb-transport with local mock HTTP JSON-RPC server.

Phase 3 — Modular Rust AI Brain & Retire Python Monolith
[x] TASK-008: Extract crates/mb-ai (Reflex, Utility, GOAP, HTN)
Goal: Move src/ai/{brain.rs, combat.rs, goap.rs, task_engine.rs} into crates/mb-ai, splitting any file > 350 lines (e.g., split task_engine.rs into htn_runner.rs + htn_steps.rs).
Actions: Replace blocking thread::sleep loops with interruptible tick polling so Layer-1 Reflex Arbiter preempts immediately on Creeper/skeleton threats.
Verify: cargo test -p mb-ai.
[x] TASK-009: Extract Action Modules into crates/mb-cli & crates/mb-ai
Goal: Split src/actions/{baritone.rs, craft.rs, dragon_run.rs, inventory.rs, storage.rs, tasks.rs, tools.rs} into clean < 350 line modules (note baritone.rs is 756 lines — split into path_bridge.rs, mining.rs, recovery.rs).
Actions: Build crates/mb-cli with subcommands: status, goap, dragon-plan, dragon-run, log, bench, deaths, mcp, plus --backend socket|cli|mcp.
Verify: cargo build -p mb-cli && cargo test -p mb-cli.
[x] TASK-010: Delete Python Monolith (bin/horizon-mine*) & pyproject.toml
Goal: Make the repository 100% pure Rust (zero split-brain Python/Rust duplication).
Actions:
Port any remaining test assertions from tests/test_horizon_mine.py into Rust integration tests under crates/mb-ai/tests/.
Remove bin/horizon-mine, bin/horizon-mine-gui, bin/horizon-mine-tk, pyproject.toml, and tests/test_horizon_mine.py.
Verify: cargo test --workspace passes and zero .py runtime files remain.

Phase 4 — Clean-Room Pure-Rust Physics, Pathfinder & Combat (100% Owned)
[x] TASK-011: Build crates/mb-physics — Core Tick Kinematics & AABB Collision
Goal: Original clean-room Rust implementation of Minecraft's public player physics (gravity -0.08/tick, air drag 0.98, ground friction 0.6, jump impulse 0.42, sprint speed, 0.6x1.8 player AABB).
Files: crates/mb-physics/src/{lib.rs, kinematics.rs, aabb.rs, world_grid.rs} (all <= 350 lines).
Verify: Unit tests verifying jump apex height (~1.252 blocks), sprint-jump horizontal distance (~4 blocks), and step-up/collision resolution.
[x] TASK-012: Build crates/mb-pathfinder — Clean-Room 3D A* Core (Walk, Jump, Step, Hazards)
Goal: Fast binary-heap A* over mb-physics supporting walking, 1-block step-up, 1-3 block jumps, lava/void avoidance, and fall-damage cost weighting.
Files: crates/mb-pathfinder/src/{lib.rs, astar.rs, moves.rs, costs.rs}.
Verify: Benchmark test solving a 64-block 3D obstacle grid in < 10 ms.
[x] TASK-013: Extend mb-pathfinder — Mining, Pillaring & Bridging Moves
Goal: Add block-break cost (tool-tier aware via mb-rules), vertical pillaring, and edge bridging moves to A* node expansion.
Verify: Unit tests for tunnel mining, vertical pillar-up, and 10-block chasm bridge plans.
[x] TASK-014: Build Clean-Room Combat & Aim Module (mb-ai/src/aim_windmouse.rs & mlg.rs)
Goal: Original Rust implementation of WindMouse-style smooth camera curves (gravity + wind damping math), bow/ender-pearl ballistic pitch solver, and water-bucket/pearl fall-clutch timing.
Verify: Unit tests verifying smooth monotonic yaw/pitch convergence and ballistic hit accuracy within 0.5 blocks.
[x] TASK-015: Wire mb-pathfinder as Native Rust Motor Backend (--backend native)
Goal: Implement NativePhysicsController executing mb-pathfinder paths via low-level tick inputs over mb-transport, allowing Mine-Brain to run without Baritone or UnionClef when desired.
Verify: Integration test running simulated ticks from spawn to target XYZ with obstacle avoidance.

Phase 5 — Pure-Rust Native GUI, Docs & First Release
[x] TASK-016: Build Pure-Rust GUI (crates/mb-gui with eframe/egui)
Goal: Replace the deleted Python GTK4/Tkinter GUIs with a fast, cross-platform native Rust GUI (minebrain-gui) supporting live telemetry, phase viewer (G0..G11), backend selector, and JSON themes (themes/).
Files: crates/mb-gui/src/{main.rs, app.rs, theme.rs, panels.rs} (each <= 350 lines).
Verify: cargo build --release -p mb-gui compiles cleanly on Linux/macOS/Windows.
[x] TASK-017: Fix setup.sh, setup.ps1, README.md & docs/ARCHITECTURE.md
Goal: Eliminate all broken doc paths and missing install scripts.
Actions:
Ship real cross-platform setup.sh (POSIX-safe, no GNU-only sed -i) and setup.ps1 that build cargo build --release --workspace and install minebrain + minebrain-gui.
Fix all 9 stale file paths in docs/ARCHITECTURE.md and align README.md with actual binaries and commands.
Verify: Every path and command in README.md and docs/ARCHITECTURE.md exists and runs.
[x] TASK-018: Add Release Workflow & Publish v0.4.0
Goal: Automated prebuilt binaries for Linux, macOS, and Windows on GitHub Releases.
Files: .github/workflows/release.yml, CHANGELOG.md.
Actions: Build and attach minebrain + minebrain-gui archives on tag push v*.
Verify: Tag v0.4.0 and verify all CI checks + binary uploads succeed.
