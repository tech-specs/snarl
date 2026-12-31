// Application shell.
//
// Windowing and panels via eframe/egui (Emil Ernerfeldt).
// Graph rendering via egui-snarl (Zakarum).

use std::path::PathBuf;

use egui::{CentralPanel, Id, Key, KeyboardShortcut, Modifiers, Panel, Pos2, TextEdit, Ui};
use egui_snarl::ui::SnarlStyle;

use crate::{
    body::FileAction,
    command::{Command, PlacedNode},
    document::GraphDocument,
    node::{NodeKey, NodeKind, Value, Wire},
    storage,
    viewer::ConverterViewer,
};

const UNDO: KeyboardShortcut = KeyboardShortcut::new(Modifiers::COMMAND, Key::Z);
const REDO: KeyboardShortcut = KeyboardShortcut::new(Modifiers::COMMAND, Key::Y);
const REDO_ALT: KeyboardShortcut =
    KeyboardShortcut::new(Modifiers::COMMAND.plus(Modifiers::SHIFT), Key::Z);

/// A pause in typing longer than this starts a new undo step.
const TYPING_PAUSE_SECONDS: f64 = 1.0;

/// Shown after a cancelled dialog, and where the system has none to show.
const NO_FILE_CHOSEN: &str = "No file was chosen.";

pub struct SnarlApp {
    document: GraphDocument,
    path: String,
    /// The file this session loaded or saved; saving to it needs no confirmation.
    current_file: Option<PathBuf>,
    /// An existing file that a second click on Save will overwrite.
    confirm_overwrite: Option<PathBuf>,
    status: String,
    last_typed: f64,
}

impl SnarlApp {
    pub fn new() -> Self {
        Self {
            document: example_graph(),
            path: "graph.ron".to_owned(),
            current_file: None,
            confirm_overwrite: None,
            status: String::new(),
            last_typed: 0.0,
        }
    }

    fn handle_shortcuts(&mut self, ui: &Ui) {
        let path_focused = ui.memory(|m| m.has_focus(path_field_id()));
        if path_focused {
            return; // the path field has its own undo
        }
        // Redo first: egui lets Ctrl+Shift+Z match Ctrl+Z as well.
        // Consuming the keys keeps focused text fields from undoing too.
        let (redo, undo) = ui.input_mut(|i| {
            let redo = i.consume_shortcut(&REDO_ALT) | i.consume_shortcut(&REDO);
            (redo, i.consume_shortcut(&UNDO))
        });
        if redo {
            self.document.redo();
        } else if undo {
            self.document.undo();
        }
    }

    fn library_panel(&mut self, ui: &mut Ui) {
        ui.heading("Nodes");
        ui.separator();
        for (group, kinds) in NodeKind::library() {
            ui.label(group);
            for kind in kinds {
                if ui.button(kind.title()).clicked() {
                    let node = PlacedNode {
                        key: self.document.new_key(),
                        kind,
                        pos: Pos2::new(200.0, 200.0),
                        open: true,
                    };
                    self.run(Command::AddNode(node));
                }
            }
        }

        ui.separator();
        ui.horizontal(|ui| {
            let undo = egui::Button::new("Undo");
            if ui.add_enabled(self.document.can_undo(), undo).clicked() {
                self.document.undo();
            }
            let redo = egui::Button::new("Redo");
            if ui.add_enabled(self.document.can_redo(), redo).clicked() {
                self.document.redo();
            }
        });
        ui.label("Drag wires between ports.");
        ui.label("Right-click a node to remove it.");
        ui.label("Ctrl/Cmd+Z undo, Ctrl/Cmd+Y redo.");

        ui.separator();
        ui.heading("File");
        ui.add(
            TextEdit::singleline(&mut self.path)
                .id(path_field_id())
                .hint_text("path to graph.ron"),
        );
        ui.horizontal(|ui| {
            if ui.button("Save").clicked() {
                self.save();
            }
            if ui.button("Load").clicked() {
                self.load();
            }
        });
        if !self.status.is_empty() {
            ui.separator();
            ui.label(&self.status);
        }
    }

    fn run(&mut self, command: Command) {
        self.status = match self.document.execute(command) {
            Ok(()) => String::new(),
            Err(error) => error.to_string(),
        };
    }

    fn save(&mut self) {
        let path = PathBuf::from(self.path.trim());
        let confirmed = self.confirm_overwrite.take().as_ref() == Some(&path)
            || self.current_file.as_ref() == Some(&path);
        if path.exists() && !confirmed {
            self.status = format!(
                "{} already exists. Click Save again to overwrite it.",
                path.display()
            );
            self.confirm_overwrite = Some(path);
            return;
        }
        self.status = match storage::save(&self.document, &path) {
            Ok(()) => {
                let status = format!("Saved {}", path.display());
                self.current_file = Some(path);
                status
            }
            Err(error) => format!("Could not save: {error}"),
        };
    }

    fn load(&mut self) {
        let path = PathBuf::from(self.path.trim());
        self.confirm_overwrite = None;
        self.status = match storage::load(&path) {
            Ok(loaded) => {
                self.document.replace_with(&loaded);
                let status = format!("Loaded {} (undo to go back)", path.display());
                self.current_file = Some(path);
                status
            }
            Err(error) => format!("Could not load: {error}"),
        };
    }

