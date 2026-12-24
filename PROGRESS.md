# Mine-Brain Rewrite Progress
- Current Next Task: TASK-007
- Completed Tasks: TASK-001 (MIT), TASK-002 (workspace scaffold), TASK-003 (CI workflow; codebase made fmt/clippy clean); TASK-004 (mb-core extracted); TASK-005 (mb-rules, --mc-version); TASK-006 (mb-transport + socket)
- Blockers / Notes: Planning documents are in docs/planning/. Clippy `type_complexity` / `too_many_arguments` are locally allowed in legacy code and should be revisited when modules move into crates.
- rules/mc-1.21.11 is currently a copy of mc-26.3 with mc_version changed; item IDs, harvest tiers and recipes still need verification against 1.21.11. GOAP planning now lives behind the GoapPlanner trait in src/ai/goap.rs.
- The NDJSON socket protocol (request {id,args}, response {id,...payload|error}) is defined by Mine-Brain; a matching Horizon-side endpoint must exist for HORIZON_CTL_SOCKET to be useful, otherwise calls fall back to horizon-ctl.
