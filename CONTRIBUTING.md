# Contributing to Mine-Brain

**Any and all help is welcome!** Whether you are a Rust developer, a Minecraft speedrunner who spots a smarter survival tactic, a Windows/macOS tester, or someone sharing a death telemetry log — every contribution makes Mine-Brain smarter, faster, and more reliable.

---

## Easiest Ways to Help (Even Without Writing Rust!)

1. **Share Survival Edge Cases & Telemetry Logs:**
   - Run `minebrain log 30` after an unexpected death, stall, or silly craft and open an Issue on [GitHub Issues](https://github.com/ractopen/Mine-Brain/issues) with the snippet.
2. **Tune JSON Rules & Workflows:**
   - Improve mob threat weights or harvest tiers in [`rules/mc-26.3/rules.json`](rules/mc-26.3/rules.json).
   - Add faster crafting/speedrun steps in [`rules/mc-26.3/goap_actions.json`](rules/mc-26.3/goap_actions.json) or [`tasks/`](tasks/).
3. **Test on Windows & macOS:**
   - Verify `minebrain.exe` + `horizon-ctl.exe` on Windows CMD/PowerShell or macOS and report any path/socket quirks.
4. **Add Features or Bugfixes in Rust:**
   - Keep code modular across `src/core/`, `src/ai/`, and `src/actions/` (see [`AGENTS.md`](AGENTS.md) and [`docs/ARCHITECTURE.md`](docs/ARCHITECTURE.md)).

---

## Branching & Pull Request Workflow

1. Fork [ractopen/Mine-Brain](https://github.com/ractopen/Mine-Brain) and branch off **`dev/mc-26.3`** (or the latest `dev/mc-<version>` branch):
   - Feature branch: `feat/<short-topic>` (e.g. `feat/nether-fortress-archway`)
   - Bugfix branch: `fix/<short-topic>` (e.g. `fix/creeper-fuse-timing`)
2. Run the verification suite before opening a PR:
   ```bash
   cargo test
   cargo build --release
   python3 -m unittest discover -s tests -v
   ```
3. Add a unit test in `src/lib.rs` for any new AI decision, rule, or bugfix.
4. Keep commits clear and concise (e.g. `feat(ai): ...`, `fix(actions): ...`, `docs: ...`) and update [`CHANGELOG.md`](CHANGELOG.md) when adding notable changes.

---

## Licensing Note

By contributing, you agree that your contributions will be licensed under the project's **[PolyForm Noncommercial License 1.0.0](LICENSE)**.
