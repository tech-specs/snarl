// The graph document: the only place where the graph is mutated.
//
// Every change is validated, applied, recorded for undo and marked for
// re-evaluation here. See docs/adr/0001-graph-document.md.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::fmt;
use std::mem::discriminant;

use egui::Pos2;
use egui_snarl::{InPinId, NodeId, OutPinId, Snarl};

use crate::command::{Command, Edit, History, PlacedNode};
use crate::eval::{EvalError, Evaluator, Results};
use crate::node::{NodeInstance, NodeKey, NodeKind, PortType, Value, Wire};

#[derive(Clone, Debug, PartialEq)]
pub enum CommandError {
    UnknownNode(NodeKey),
    DuplicateNode(NodeKey),
    UnknownPort,
    TypeMismatch { from: PortType, to: PortType },
    WouldCreateCycle,
    KindChanged,
}

impl fmt::Display for CommandError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            CommandError::UnknownNode(key) => write!(f, "node {} does not exist", key.0),
            CommandError::DuplicateNode(key) => write!(f, "node {} already exists", key.0),
            CommandError::UnknownPort => f.write_str("port does not exist"),
            CommandError::TypeMismatch { from, to } => {
                let (from, to) = (from.label(), to.label());
                write!(f, "cannot connect {from} output to {to} input")
            }
            CommandError::WouldCreateCycle => f.write_str("connection would create a cycle"),
            CommandError::KindChanged => f.write_str("a node cannot change its kind"),
        }
    }
}

impl std::error::Error for CommandError {}

#[derive(Default)]
pub struct GraphDocument {
    snarl: Snarl<NodeInstance>,
    ids: HashMap<NodeKey, NodeId>,
    next_key: u64,
    history: History,
    /// Wires the widget detached at the start of a drag that is still going on.
    /// Recorded once the drag ends, together with what it led to.
    detached: Vec<Wire>,
    evaluator: Evaluator,
}

impl GraphDocument {
    /// Reserves a key for a `Command::AddNode`.
    pub fn new_key(&mut self) -> NodeKey {
        let key = NodeKey(self.next_key);
        self.next_key = self.next_key.saturating_add(1);
        key
    }

    pub fn execute(&mut self, command: Command) -> Result<(), CommandError> {
        match self.execute_all([command]).pop() {
            Some(error) => Err(error),
            None => Ok(()),
        }
    }

    /// Runs commands in order as one undo step. A rejected command changes
    /// nothing and does not stop the others.
    pub fn execute_all(
        &mut self,
        commands: impl IntoIterator<Item = Command>,
    ) -> Vec<CommandError> {
        self.finish_detach();
        self.run(commands, &[])
    }

    /// Runs commands as one step. `detached` are wires a drag just took off:
    /// they belong to this step, and a rejected connection puts its wire back.
    fn run(
        &mut self,
        commands: impl IntoIterator<Item = Command>,
        detached: &[Wire],
    ) -> Vec<CommandError> {
        let mut step: Vec<Edit> = detached.iter().copied().map(Edit::Disconnect).collect();
        let mut errors = Vec::new();
        for command in commands {
            let wanted = match &command {
                Command::Connect(wire) => Some(*wire),
                _ => None,
            };
            let mut planned = self.plan(command);
            if let Err(error) = planned {
                errors.push(error);
                // Dragging moves one end of a wire, so the other end matches.
                let original = wanted.and_then(|wanted| {
                    detached.iter().find(|wire| {
                        (wire.from, wire.output) == (wanted.from, wanted.output)
                            || (wire.to, wire.input) == (wanted.to, wanted.input)
                    })
                });
                // Checked again: another wire of this drag may have moved.
                planned = match original {
                    Some(wire) => self.plan_connect(*wire),
                    None => continue,
                };
            }
            for edit in planned.unwrap_or_default() {
                self.apply(&edit);
                match edit {
                    // Back where it was: neither edit happened.
                    Edit::Connect(wire) if detached.contains(&wire) => {
                        step.retain(|e| !matches!(e, Edit::Disconnect(w) if *w == wire));
                    }
                    edit => step.push(edit),
                }
            }
        }
        self.history.record(step);
        errors
    }

