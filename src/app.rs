// Application shell.
//
// Windowing and panels via eframe/egui (Emil Ernerfeldt).
// Graph rendering via egui-snarl (Zakarum).

use egui::{CentralPanel, Context, Pos2, SidePanel};
use egui_snarl::Snarl;

use crate::{
    command::History,
    eval::EvalState,
    node::{NodeInstance, NodeKind},
    viewer::{default_style, ConverterViewer},
};

pub struct SnarlApp {
    snarl: Snarl<NodeInstance>,
    history: History,
    eval: EvalState,
    viewer: ConverterViewer,
}

impl SnarlApp {
    pub fn new(_cc: &eframe::CreationContext<'_>) -> Self {
        let mut snarl = Snarl::new();

        // Seed a few useful nodes so the app is immediately usable
        let text_id = snarl.insert_node(
            Pos2::new(80.0, 120.0),
            NodeInstance::new(NodeKind::TextInput {
                value: "Hello, Snarl!".into(),
            }),
        );
        let upper_id = snarl.insert_node(
            Pos2::new(320.0, 100.0),
            NodeInstance::new(NodeKind::Uppercase),
        );
        let hash_id = snarl.insert_node(
            Pos2::new(560.0, 160.0),
            NodeInstance::new(NodeKind::Sha256),
        );
        let preview_id = snarl.insert_node(
            Pos2::new(320.0, 280.0),
            NodeInstance::new(NodeKind::TextPreview),
        );

        // Wire them
        let _ = snarl.connect(
            egui_snarl::OutPinId { node: text_id, output: 0 },
            egui_snarl::InPinId { node: upper_id, input: 0 },
        );
        let _ = snarl.connect(
            egui_snarl::OutPinId { node: upper_id, output: 0 },
            egui_snarl::InPinId { node: hash_id, input: 0 },
        );
        let _ = snarl.connect(
            egui_snarl::OutPinId { node: text_id, output: 0 },
            egui_snarl::InPinId { node: preview_id, input: 0 },
        );

        let mut eval = EvalState::default();
        eval.mark_all_dirty(&snarl);
        let _ = eval.evaluate(&snarl);

        Self {
            snarl,
            history: History::default(),
            eval,
            viewer: ConverterViewer,
        }
    }

    fn add_node(&mut self, kind: NodeKind, pos: Pos2) {
        let node = NodeInstance::new(kind);
        let id = self.snarl.insert_node(pos, node.clone());
        self.history.push(crate::command::Command::AddNode {
            id,
            node,
            pos,
        });
        self.eval.mark_dirty(id);
    }
}

impl eframe::App for SnarlApp {
    fn update(&mut self, ctx: &Context, _frame: &mut eframe::Frame) {
        // Keyboard undo/redo
        if ctx.input(|i| i.key_pressed(egui::Key::Z) && i.modifiers.command) {
            self.history.undo(&mut self.snarl);
            self.eval.mark_all_dirty(&self.snarl);
        }
        if ctx.input(|i| i.key_pressed(egui::Key::Y) && i.modifiers.command)
            || ctx.input(|i| i.key_pressed(egui::Key::Z) && i.modifiers.command && i.modifiers.shift)
        {
            self.history.redo(&mut self.snarl);
            self.eval.mark_all_dirty(&self.snarl);
        }

        SidePanel::left("library").show(ctx, |ui| {
            ui.heading("Nodes");
            ui.separator();
            let kinds = [
                ("Text Input", NodeKind::TextInput { value: String::new() }),
                ("Uppercase", NodeKind::Uppercase),
                ("Lowercase", NodeKind::Lowercase),
                ("Base64 Encode", NodeKind::Base64Encode),
                ("Base64 Decode", NodeKind::Base64Decode),
                ("SHA-256", NodeKind::Sha256),
                ("Text Preview", NodeKind::TextPreview),
            ];
            for (label, kind) in kinds {
                if ui.button(label).clicked() {
                    self.add_node(kind, Pos2::new(200.0, 200.0));
                }
            }
            ui.separator();
            ui.label("Drag wires between ports.");
            ui.label("Ctrl/Cmd+Z undo, Ctrl/Cmd+Y redo.");

            ui.separator();
            ui.heading("Cache");
            for (id, val) in &self.eval.cache {
                ui.monospace(format!("{:?}: {:?}", id, val));
            }
        });

        CentralPanel::default().show(ctx, |ui| {
            let style = default_style();
            self.snarl.show(&mut self.viewer, &style, "snarl", ui);
        });

        // Re-evaluate after any UI mutation
        let _ = self.eval.evaluate(&self.snarl);
    }
}
