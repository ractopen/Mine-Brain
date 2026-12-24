# Mine-Brain Rewrite Progress
- Current Next Task: TASK-011
- Completed Tasks: TASK-001 (MIT), TASK-002 (workspace scaffold), TASK-003 (CI workflow; codebase made fmt/clippy clean); TASK-004 (mb-core extracted); TASK-005 (mb-rules, --mc-version); TASK-006 (mb-transport + socket); TASK-007 (MCP HTTP client); TASK-008 (mb-ai extracted, tick polling); TASK-009 (mb-cli, action modules split); TASK-010 (Python removed)
- Blockers / Notes: Planning documents are in docs/planning/. Clippy `type_complexity` / `too_many_arguments` are locally allowed in legacy code and should be revisited when modules move into crates.
- rules/mc-1.21.11 is currently a copy of mc-26.3 with mc_version changed; item IDs, harvest tiers and recipes still need verification against 1.21.11. GOAP planning now lives behind the GoapPlanner trait in src/ai/goap.rs.
- The NDJSON socket protocol (request {id,args}, response {id,...payload|error}) is defined by Mine-Brain; a matching Horizon-side endpoint must exist for HORIZON_CTL_SOCKET to be useful, otherwise calls fall back to horizon-ctl.
- MCP tool response shapes are interpreted leniently and not yet verified against a live server; wiring into the CLI (--backend mcp) is TASK-009. Firewall any MCP server port to 127.0.0.1.
- mb-ai currently holds both src/ai and src/actions because they depend on each other; action files over 350 lines (baritone, craft, dragon_run, tasks, storage, tools) are split in TASK-009. Sleeps remaining under actions/ are handled there.
- Scope is now Linux only (CI runs on ubuntu-latest; no macOS/Windows scripts or release artifacts).
- install.sh, horizon-mine.desktop, README and AGENTS.md still mention removed Python entry points; fixed in TASK-017.