    /// Records wires left detached by a drag as an undo step of their own.
    fn finish_detach(&mut self) {
        let detached = std::mem::take(&mut self.detached);
        self.history
            .record(detached.into_iter().map(Edit::Disconnect).collect());
    }

    /// Lets the graph widget draw, then takes over whatever it did.
    ///
    /// The viewer reports changes as commands, but egui-snarl also changes the
    /// graph without asking it: dragging moves nodes, and Ctrl/Cmd-dragging a
    /// pin drops its wires. Those are found by comparing before and after.
    pub fn show(
        &mut self,
        draw: impl FnOnce(&mut Snarl<NodeInstance>, &Results, &mut Vec<Command>),
    ) -> Vec<CommandError> {
        let wires_before: HashSet<Wire> = self.wires().into_iter().collect();
        let positions_before: BTreeMap<NodeKey, Pos2> = self.positions();

        let mut commands = Vec::new();
        draw(&mut self.snarl, self.evaluator.results(), &mut commands);

        let wires_after: HashSet<Wire> = self.wires().into_iter().collect();
        let mut step = Vec::new();
        for wire in wires_before.difference(&wires_after) {
            self.evaluator.mark_dirty(wire.to);
            self.detached.push(*wire);
        }
        for wire in wires_after.difference(&wires_before) {
            // Not validated yet: take it out and send it through `execute_all`.
            self.apply(&Edit::Disconnect(*wire));
            commands.push(Command::Connect(*wire));
        }
        for (key, new) in self.positions() {
            match positions_before.get(&key) {
                Some(&old) if old != new => step.push(Edit::Move { key, old, new }),
                _ => {}
            }
        }
        self.history.record(step);
        if commands.is_empty() {
            return Vec::new();
        }
        let detached = std::mem::take(&mut self.detached);
        self.run(commands, &detached)
    }

    pub fn undo(&mut self) {
        self.finish_detach();
        for edit in self.history.undo() {
            self.apply(&edit);
        }
    }

    pub fn redo(&mut self) {
        self.finish_detach();
        for edit in self.history.redo() {
            self.apply(&edit);
        }
    }

    pub fn can_undo(&self) -> bool {
        self.history.can_undo()
    }

    pub fn can_redo(&self) -> bool {
        self.history.can_redo()
    }

    /// Ends the current undo step (end of a drag, pause in typing).
    pub fn seal_history(&mut self) {
        self.finish_detach();
        self.history.seal();
    }

    pub fn clear_history(&mut self) {
        self.detached.clear();
        self.history = History::default();
    }

    /// Brings results up to date. Returns whether there was anything to do.
    pub fn evaluate(&mut self) -> bool {
        if !self.evaluator.is_dirty() {
            return false;
        }
        let wires = self.wires();
        let nodes = self.snarl.nodes().map(|n| (n.key, &n.kind)).collect();
        self.evaluator.evaluate(&nodes, &wires);
        true
    }

    /// Computes a node again although nothing changed, because its file might
    /// have. Not a graph change, so there is nothing to undo.
    pub fn reload(&mut self, key: NodeKey) {
        if self.ids.contains_key(&key) {
            self.evaluator.mark_dirty(key);
        }
    }

    pub fn value(&self, key: NodeKey) -> Option<&Value> {
        self.evaluator.results().get(&key)?.as_ref().ok()
    }

    /// Full evaluation result, including errors, for CLI and diagnostics.
    pub fn eval_result(&self, key: NodeKey) -> Option<&Result<Value, EvalError>> {
        self.evaluator.results().get(&key)
    }

    /// Replaces the content with `other`'s, as one undoable step.
    pub fn replace_with(&mut self, other: &GraphDocument) {
        self.finish_detach();
        let step: Vec<Edit> = self
            .wires()
            .into_iter()
            .map(Edit::Disconnect)
            .chain(self.nodes().into_iter().map(Edit::Remove))
            .chain(other.nodes().into_iter().map(Edit::Insert))
            .chain(other.wires().into_iter().map(Edit::Connect))
            .collect();
        step.iter().for_each(|edit| self.apply(edit));
        self.history.record(step);
        self.history.seal();
    }

