//! Top-level `eframe::App` state and background refresh logic.

use crate::panels;
use crate::theme::{GuiTheme, load_themes_from, theme_dirs};
use eframe::egui;
use mb_ai::dragon_run::DragonPhase;
use mb_core::runlog::{default_log_path, tail_formatted};
use mb_rules::SUPPORTED_VERSIONS;
use std::path::PathBuf;
use std::time::{Duration, Instant};

/// Selectable motor/control backends supported by `minebrain`.
pub const BACKENDS: &[&str] = &["cli", "socket", "mcp", "native"];

/// Live GUI application state.
pub struct MineBrainApp {
    pub themes: Vec<GuiTheme>,
    pub theme_idx: usize,
    pub backend_idx: usize,
    pub version_idx: usize,
    pub log_path: PathBuf,
    pub incidents_only: bool,
    pub no_hacks: bool,
    pub current_phase: DragonPhase,
    pub telemetry_lines: Vec<String>,
    pub status_line: String,
    last_refresh: Instant,
}

impl MineBrainApp {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        let themes = load_themes_from(&theme_dirs());
        if let Some(first) = themes.first() {
            first.apply(&cc.egui_ctx);
        }
        let log_path = default_log_path();
        let telemetry_lines = tail_formatted(&log_path, 40);
        Self {
            themes,
            theme_idx: 0,
            backend_idx: 0,
            version_idx: 0,
            log_path,
            incidents_only: true,
            no_hacks: true,
            current_phase: DragonPhase::G0WoodAndStone,
            telemetry_lines,
            status_line: "Idle (ready to launch or inspect logs)".into(),
            last_refresh: Instant::now(),
        }
    }

    pub fn active_backend(&self) -> &'static str {
        BACKENDS.get(self.backend_idx).copied().unwrap_or("cli")
    }

    pub fn active_mc_version(&self) -> &'static str {
        SUPPORTED_VERSIONS
            .get(self.version_idx)
            .copied()
            .unwrap_or("26.3")
    }

    /// Reload recent telemetry lines from disk.
    pub fn refresh_telemetry(&mut self) {
        self.telemetry_lines = tail_formatted(&self.log_path, 40);
        self.last_refresh = Instant::now();
    }

    /// Spawn a detached `minebrain dragon-run` command with the selected flags.
    pub fn launch_dragon_run(&mut self) {
        let backend = self.active_backend();
        let version = self.active_mc_version();
        let mut cmd = std::process::Command::new("minebrain");
        cmd.args(["--backend", backend, "--mc-version", version]);
        if self.no_hacks {
            cmd.arg("--no-hacks");
        }
        cmd.arg("dragon-run");
        if self.incidents_only {
            cmd.env("MINEBRAIN_LOG_MODE", "incidents");
        }
        cmd.env("MINEBRAIN_LOG_PATH", &self.log_path);
        match cmd.spawn() {
            Ok(child) => {
                self.status_line = format!(
                    "Started minebrain dragon-run (pid={}, backend={backend}, mc={version})",
                    child.id()
                );
            }
            Err(e) => {
                self.status_line = format!("Failed to spawn minebrain: {e}");
            }
        }
    }
}

impl eframe::App for MineBrainApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        if self.last_refresh.elapsed() >= Duration::from_secs(2) {
            self.refresh_telemetry();
        }
        panels::draw_top_bar(self, ctx);
        panels::draw_phase_sidebar(self, ctx);
        panels::draw_telemetry_panel(self, ctx);
        ctx.request_repaint_after(Duration::from_secs(2));
    }
}
