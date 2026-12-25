//! UI panels for the Mine-Brain control panel: toolbar, G0..G11 phase viewer, and telemetry log.

use crate::app::{BACKENDS, MineBrainApp};
use eframe::egui;
use mb_ai::dragon_run::DragonPhase;
use mb_rules::SUPPORTED_VERSIONS;

/// Top toolbar: backend selector, MC version selector, theme picker, and action buttons.
pub fn draw_top_bar(app: &mut MineBrainApp, ctx: &egui::Context) {
    egui::TopBottomPanel::top("top_bar").show(ctx, |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.strong("Mine-Brain");
            ui.separator();

            egui::ComboBox::from_label("Backend")
                .selected_text(app.active_backend())
                .show_ui(ui, |ui| {
                    for (i, &b) in BACKENDS.iter().enumerate() {
                        ui.selectable_value(&mut app.backend_idx, i, b);
                    }
                });

            egui::ComboBox::from_label("MC")
                .selected_text(app.active_mc_version())
                .show_ui(ui, |ui| {
                    for (i, &v) in SUPPORTED_VERSIONS.iter().enumerate() {
                        ui.selectable_value(&mut app.version_idx, i, v);
                    }
                });

            let cur_theme = app
                .themes
                .get(app.theme_idx)
                .map(|t| t.name.as_str())
                .unwrap_or("Default")
                .to_string();
            let mut changed_theme = false;
            egui::ComboBox::from_label("Theme")
                .selected_text(cur_theme)
                .show_ui(ui, |ui| {
                    for (i, t) in app.themes.iter().enumerate() {
                        if ui
                            .selectable_value(&mut app.theme_idx, i, &t.name)
                            .changed()
                        {
                            changed_theme = true;
                        }
                    }
                });
            if changed_theme && let Some(theme) = app.themes.get(app.theme_idx) {
                theme.apply(ctx);
            }

            ui.checkbox(&mut app.incidents_only, "Incidents only");
            ui.checkbox(&mut app.no_hacks, "No hacks");

            if ui.button("Run Dragon").clicked() {
                app.launch_dragon_run();
            }
            if ui.button("Refresh").clicked() {
                app.refresh_telemetry();
            }
        });
        ui.small(&app.status_line);
    });
}

/// Left sidebar listing all Dragon Run phases (`G0` through `G11`).
pub fn draw_phase_sidebar(app: &mut MineBrainApp, ctx: &egui::Context) {
    egui::SidePanel::left("phases")
        .resizable(true)
        .default_width(270.0)
        .show(ctx, |ui| {
            ui.heading("Dragon Run Phases (G0..G11)");
            ui.separator();
            egui::ScrollArea::vertical().show(ui, |ui| {
                for &phase in DragonPhase::ALL {
                    let marker = if phase < app.current_phase {
                        "[DONE]"
                    } else if phase == app.current_phase {
                        "[NEXT]"
                    } else {
                        "[TODO]"
                    };
                    let label = format!("{marker} {}: {}", phase.code(), phase.title());
                    if ui
                        .selectable_label(phase == app.current_phase, label)
                        .clicked()
                    {
                        app.current_phase = phase;
                    }
                }
            });
        });
}

/// Main panel showing live telemetry / incident log lines.
pub fn draw_telemetry_panel(app: &mut MineBrainApp, ctx: &egui::Context) {
    egui::CentralPanel::default().show(ctx, |ui| {
        ui.horizontal(|ui| {
            ui.heading("Live Telemetry");
            ui.small(format!("({})", app.log_path.display()));
        });
        ui.separator();
        egui::ScrollArea::vertical()
            .stick_to_bottom(true)
            .show(ui, |ui| {
                if app.telemetry_lines.is_empty() {
                    ui.label("No telemetry events recorded yet.");
                } else {
                    for line in &app.telemetry_lines {
                        ui.monospace(line);
                    }
                }
            });
    });
}
