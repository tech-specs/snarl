// Command pattern for undo/redo.
//
// Graph mutations go through egui-snarl's API (Zakarum).

use crate::node::NodeInstance;
use egui_snarl::{InPinId, NodeId, OutPinId, Snarl};

/// Undoable graph mutations.
#[derive(Clone, Debug)]
pub enum Command {
    AddNode {
        id: NodeId,
        node: NodeInstance,
        pos: egui::Pos2,
    },
    RemoveNode {
        id: NodeId,
        node: NodeInstance,
        pos: egui::Pos2,
    },
    Connect {
        from: OutPinId,
        to: InPinId,
    },
    Disconnect {
        from: OutPinId,
        to: InPinId,
    },
    SetText {
        id: NodeId,
        old: String,
        new: String,
    },
}

impl Command {
    pub fn apply(&self, snarl: &mut Snarl<NodeInstance>) {
        match self {
            Command::AddNode { id, node, pos } => {
                // Note: Snarl assigns IDs; we re-insert and ignore stored id for simplicity
                let _ = (id, pos);
                let _new_id = snarl.insert_node(*pos, node.clone());
            }
            Command::RemoveNode { id, .. } => {
                snarl.remove_node(*id);
            }
            Command::Connect { from, to } => {
                let _ = snarl.connect(*from, *to);
            }
            Command::Disconnect { from, to } => {
                snarl.disconnect(*from, *to);
            }
            Command::SetText { id, new, .. } => {
                if let Some(node) = snarl.get_node_mut(*id) {
                    if let crate::node::NodeKind::TextInput { value } = &mut node.kind {
                        *value = new.clone();
                    }
                }
            }
        }
    }

    pub fn apply_inverse(&self, snarl: &mut Snarl<NodeInstance>) {
        match self {
            Command::AddNode { id, .. } => {
                snarl.remove_node(*id);
            }
            Command::RemoveNode { node, pos, .. } => {
                let _ = snarl.insert_node(*pos, node.clone());
            }
            Command::Connect { from, to } => {
                snarl.disconnect(*from, *to);
            }
            Command::Disconnect { from, to } => {
                let _ = snarl.connect(*from, *to);
            }
            Command::SetText { id, old, .. } => {
                if let Some(node) = snarl.get_node_mut(*id) {
                    if let crate::node::NodeKind::TextInput { value } = &mut node.kind {
                        *value = old.clone();
                    }
                }
            }
        }
    }
}

#[derive(Default)]
pub struct History {
    undo_stack: Vec<Command>,
    redo_stack: Vec<Command>,
}

impl History {
    pub fn push(&mut self, cmd: Command) {
        self.undo_stack.push(cmd);
        self.redo_stack.clear();
    }

    pub fn undo(&mut self, snarl: &mut Snarl<NodeInstance>) {
        if let Some(cmd) = self.undo_stack.pop() {
            cmd.apply_inverse(snarl);
            self.redo_stack.push(cmd);
        }
    }

    pub fn redo(&mut self, snarl: &mut Snarl<NodeInstance>) {
        if let Some(cmd) = self.redo_stack.pop() {
            cmd.apply(snarl);
            self.undo_stack.push(cmd);
        }
    }

    pub fn can_undo(&self) -> bool {
        !self.undo_stack.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo_stack.is_empty()
    }
}
