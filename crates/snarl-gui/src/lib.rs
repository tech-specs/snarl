// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: 2026 tech-specs
//
// Built on egui / eframe by Emil Ernerfeldt and egui-snarl by Zakarum.
// See ATTRIBUTION.md and NOTICE for full credit.

mod app;
mod body;
mod viewer;

pub use app::SnarlApp;

/// Opens the native window. AccessKit is enabled by eframe 0.38 by default.
pub fn run() -> eframe::Result {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([1200.0, 800.0])
            .with_title("Snarl")
            .with_drag_and_drop(true),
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