    /// All nodes, ordered by key.
    pub fn nodes(&self) -> Vec<PlacedNode> {
        let mut nodes: Vec<_> = self.snarl.nodes_info().map(placed).collect();
        nodes.sort_by_key(|node| node.key);
        nodes
    }

    /// All wires, in a stable order.
    pub fn wires(&self) -> Vec<Wire> {
        let mut wires: Vec<_> = self
            .snarl
            .wires()
            .filter_map(|(from, to)| wire_between(&self.snarl, from, to))
            .collect();
        wires.sort();
        wires
    }

    fn positions(&self) -> BTreeMap<NodeKey, Pos2> {
        self.snarl
            .nodes_info()
            .map(|node| (node.value.key, node.pos))
            .collect()
    }

    pub fn kind(&self, key: NodeKey) -> Result<&NodeKind, CommandError> {
        self.ids
            .get(&key)
            .and_then(|id| self.snarl.get_node(*id))
            .map(|node| &node.kind)
            .ok_or(CommandError::UnknownNode(key))
    }

    fn pins(&self, wire: &Wire) -> Option<(OutPinId, InPinId)> {
        Some((
            OutPinId {
                node: *self.ids.get(&wire.from)?,
                output: wire.output,
            },
            InPinId {
                node: *self.ids.get(&wire.to)?,
                input: wire.input,
            },
        ))
    }

    /// Validates a command and works out the edits it stands for.
    fn plan(&self, command: Command) -> Result<Vec<Edit>, CommandError> {
        match command {
            Command::AddNode(node) => {
                if self.ids.contains_key(&node.key) {
                    return Err(CommandError::DuplicateNode(node.key));
                }
                Ok(vec![Edit::Insert(node)])
            }
            Command::RemoveNode(key) => {
                let node = self
                    .ids
                    .get(&key)
                    .and_then(|id| self.snarl.get_node_info(*id))
                    .map(placed)
                    .ok_or(CommandError::UnknownNode(key))?;
                // Explicit disconnects, so undo restores the wires too.
                let mut edits: Vec<_> = self
                    .wires()
                    .into_iter()
                    .filter(|wire| wire.from == key || wire.to == key)
                    .map(Edit::Disconnect)
                    .collect();
                edits.push(Edit::Remove(node));
                Ok(edits)
            }
            Command::Connect(wire) => self.plan_connect(wire),
            Command::Disconnect(wire) => Ok(if self.wires().contains(&wire) {
                vec![Edit::Disconnect(wire)]
            } else {
                vec![]
            }),
            Command::Configure { key, kind: new } => {
                let old = self.kind(key)?.clone();
                // Ports depend on the kind, so wires would no longer fit.
                if discriminant(&old) != discriminant(&new) {
                    return Err(CommandError::KindChanged);
                }
                Ok(if old == new {
                    vec![]
                } else {
                    vec![Edit::Configure { key, old, new }]
                })
            }
        }
    }

    fn plan_connect(&self, wire: Wire) -> Result<Vec<Edit>, CommandError> {
        let from = *self
            .kind(wire.from)?
            .output_types()
            .get(wire.output)
            .ok_or(CommandError::UnknownPort)?;
        let to = *self
            .kind(wire.to)?
            .input_types()
            .get(wire.input)
            .ok_or(CommandError::UnknownPort)?;
        if !to.accepts(from) {
            return Err(CommandError::TypeMismatch { from, to });
        }

        let wires = self.wires();
        if wires.contains(&wire) {
            return Ok(vec![]);
        }
        if reaches(&wires, wire.to, wire.from) {
            return Err(CommandError::WouldCreateCycle);
        }
        let mut edits: Vec<_> = wires
            .into_iter()
            .filter(|old| old.to == wire.to && old.input == wire.input)
            .map(Edit::Disconnect)
            .collect();
        edits.push(Edit::Connect(wire));
        Ok(edits)
    }

