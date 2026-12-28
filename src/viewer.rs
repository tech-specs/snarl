// Node graph viewer.
//
// The SnarlViewer trait, pin model, and canvas come from
// egui-snarl by Zakarum (https://github.com/zakarumych/egui-snarl).
// UI primitives are from egui by Emil Ernerfeldt.
//
// The viewer never changes the graph it is handed: it emits commands, which
// the document validates and applies after drawing.

use egui::{Color32, TextEdit, Ui};
use egui_snarl::{
    ui::{PinInfo, SnarlPin, SnarlViewer},
    InPin, NodeId, OutPin, Snarl,
};

use crate::command::Command;
use crate::document::wire_between;
use crate::eval::{EvalError, Results};
use crate::node::{NodeInstance, NodeKind, PortType};

const PREVIEW_CHARS: usize = 2000;
const SUMMARY_CHARS: usize = 24;
const BODY_WIDTH: f32 = 220.0;

pub struct ConverterViewer<'a> {
    pub results: &'a Results,
    pub commands: &'a mut Vec<Command>,
}

impl SnarlViewer<NodeInstance> for ConverterViewer<'_> {
    fn title(&mut self, node: &NodeInstance) -> String {
        node.kind.title().to_owned()
    }

    fn inputs(&mut self, node: &NodeInstance) -> usize {
        node.kind.input_types().len()
    }

    fn outputs(&mut self, node: &NodeInstance) -> usize {
        node.kind.output_types().len()
    }

    #[allow(refining_impl_trait)]
    fn show_input(
        &mut self,
        pin: &InPin,
        ui: &mut Ui,
        snarl: &mut Snarl<NodeInstance>,
    ) -> impl SnarlPin + 'static {
        port_pin(ui, snarl[pin.id.node].kind.input_types(), pin.id.input)
    }

    #[allow(refining_impl_trait)]
    fn show_output(
        &mut self,
        pin: &OutPin,
        ui: &mut Ui,
        snarl: &mut Snarl<NodeInstance>,
    ) -> impl SnarlPin + 'static {
        port_pin(ui, snarl[pin.id.node].kind.output_types(), pin.id.output)
    }

    fn has_body(&mut self, _node: &NodeInstance) -> bool {
        true
    }

    fn show_body(
        &mut self,
        node: NodeId,
        _inputs: &[InPin],
        _outputs: &[OutPin],
        ui: &mut Ui,
        snarl: &mut Snarl<NodeInstance>,
    ) {
        let NodeInstance { key, kind } = &snarl[node];
        if let NodeKind::TextInput { value } = kind {
            ui.set_min_width(BODY_WIDTH);
            let mut text = value.clone();
            let edit = TextEdit::multiline(&mut text)
                .desired_rows(2)
                .desired_width(BODY_WIDTH);
            if ui.add(edit).changed() {
                self.commands.push(Command::SetText { key: *key, text });
            }
            return;
        }
        ui.vertical(|ui| {
            ui.set_max_width(BODY_WIDTH);
            match self.results.get(key) {
                Some(Ok(value)) if *kind == NodeKind::Preview => {
                    ui.monospace(value.preview(PREVIEW_CHARS));
                }
                Some(Ok(value)) => {
                    ui.weak(value.preview(SUMMARY_CHARS));
                }
                Some(Err(error @ EvalError::Failed(_) | error @ EvalError::Cycle)) => {
                    ui.colored_label(ui.visuals().error_fg_color, error.to_string());
                }
                // Merely incomplete, not wrong.
                Some(Err(error)) => {
                    ui.weak(error.to_string());
                }
                None => {}
            }
        });
    }

    fn has_node_menu(&mut self, _node: &NodeInstance) -> bool {
        true
    }

    fn show_node_menu(
        &mut self,
        node: NodeId,
        _inputs: &[InPin],
        _outputs: &[OutPin],
        ui: &mut Ui,
        snarl: &mut Snarl<NodeInstance>,
    ) {
        if ui.button("Remove").clicked() {
            self.commands.push(Command::RemoveNode(snarl[node].key));
            ui.close();
        }
    }

    fn connect(&mut self, from: &OutPin, to: &InPin, snarl: &mut Snarl<NodeInstance>) {
        self.commands
            .extend(wire_between(snarl, from.id, to.id).map(Command::Connect));
    }

    fn disconnect(&mut self, from: &OutPin, to: &InPin, snarl: &mut Snarl<NodeInstance>) {
        self.commands
            .extend(wire_between(snarl, from.id, to.id).map(Command::Disconnect));
    }

    fn drop_outputs(&mut self, pin: &OutPin, snarl: &mut Snarl<NodeInstance>) {
        let wires = pin
            .remotes
            .iter()
            .filter_map(|to| wire_between(snarl, pin.id, *to));
        self.commands.extend(wires.map(Command::Disconnect));
    }

    fn drop_inputs(&mut self, pin: &InPin, snarl: &mut Snarl<NodeInstance>) {
        let wires = pin
            .remotes
            .iter()
            .filter_map(|from| wire_between(snarl, *from, pin.id));
        self.commands.extend(wires.map(Command::Disconnect));
    }
}

fn port_pin(ui: &mut Ui, ports: &[PortType], index: usize) -> PinInfo {
    let ty = ports.get(index).copied().unwrap_or(PortType::Any);
    ui.label(format!("{ty:?}"));
    PinInfo::circle().with_fill(color_for_type(ty))
}

fn color_for_type(ty: PortType) -> Color32 {
    match ty {
        PortType::Text => Color32::from_rgb(100, 180, 255),
        PortType::Bytes => Color32::from_rgb(255, 160, 80),
        PortType::Hash => Color32::from_rgb(180, 120, 255),
        PortType::Any => Color32::GRAY,
    }
}
