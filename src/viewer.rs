// Node graph viewer.
//
// The SnarlViewer trait, pin model, and canvas come from
// egui-snarl by Zakarum (https://github.com/zakarumych/egui-snarl).
// UI primitives are from egui by Emil Ernerfeldt.

use egui::{Color32, Ui};
use egui_snarl::{
    ui::{PinInfo, SnarlStyle, SnarlViewer},
    InPin, NodeId, OutPin, Snarl,
};

use crate::node::{NodeInstance, NodeKind, PortType};

pub struct ConverterViewer;

impl SnarlViewer<NodeInstance> for ConverterViewer {
    fn title(&mut self, node: &NodeInstance) -> String {
        node.kind.title().to_string()
    }

    fn inputs(&mut self, node: &NodeInstance) -> usize {
        node.kind.input_types().len()
    }

    fn outputs(&mut self, node: &NodeInstance) -> usize {
        node.kind.output_types().len()
    }

    fn show_input(
        &mut self,
        pin: &InPin,
        ui: &mut Ui,
        _snarl: &mut Snarl<NodeInstance>,
    ) -> impl egui_snarl::ui::SnarlPin {
        let node = _snarl.get_node(pin.id.node);
        let ty = node
            .and_then(|n| n.kind.input_types().get(pin.id.input).copied())
            .unwrap_or(PortType::Any);
        ui.label(format!("{:?}", ty));
        PinInfo::circle().with_fill(color_for_type(ty))
    }

    fn show_output(
        &mut self,
        pin: &OutPin,
        ui: &mut Ui,
        _snarl: &mut Snarl<NodeInstance>,
    ) -> impl egui_snarl::ui::SnarlPin {
        let node = _snarl.get_node(pin.id.node);
        let ty = node
            .and_then(|n| n.kind.output_types().get(pin.id.output).copied())
            .unwrap_or(PortType::Any);
        ui.label(format!("{:?}", ty));
        PinInfo::circle().with_fill(color_for_type(ty))
    }

    fn show_body(
        &mut self,
        node: NodeId,
        _inputs: &[InPin],
        _outputs: &[OutPin],
        ui: &mut Ui,
        snarl: &mut Snarl<NodeInstance>,
    ) {
        if let Some(n) = snarl.get_node_mut(node) {
            match &mut n.kind {
                NodeKind::TextInput { value } => {
                    ui.label("Value:");
                    ui.text_edit_multiline(value);
                }
                NodeKind::TextPreview => {
                    ui.label("(preview lives in eval cache)");
                }
                _ => {
                    ui.label(n.kind.title());
                }
            }
        }
    }
}

fn color_for_type(ty: PortType) -> Color32 {
    match ty {
        PortType::Text => Color32::from_rgb(100, 180, 255),
        PortType::Bytes => Color32::from_rgb(255, 160, 80),
        PortType::Hash => Color32::from_rgb(180, 120, 255),
        PortType::Any => Color32::GRAY,
    }
}

pub fn default_style() -> SnarlStyle {
    SnarlStyle::new()
}