    /// Applies an edit and invalidates what it affects.
    fn apply(&mut self, edit: &Edit) {
        match edit {
            Edit::Insert(node) => {
                let instance = NodeInstance {
                    key: node.key,
                    kind: node.kind.clone(),
                };
                let id = self.snarl.insert_node(node.pos, instance);
                self.snarl.open_node(id, node.open);
                self.ids.insert(node.key, id);
                self.next_key = self.next_key.max(node.key.0.saturating_add(1));
                self.evaluator.mark_dirty(node.key);
            }
            Edit::Remove(node) => {
                if let Some(id) = self.ids.remove(&node.key) {
                    self.snarl.remove_node(id);
                }
                self.evaluator.forget(node.key);
            }
            Edit::Connect(wire) => {
                if let Some((from, to)) = self.pins(wire) {
                    self.snarl.connect(from, to);
                    self.evaluator.mark_dirty(wire.to);
                }
            }
            Edit::Disconnect(wire) => {
                if let Some((from, to)) = self.pins(wire) {
                    self.snarl.disconnect(from, to);
                    self.evaluator.mark_dirty(wire.to);
                }
            }
            Edit::Configure { key, new, .. } => {
                let node = self
                    .ids
                    .get(key)
                    .and_then(|id| self.snarl.get_node_mut(*id));
                if let Some(node) = node {
                    node.kind.clone_from(new);
                    self.evaluator.mark_dirty(*key);
                }
            }
            Edit::Move { key, new, .. } => {
                let node = self
                    .ids
                    .get(key)
                    .and_then(|id| self.snarl.get_node_info_mut(*id));
                if let Some(node) = node {
                    node.pos = *new;
                }
            }
        }
    }
}

fn placed(node: &egui_snarl::Node<NodeInstance>) -> PlacedNode {
    PlacedNode {
        key: node.value.key,
        kind: node.value.kind.clone(),
        pos: node.pos,
        open: node.open,
    }
}

/// Translates widget pins to a wire between stable keys.
pub fn wire_between(snarl: &Snarl<NodeInstance>, from: OutPinId, to: InPinId) -> Option<Wire> {
    Some(Wire {
        from: snarl.get_node(from.node)?.key,
        output: from.output,
        to: snarl.get_node(to.node)?.key,
        input: to.input,
    })
}

