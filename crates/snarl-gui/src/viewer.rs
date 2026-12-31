// Node graph viewer.
//
// The SnarlViewer trait, pin model, and canvas come from
// egui-snarl by Zakarum (https://github.com/zakarumych/egui-snarl).
// UI primitives are from egui by Emil Ernerfeldt.
//
// The viewer never changes the graph it is handed: it emits commands, which
// the document validates and applies after drawing.

use egui::{Color32, Ui};
use egui_snarl::{
    ui::{PinInfo, SnarlPin, SnarlViewer},
    InPin, NodeId, OutPin, Snarl,
};

use crate::body::{self, FileAction};
use snarl_core::command::Command;
use snarl_core::document::wire_between;
use snarl_core::eval::Results;
use snarl_core::node::{NodeInstance, NodeKey, PortType, Value};

pub struct ConverterViewer<'a> {
    pub results: &'a Results,
    pub commands: &'a mut Vec<Command>,
    /// Requests for the application, which can open dialogs after drawing.
    pub files: &'a mut Vec<(NodeKey, FileAction)>,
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
        inputs: &[InPin],
        _outputs: &[OutPin],
        ui: &mut Ui,
        snarl: &mut Snarl<NodeInstance>,
    ) {
        let NodeInstance { key, kind } = &snarl[node];
        let values: Vec<Option<&Value>> = inputs
            .iter()
            .map(|pin| {
                let source = snarl.get_node(pin.remotes.first()?.node)?;
                self.results.get(&source.key)?.as_ref().ok()
            })
            .collect();
        ui.vertical(|ui| {
            let mut edited = kind.clone();
            let own = self.results.get(key).and_then(|r| r.as_ref().ok());
            let response = body::settings(ui, &mut edited, &values, own);
            if response.changed {
                self.commands.push(Command::Configure {
                    key: *key,
                    kind: edited,
                });
            }
            let export = body::result(ui, kind, self.results.get(key));
            let requested = response.file.into_iter().chain(export);
            self.files.extend(requested.map(|action| (*key, action)));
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
    ui.label(ty.label());
    PinInfo::circle().with_fill(color_for_type(ty))
}

fn color_for_type(ty: PortType) -> Color32 {
    match ty {
        PortType::Text => Color32::from_rgb(100, 180, 255),
        PortType::Bytes => Color32::from_rgb(255, 160, 80),
        PortType::Hash => Color32::from_rgb(180, 120, 255),
        PortType::Frames => Color32::from_rgb(110, 210, 120),
        PortType::Dbc => Color32::from_rgb(240, 210, 90),
        PortType::Signal => Color32::from_rgb(240, 120, 150),
        PortType::Waveform => Color32::from_rgb(90, 210, 220),
        PortType::Reception => Color32::from_rgb(170, 200, 60),
        PortType::Any => Color32::GRAY,
    }
}