    fn graph_panel(&mut self, ui: &mut Ui) {
        let mut typed = false;
        // Not during a drag, including its last frame: that has to stay one step.
        let (now, dragging) =
            ui.input(|i| (i.time, i.pointer.any_down() || i.pointer.any_released()));
        if !dragging && now - self.last_typed > TYPING_PAUSE_SECONDS {
            self.document.seal_history();
        }
        let mut acted = false;
        let mut files = Vec::new();
        let errors = self.document.show(|snarl, results, commands| {
            let mut viewer = ConverterViewer {
                results,
                commands,
                files: &mut files,
            };
            snarl.show(&mut viewer, &SnarlStyle::new(), "snarl", ui);
            acted = !commands.is_empty();
            typed = commands
                .iter()
                .any(|c| matches!(c, Command::Configure { .. }));
        });
        if typed {
            self.last_typed = now;
        }
        if acted {
            self.status = errors
                .iter()
                .map(ToString::to_string)
                .collect::<Vec<_>>()
                .join("\n");
        }
        // A finished drag is a finished undo step.
        if ui.input(|i| i.pointer.any_released()) {
            self.document.seal_history();
        }
        for (key, action) in files {
            self.run_file_action(key, action);
        }
    }

    /// Opens a file dialog where needed. This blocks until it is closed.
    fn run_file_action(&mut self, key: NodeKey, action: FileAction) {
        match action {
            FileAction::Choose | FileAction::ChooseSecond => self.choose_file(key, action),
            FileAction::Reload => self.document.reload(key),
            FileAction::ExportCsv => self.export_csv(key),
        }
    }

    fn choose_file(&mut self, key: NodeKey, action: FileAction) {
        let Ok(mut kind) = self.document.kind(key).cloned() else {
            return;
        };
        let (name, extensions, path): (_, &[&str], _) = match &mut kind {
            NodeKind::CanLog { path } => ("CAN logs", &["log", "asc", "txt"], path),
            NodeKind::DbcFile { path } => ("DBC files", &["dbc"], path),
            NodeKind::WaveformFile { capture } => {
                let path = match action {
                    FileAction::ChooseSecond => &mut capture.second_path,
                    _ => &mut capture.path,
                };
                ("Oscilloscope captures", &["csv", "txt"], path)
            }
            _ => return,
        };
        let picked = rfd::FileDialog::new()
            .add_filter(name, extensions)
            .add_filter("All files", &["*"])
            .pick_file();
        let Some(picked) = picked else {
            self.status = NO_FILE_CHOSEN.to_owned();
            return;
        };
        *path = picked;
        self.run(Command::Configure { key, kind });
        self.document.seal_history();
    }

    fn export_csv(&mut self, key: NodeKey) {
        let Some(csv) = self.document.value(key).and_then(Value::to_csv) else {
            return;
        };
        // The dialog asks before it lets an existing file be chosen.
        let picked = rfd::FileDialog::new()
            .add_filter("CSV", &["csv"])
            .set_file_name("export.csv")
            .save_file();
        let Some(path) = picked else {
            self.status = NO_FILE_CHOSEN.to_owned();
            return;
        };
        self.status = match storage::write_atomic(&path, csv.as_bytes()) {
            Ok(()) => format!("Exported {}", path.display()),
            Err(error) => format!("Could not export: {error}"),
        };
    }
}

impl eframe::App for SnarlApp {
    fn ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        self.handle_shortcuts(ui);
        Panel::left("library").show(ui, |ui| self.library_panel(ui));
        CentralPanel::default().show(ui, |ui| self.graph_panel(ui));
        if self.document.evaluate() {
            // Results were drawn before they were recomputed.
            ui.ctx().request_repaint();
        }
    }
}

fn path_field_id() -> Id {
    Id::unique("graph_path")
}

/// A small wired graph, so the app is immediately usable.
fn example_graph() -> GraphDocument {
    let [text, upper, hash, preview] = [0, 1, 2, 3].map(NodeKey);
    let add = |key, kind, x, y| {
        Command::AddNode(PlacedNode {
            key,
            kind,
            pos: Pos2::new(x, y),
            open: true,
        })
    };
    let connect = |from, to| {
        Command::Connect(Wire {
            from,
            output: 0,
            to,
            input: 0,
        })
    };
    let value = "Hello, Snarl!".to_owned();
    let mut document = GraphDocument::default();
    let errors = document.execute_all([
        add(text, NodeKind::TextInput { value }, 0.0, 120.0),
        add(upper, NodeKind::Uppercase, 340.0, 60.0),
        add(hash, NodeKind::Sha256, 560.0, 160.0),
        add(preview, NodeKind::Preview, 340.0, 280.0),
        connect(text, upper),
        connect(upper, hash),
        connect(text, preview),
    ]);
    debug_assert!(errors.is_empty(), "{errors:?}");
    document.evaluate();
    document.clear_history();
    document
}

#[cfg(test)]
mod tests {
    #[test]
    fn demos_evaluate_without_errors() {
        for path in [
            "examples/can-demo/demo.ron",
            "examples/waveform-demo/demo.ron",
        ] {
            let mut document = crate::storage::load(path.as_ref()).unwrap();
            document.evaluate();
            for node in document.nodes() {
                assert!(document.value(node.key).is_some(), "{:?}", node.kind);
            }
        }
    }

    #[test]
    fn example_graph_is_valid() {
        let document = super::example_graph();
        assert_eq!((document.nodes().len(), document.wires().len()), (4, 3));
        assert!(!document.can_undo());
    }
}
