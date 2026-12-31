// Commands (what the UI asks for), edits (what happened) and undo history.

use egui::Pos2;

use crate::node::{NodeKey, NodeKind, Wire};

/// A requested change. Run it with `GraphDocument::execute`.
#[derive(Clone, Debug)]
pub enum Command {
    AddNode(PlacedNode),
    RemoveNode(NodeKey),
    /// Connects two ports, replacing any wire already on the input.
    Connect(Wire),
    Disconnect(Wire),
    /// Changes the settings of a node; its kind has to stay the same.
    Configure {
        key: NodeKey,
        kind: NodeKind,
    },
}

/// Everything needed to put a node back exactly as it was.
#[derive(Clone, Debug)]
pub struct PlacedNode {
    pub key: NodeKey,
    pub kind: NodeKind,
    pub pos: Pos2,
    pub open: bool,
}

/// A validated, reversible graph change.
#[derive(Clone, Debug)]
pub enum Edit {
    Insert(PlacedNode),
    Remove(PlacedNode),
    Connect(Wire),
    Disconnect(Wire),
    Configure {
        key: NodeKey,
        old: NodeKind,
        new: NodeKind,
    },
    Move {
        key: NodeKey,
        old: Pos2,
        new: Pos2,
    },
}

impl Edit {
    fn inverse(self) -> Edit {
        match self {
            Edit::Insert(node) => Edit::Remove(node),
            Edit::Remove(node) => Edit::Insert(node),
            Edit::Connect(wire) => Edit::Disconnect(wire),
            Edit::Disconnect(wire) => Edit::Connect(wire),
            Edit::Configure { key, old, new } => Edit::Configure {
                key,
                old: new,
                new: old,
            },
            Edit::Move { key, old, new } => Edit::Move {
                key,
                old: new,
                new: old,
            },
        }
    }

    /// Whether `next` continues this edit (same settings or same drag).
    fn continues_with(&self, next: &Edit) -> bool {
        match (self, next) {
            (Edit::Configure { key: a, .. }, Edit::Configure { key: b, .. })
            | (Edit::Move { key: a, .. }, Edit::Move { key: b, .. }) => a == b,
            _ => false,
        }
    }

    fn absorb(&mut self, next: Edit) {
        match (self, next) {
            (Edit::Configure { new, .. }, Edit::Configure { new: latest, .. }) => *new = latest,
            (Edit::Move { new, .. }, Edit::Move { new: latest, .. }) => *new = latest,
            _ => {}
        }
    }

    fn is_noop(&self) -> bool {
        match self {
            Edit::Configure { old, new, .. } => old == new,
            Edit::Move { old, new, .. } => old == new,
            _ => false,
        }
    }
}

/// One undo step.
type Step = Vec<Edit>;

#[derive(Default)]
pub struct History {
    undo_stack: Vec<Step>,
    redo_stack: Vec<Step>,
    /// Whether the last step may still absorb continuing edits.
    open: bool,
}

impl History {
    /// Records edits that were already applied, as one undo step.
    pub fn record(&mut self, step: Step) {
        if step.is_empty() {
            return;
        }
        self.redo_stack.clear();
        if self.open {
            if let Some(last) = self.undo_stack.last_mut() {
                let continues = last.len() == step.len()
                    && last.iter().zip(&step).all(|(a, b)| a.continues_with(b));
                if continues {
                    last.iter_mut().zip(step).for_each(|(a, b)| a.absorb(b));
                    if last.iter().all(Edit::is_noop) {
                        self.undo_stack.pop();
                        self.open = false;
                    }
                    return;
                }
            }
        }
        self.undo_stack.push(step);
        self.open = true;
    }

    /// Ends the current step, so the next edit starts a new one.
    pub fn seal(&mut self) {
        self.open = false;
    }

    /// Moves the last step to the redo stack; returns the edits that revert it.
    pub fn undo(&mut self) -> Step {
        self.open = false;
        let Some(step) = self.undo_stack.pop() else {
            return Step::new();
        };
        let reverted = step.iter().rev().cloned().map(Edit::inverse).collect();
        self.redo_stack.push(step);
        reverted
    }

    /// Moves the last undone step back; returns the edits that reapply it.
    pub fn redo(&mut self) -> Step {
        self.open = false;
        let Some(step) = self.redo_stack.pop() else {
            return Step::new();
        };
        self.undo_stack.push(step.clone());
        step
    }

    pub fn can_undo(&self) -> bool {
        !self.undo_stack.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo_stack.is_empty()
    }
}