/// Whether `target` is `start` or downstream of it.
fn reaches(wires: &[Wire], start: NodeKey, target: NodeKey) -> bool {
    let mut seen = HashSet::from([start]);
    let mut pending = vec![start];
    while let Some(key) = pending.pop() {
        if key == target {
            return true;
        }
        for wire in wires.iter().filter(|wire| wire.from == key) {
            if seen.insert(wire.to) {
                pending.push(wire.to);
            }
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::eval::EvalError;

    fn add(doc: &mut GraphDocument, kind: NodeKind) -> NodeKey {
        let key = doc.new_key();
        doc.execute(Command::AddNode(PlacedNode {
            key,
            kind,
            pos: Pos2::ZERO,
            open: true,
        }))
        .unwrap();
        key
    }

    fn text(value: &str) -> NodeKind {
        NodeKind::TextInput {
            value: value.into(),
        }
    }

    fn wire(from: NodeKey, to: NodeKey) -> Wire {
        Wire {
            from,
            output: 0,
            to,
            input: 0,
        }
    }

    fn set_text(doc: &mut GraphDocument, key: NodeKey, value: &str) {
        doc.execute(Command::Configure {
            key,
            kind: text(value),
        })
        .unwrap();
    }

    fn result(doc: &mut GraphDocument, key: NodeKey) -> Result<Value, EvalError> {
        doc.evaluate();
        doc.evaluator.results()[&key].clone()
    }

    fn ok(value: &str) -> Result<Value, EvalError> {
        Ok(Value::Text(value.into()))
    }

    /// text -> uppercase -> lowercase
    fn chain() -> (GraphDocument, [NodeKey; 3]) {
        let mut doc = GraphDocument::default();
        let a = add(&mut doc, text("Ab"));
        let b = add(&mut doc, NodeKind::Uppercase);
        let c = add(&mut doc, NodeKind::Lowercase);
        doc.execute(Command::Connect(wire(a, b))).unwrap();
        doc.execute(Command::Connect(wire(b, c))).unwrap();
        (doc, [a, b, c])
    }

    fn snapshot(doc: &GraphDocument) -> String {
        format!("{:?} {:?}", doc.nodes(), doc.wires())
    }

    #[test]
    fn edits_propagate_downstream() {
        let (mut doc, [a, b, c]) = chain();
        assert_eq!(result(&mut doc, c), ok("ab"));
        set_text(&mut doc, a, "Xy");
        assert_eq!(result(&mut doc, b), ok("XY"));
        assert_eq!(result(&mut doc, c), ok("xy"));
        assert!(!doc.evaluate(), "nothing left to do");
    }

    #[test]
    fn disconnecting_clears_downstream_results() {
        let (mut doc, [a, b, c]) = chain();
        doc.evaluate();
        doc.execute(Command::Disconnect(wire(a, b))).unwrap();
        assert_eq!(result(&mut doc, b), Err(EvalError::MissingInput(0)));
        assert_eq!(result(&mut doc, c), Err(EvalError::Upstream));
    }

    #[test]
    fn removal_evicts_results_and_undo_restores_wires() {
        let (mut doc, [_, b, c]) = chain();
        doc.evaluate();
        let before = snapshot(&doc);
        doc.execute(Command::RemoveNode(b)).unwrap();
        doc.evaluate();
        assert!(!doc.evaluator.results().contains_key(&b));
        assert!(doc.wires().is_empty());
        doc.undo();
        assert_eq!(snapshot(&doc), before);
        assert_eq!(result(&mut doc, c), ok("ab"));
    }

    #[test]
    fn full_undo_and_redo_round_trip() {
        let (mut doc, [a, b, _]) = chain();
        set_text(&mut doc, a, "new");
        doc.execute(Command::RemoveNode(b)).unwrap();
        let end = snapshot(&doc);
        while doc.can_undo() {
            doc.undo();
        }
        assert!(doc.nodes().is_empty());
        while doc.can_redo() {
            doc.redo();
        }
        assert_eq!(snapshot(&doc), end);
    }

    #[test]
    fn keys_survive_widget_slot_reuse() {
        let mut doc = GraphDocument::default();
        let a = add(&mut doc, text("a"));
        let b = add(&mut doc, text("b"));
        doc.execute(Command::RemoveNode(a)).unwrap();
        doc.execute(Command::RemoveNode(b)).unwrap();
        // Takes over one of the freed slots.
        let c = add(&mut doc, text("c"));
        assert_eq!(result(&mut doc, c), ok("c"));
        doc.undo();
        doc.undo();
        doc.undo();
        assert_eq!(result(&mut doc, a), ok("a"));
        assert_eq!(result(&mut doc, b), ok("b"));
    }

    #[test]
    fn invalid_connections_are_rejected() {
        let (mut doc, [a, b, c]) = chain();
        let decode = add(&mut doc, NodeKind::Base64Decode);
        let before = snapshot(&doc);
        let mut connect = |w| doc.execute(Command::Connect(w));
        assert_eq!(connect(wire(c, b)), Err(CommandError::WouldCreateCycle));
        assert_eq!(connect(wire(b, b)), Err(CommandError::WouldCreateCycle));
        assert_eq!(connect(wire(b, a)), Err(CommandError::UnknownPort));
        assert_eq!(
            connect(wire(decode, b)),
            Err(CommandError::TypeMismatch {
                from: PortType::Bytes,
                to: PortType::Text
            })
        );
        assert!(connect(wire(a, NodeKey(99))).is_err());
        assert_eq!(snapshot(&doc), before);
    }

    #[test]
    fn connecting_replaces_the_wire_on_an_input() {
        let (mut doc, [a, b, _]) = chain();
        let other = add(&mut doc, text("other"));
        doc.execute(Command::Connect(wire(other, b))).unwrap();
        assert_eq!(result(&mut doc, b), ok("OTHER"));
        doc.undo();
        assert!(doc.wires().contains(&wire(a, b)));
        assert_eq!(result(&mut doc, b), ok("AB"));
    }

    #[test]
    fn typing_is_one_step_until_sealed() {
        let mut doc = GraphDocument::default();
        let a = add(&mut doc, text(""));
        set_text(&mut doc, a, "h");
        set_text(&mut doc, a, "hi");
        doc.seal_history();
        set_text(&mut doc, a, "hi!");
        doc.undo();
        assert_eq!(result(&mut doc, a), ok("hi"));
        doc.undo();
        assert_eq!(result(&mut doc, a), ok(""));
        doc.redo();
        assert_eq!(result(&mut doc, a), ok("hi"));
    }

    #[test]
    fn direct_widget_changes_become_undoable() {
        let (mut doc, [a, b, _]) = chain();
        doc.evaluate();
        let before = snapshot(&doc);
        let (_, in_pin) = doc.pins(&wire(a, b)).unwrap();

        // What egui-snarl does on Ctrl/Cmd-drag of an input pin.
        doc.show(|snarl, _, _| {
            snarl.drop_inputs(in_pin);
        });
        assert_eq!(result(&mut doc, b), Err(EvalError::MissingInput(0)));
        doc.undo();
        assert_eq!(snapshot(&doc), before);

        // A node drag spanning several frames.
        for _ in 0..3 {
            doc.show(|snarl, _, _| {
                snarl.get_node_info_mut(in_pin.node).unwrap().pos.x += 5.0;
            });
        }
        assert_ne!(snapshot(&doc), before);
        doc.undo();
        assert_eq!(snapshot(&doc), before);
    }

    /// Ctrl/Cmd-drags the wires off an input, then drops them as `connect`.
    fn drag_input(doc: &mut GraphDocument, old: Wire, connect: Wire) -> Vec<CommandError> {
        let (_, pin) = doc.pins(&old).unwrap();
        doc.show(|snarl, _, _| {
            snarl.drop_inputs(pin);
        });
        doc.show(|_, _, _| {}); // still dragging
        let errors = doc.show(|_, _, commands| commands.push(Command::Connect(connect)));
        doc.seal_history();
        errors
    }

    #[test]
    fn rejected_reconnect_puts_the_wire_back() {
        let (mut doc, [a, b, c]) = chain();
        doc.clear_history();
        let before = snapshot(&doc);
        for target in [wire(b, b), wire(b, a), wire(b, c)] {
            drag_input(&mut doc, wire(b, c), target);
            assert_eq!(snapshot(&doc), before);
            assert!(!doc.can_undo(), "nothing changed");
        }
        assert_eq!(result(&mut doc, c), ok("ab"));
    }

    #[test]
    fn moving_a_wire_is_one_step() {
        let (mut doc, [a, b, c]) = chain();
        doc.execute(Command::Disconnect(wire(b, c))).unwrap();
        doc.clear_history();
        let before = snapshot(&doc);
        assert_eq!(drag_input(&mut doc, wire(a, b), wire(a, c)), []);
        assert_eq!(doc.wires(), [wire(a, c)]);
        doc.undo();
        assert_eq!(snapshot(&doc), before);
        assert!(!doc.can_undo());
    }

    #[test]
    fn moving_several_wires_restores_only_the_rejected() {
        // a feeds b and c; b also feeds d. Moving both of a's wires to d is a
        // cycle for b but fine for c.
        let mut doc = GraphDocument::default();
        let a = add(&mut doc, text("a"));
        let [b, c, d] = [(); 3].map(|()| add(&mut doc, NodeKind::Uppercase));
        for w in [wire(a, b), wire(a, c), wire(b, d)] {
            doc.execute(Command::Connect(w)).unwrap();
        }
        doc.clear_history();
        let before = snapshot(&doc);
        let (pin, _) = doc.pins(&wire(a, b)).unwrap();
        doc.show(|snarl, _, _| {
            snarl.drop_outputs(pin);
        });
        let errors = doc.show(|_, _, commands| {
            commands.extend([wire(d, b), wire(d, c)].map(Command::Connect));
        });
        assert_eq!(errors, [CommandError::WouldCreateCycle]);
        assert_eq!(doc.wires(), [wire(a, b), wire(b, d), wire(d, c)]);
        doc.undo();
        assert_eq!(snapshot(&doc), before);
        doc.redo();
        assert_eq!(doc.wires(), [wire(a, b), wire(b, d), wire(d, c)]);
    }

    #[test]
    fn wires_added_by_the_widget_are_validated() {
        let (mut doc, [_, b, c]) = chain();
        let before = snapshot(&doc);
        let (from, to) = doc.pins(&wire(c, b)).unwrap();
        let errors = doc.show(|snarl, _, _| {
            snarl.connect(from, to);
        });
        assert_eq!(errors, [CommandError::WouldCreateCycle]);
        assert_eq!(snapshot(&doc), before);
    }

    #[test]
    fn settings_changes_keep_the_kind() {
        let (mut doc, [a, b, _]) = chain();
        let before = snapshot(&doc);
        for (key, kind) in [(b, NodeKind::Lowercase), (a, NodeKind::Plot)] {
            assert_eq!(
                doc.execute(Command::Configure { key, kind }),
                Err(CommandError::KindChanged)
            );
        }
        assert_eq!(snapshot(&doc), before);
    }

    const DBC: &str = "VERSION \"\"\n\nNS_ :\n\nBS_:\n\nBU_: ECU\n\n\
        BO_ 256 Engine: 2 ECU\n SG_ Speed : 0|16@1+ (0.5,0) [0|0] \"rpm\" ECU\n";

    #[test]
    fn can_pipeline_from_files_to_plot() {
        let dir = std::env::temp_dir().join(format!("snarl-can-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (log_path, dbc_path) = (dir.join("drive.log"), dir.join("car.dbc"));
        std::fs::write(&log_path, "(1.0) can0 100#0A00\n(2.0) can0 100#1400\n").unwrap();
        std::fs::write(&dbc_path, DBC).unwrap();

        let mut doc = GraphDocument::default();
        let log = add(&mut doc, NodeKind::CanLog { path: "".into() });
        let dbc = add(&mut doc, NodeKind::DbcFile { path: dbc_path });
        let [decode_kind, plot_kind] = [
            NodeKind::DecodeSignal {
                message: "Engine".into(),
                signal: "Speed".into(),
            },
            NodeKind::Plot,
        ];
        let decode = add(&mut doc, decode_kind);
        let plot = add(&mut doc, plot_kind);
        let to = |from, to, input| {
            Command::Connect(Wire {
                from,
                output: 0,
                to,
                input,
            })
        };
        // Not the first plot input: the others are optional.
        let wires = [to(log, decode, 0), to(dbc, decode, 1), to(decode, plot, 2)];
        assert_eq!(doc.execute_all(wires), []);
        let missing = EvalError::MissingSetting("choose a file");
        assert_eq!(result(&mut doc, log), Err(missing));
        assert_eq!(result(&mut doc, plot), Err(EvalError::Upstream));

        let kind = NodeKind::CanLog {
            path: log_path.clone(),
        };
        doc.execute(Command::Configure { key: log, kind }).unwrap();
        let points = |doc: &mut GraphDocument| match result(doc, plot) {
            Ok(Value::Plot(signals)) => {
                assert_eq!(signals.len(), 4);
                signals[2].as_ref().unwrap().points.clone()
            }
            other => panic!("{other:?}"),
        };
        assert_eq!(points(&mut doc), [[0.0, 5.0], [1.0, 10.0]]);

        // Changes on disk are picked up on request, and are not an undo step.
        std::fs::write(&log_path, "(1.0) can0 100#0200\n").unwrap();
        assert!(!doc.evaluate());
        doc.reload(log);
        assert_eq!(points(&mut doc), [[0.0, 1.0]]);
        doc.undo();
        assert!(result(&mut doc, log).is_err());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn replacing_content_is_undoable() {
        let (mut doc, _) = chain();
        let before = snapshot(&doc);
        let mut other = GraphDocument::default();
        let a = add(&mut other, text("other"));
        doc.replace_with(&other);
        assert_eq!(snapshot(&doc), snapshot(&other));
        assert_eq!(result(&mut doc, a), ok("other"));
        doc.undo();
        assert_eq!(snapshot(&doc), before);
    }
}
