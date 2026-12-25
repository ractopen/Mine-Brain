//! Entrypoint for the `minebrain-gui` desktop control panel.

use mb_gui::app::MineBrainApp;

fn main() {
    let opts = eframe::NativeOptions {
        viewport: eframe::egui::ViewportBuilder::default()
            .with_inner_size([960.0, 620.0])
            .with_title("Mine-Brain Control Panel"),
        ..Default::default()
    };
    if let Err(e) = eframe::run_native(
        "Mine-Brain",
        opts,
        Box::new(|cc| Ok(Box::new(MineBrainApp::new(cc)))),
    ) {
        eprintln!("minebrain-gui error: {e}");
        std::process::exit(1);
    }
}
