// Snarl — modular node graph editor for data transforms.
//
// Built on:
//   - egui / eframe by Emil Ernerfeldt (https://github.com/emilk/egui)
//   - egui-snarl by Zakarum (https://github.com/zakarumych/egui-snarl)
//
// See ATTRIBUTION.md and NOTICE for full credit.

mod app;
mod body;
mod can;
mod command;
mod document;
mod eval;
mod node;
mod signal;
mod storage;
mod table;
mod viewer;
mod wave;

use app::SnarlApp;

fn main() -> eframe::Result {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([1200.0, 800.0])
            .with_title("Snarl — Node Graph Converter"),
        ..Default::default()
    };

    eframe::run_native(
        "snarl",
        options,
        Box::new(|cc| {
            cc.egui_ctx.set_visuals(egui::Visuals::dark());
            Ok(Box::new(SnarlApp::new()))
        }),
    )
}
