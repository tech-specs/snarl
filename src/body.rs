// Node bodies: settings and results.
//
// Drawing never touches files. Buttons that need one return a `FileAction`,
// which the application carries out after the frame.

use std::path::PathBuf;

use egui::{
    Color32, ComboBox, DragValue, Grid, Id, PopupCloseBehavior, RichText, ScrollArea, Sense,
    TextEdit, Ui, Vec2,
};
use egui_plot::{uniform_grid_spacer, Line, Plot};

use crate::can::bus::BitRates;
use crate::eval::EvalError;
use crate::node::{NodeKind, Value};
use crate::signal::{Series, Smoothing, MAX_WINDOW};
use crate::table::Table;

const PREVIEW_CHARS: usize = 2000;
const SUMMARY_CHARS: usize = 24;
const BODY_WIDTH: f32 = 220.0;
const PLOT_WIDTH: f32 = 480.0;
const MAX_TABLE_ROWS: usize = 100;

/// One per plot input. Checked for color-blind separation and contrast on the
/// dark plot background.
const SERIES_COLORS: [Color32; 4] = [
    Color32::from_rgb(0x33, 0x8c, 0xed),
    Color32::from_rgb(0xe7, 0x66, 0x24),
    Color32::from_rgb(0x00, 0xa8, 0x88),
    Color32::from_rgb(0xd2, 0x8e, 0x05),
];

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum FileAction {
    Choose,
    Reload,
    ExportCsv,
}

#[derive(Default)]
pub struct SettingsResponse {
    pub changed: bool,
    pub file: Option<FileAction>,
}

/// Draws the settings of a node and applies edits to `kind`.
pub fn settings(ui: &mut Ui, kind: &mut NodeKind, inputs: &[Option<&Value>]) -> SettingsResponse {
    // Applies to the result below as well, except where that asks for more.
    ui.set_max_width(BODY_WIDTH);
    let mut response = SettingsResponse::default();
    let changed = &mut response.changed;
    match kind {
        NodeKind::TextInput { value } => {
            ui.set_min_width(BODY_WIDTH);
            let edit = TextEdit::multiline(value)
                .desired_rows(2)
                .desired_width(BODY_WIDTH);
            *changed |= ui.add(edit).changed();
        }
        NodeKind::CanLog { path } | NodeKind::DbcFile { path } => {
            ui.set_min_width(BODY_WIDTH);
            let mut text = path.to_string_lossy().into_owned();
            if text_field(ui, &mut text, "path") {
                *path = PathBuf::from(text);
                *changed = true;
            }
            ui.horizontal(|ui| {
                if ui.button("Browse…").clicked() {
                    response.file = Some(FileAction::Choose);
                }
                let has_path = !path.as_os_str().is_empty();
                if ui
                    .add_enabled(has_path, egui::Button::new("Reload"))
                    .clicked()
                {
                    response.file = Some(FileAction::Reload);
                }
            });
        }
        NodeKind::FilterFrames { ids, channel } => {
            ui.set_min_width(BODY_WIDTH);
            *changed |= text_field(ui, ids, "all IDs, or 1A5, 200-2FF, 18FEF100x");
            *changed |= text_field(ui, channel, "all channels, or a name like can0");
        }
        NodeKind::DecodeSignal { message, signal } => {
            ui.set_min_width(BODY_WIDTH);
            *changed |= signal_choice(ui, message, signal, inputs);
        }
        NodeKind::SmoothSignal { smoothing } => {
            ui.set_min_width(BODY_WIDTH);
            *changed |= smoothing_settings(ui, smoothing);
        }
        NodeKind::BusLoad { rates, window_ms } => {
            *changed |= rate_settings(ui, rates);
            *changed |= number(ui, "Peak window", window_ms, 1..=60_000, " ms");
        }
        NodeKind::PackingPlanner {
            rates,
            fd,
            tolerance_percent,
        } => {
            *changed |= rate_settings(ui, rates);
            *changed |= number(ui, "Rate difference up to", tolerance_percent, 0..=99, " %");
            *changed |= ui.checkbox(fd, "Merge into CAN FD frames").changed();
        }
        NodeKind::Uppercase
        | NodeKind::Lowercase
        | NodeKind::Base64Encode
        | NodeKind::Base64Decode
        | NodeKind::Utf8Decode
        | NodeKind::Sha256
        | NodeKind::Preview
        | NodeKind::Plot => {}
    }
    response
}

/// Draws the result of a node, or why there is none.
pub fn result(
    ui: &mut Ui,
    kind: &NodeKind,
    result: Option<&Result<Value, EvalError>>,
) -> Option<FileAction> {
    match (kind, result?) {
        (_, Err(error @ (EvalError::Failed(_) | EvalError::Cycle))) => {
            ui.colored_label(ui.visuals().error_fg_color, error.to_string());
        }
        // Merely incomplete, not wrong.
        (_, Err(error)) => {
            ui.weak(error.to_string());
        }
        (NodeKind::TextInput { .. }, Ok(_)) => {} // the text field shows it
        (NodeKind::Preview, Ok(value)) => {
            ui.monospace(value.preview(PREVIEW_CHARS));
        }
        (_, Ok(Value::Plot(signals))) => plot(ui, signals.iter().map(|s| s.as_deref()).collect()),
        (_, Ok(value)) => {
            if let Value::Table(contents) = value {
                table(ui, contents);
            } else {
                ui.weak(value.preview(SUMMARY_CHARS));
            }
            let exportable = matches!(value, Value::Signal(_) | Value::Table(_));
            if exportable && ui.button("Export CSV…").clicked() {
                return Some(FileAction::ExportCsv);
            }
        }
    }
    None
}

fn text_field(ui: &mut Ui, text: &mut String, hint: &str) -> bool {
    let edit = TextEdit::singleline(text)
        .hint_text(hint)
        .desired_width(BODY_WIDTH);
    ui.add(edit).changed()
}

fn number<N: egui::emath::Numeric>(
    ui: &mut Ui,
    label: &str,
    value: &mut N,
    range: std::ops::RangeInclusive<N>,
    suffix: &str,
) -> bool {
    ui.horizontal(|ui| {
        ui.label(label);
        ui.add(DragValue::new(value).range(range).suffix(suffix))
            .changed()
    })
    .inner
}

fn rate_settings(ui: &mut Ui, rates: &mut BitRates) -> bool {
    let limits = 1..=20_000;
    number(
        ui,
        "Bit rate",
        &mut rates.nominal_kbps,
        limits.clone(),
        " kbit/s",
    ) | number(
        ui,
        "CAN FD data rate",
        &mut rates.data_kbps,
        limits,
        " kbit/s",
    )
}

fn smoothing_settings(ui: &mut Ui, smoothing: &mut Smoothing) -> bool {
    let mut changed = false;
    ComboBox::from_id_salt("method")
        .selected_text(smoothing.title())
        .show_ui(ui, |ui| {
            for option in [
                Smoothing::Median { window: 5 },
                Smoothing::MovingAverage { window: 5 },
                Smoothing::LowPass { cutoff_hz: 1.0 },
            ] {
                let title = option.title();
                let selected = title == smoothing.title();
                if ui.selectable_label(selected, title).clicked() && !selected {
                    *smoothing = option;
                    changed = true;
                }
            }
        });
    changed
        | match smoothing {
            Smoothing::Median { window } | Smoothing::MovingAverage { window } => {
                // An odd number of points has a middle.
                let mut reach = *window / 2;
                let edited = number(ui, "Points each side", &mut reach, 0..=MAX_WINDOW / 2, "");
                if edited {
                    *window = 2 * reach + 1;
                }
                edited
            }
            Smoothing::LowPass { cutoff_hz } => {
                number(ui, "Cutoff", cutoff_hz, 0.001..=10_000.0, " Hz")
            }
        }
}

fn signal_choice(
    ui: &mut Ui,
    message: &mut String,
    signal: &mut String,
    inputs: &[Option<&Value>],
) -> bool {
    let log = match inputs.first() {
        Some(Some(Value::Frames(log))) => Some(log),
        _ => None,
    };
    let Some(Some(Value::Dbc(database))) = inputs.get(1) else {
        if !message.is_empty() {
            ui.label(format!("{message} / {signal}"));
        }
        return false;
    };
    let messages = database.messages.iter().map(|m| {
        let in_log = log.is_none_or(|log| log.contains(m.id));
        (m.name.as_str(), in_log)
    });
    let mut changed = search_box(ui, "message", "Message", message, messages);
    let current = database.message(message);
    if changed && current.is_none_or(|m| m.signal(signal).is_none()) {
        signal.clear();
    }
    let signals = current.into_iter().flat_map(|m| &m.signals);
    changed |= search_box(
        ui,
        "signal",
        "Signal",
        signal,
        signals.map(|s| (s.name.as_str(), true)),
    );
    changed
}

/// A drop-down list with a search field. Options marked `false` are dimmed.
fn search_box<'a>(
    ui: &mut Ui,
    salt: &str,
    hint: &str,
    choice: &mut String,
    options: impl Iterator<Item = (&'a str, bool)>,
) -> bool {
    let mut changed = false;
    let selected = match choice.as_str() {
        "" => RichText::new(hint).weak(),
        name => RichText::new(name),
    };
    // Kept only while the list is open, so it always opens unfiltered.
    let search_id: Id = ui.make_persistent_id((salt, "search"));
    let list = ComboBox::from_id_salt(salt)
        .width(BODY_WIDTH)
        .truncate()
        .selected_text(selected)
        // Otherwise a click into the search field would close the list.
        .close_behavior(PopupCloseBehavior::CloseOnClickOutside)
        .show_ui(ui, |ui| {
            let previous: Option<String> = ui.data(|d| d.get_temp(search_id));
            let just_opened = previous.is_none();
            let mut search = previous.unwrap_or_default();
            let field = ui.add(TextEdit::singleline(&mut search).hint_text("Search"));
            if just_opened {
                field.request_focus();
            }
            ui.data_mut(|d| d.insert_temp(search_id, search.clone()));
            let search = search.to_lowercase();
            for (name, common) in options.filter(|(n, _)| n.to_lowercase().contains(&search)) {
                let mut text = RichText::new(name);
                if !common {
                    text = text.weak();
                }
                let selected = choice == name;
                if ui.selectable_label(selected, text).clicked() {
                    if !selected {
                        name.clone_into(choice);
                        changed = true;
                    }
                    ui.close();
                }
            }
        });
    if list.inner.is_none() {
        ui.data_mut(|d| d.remove::<String>(search_id));
    }
    changed
}

/// Signals over time. Those with different units get plots of their own, below
/// each other: on a shared axis, the smaller one would be a flat line.
fn plot(ui: &mut Ui, signals: Vec<Option<&Series>>) {
    let mut units: Vec<&str> = Vec::new();
    for series in signals.iter().flatten() {
        if !units.contains(&series.unit.as_str()) {
            units.push(&series.unit);
        }
    }
    if units.is_empty() {
        ui.weak("connect a signal");
        return;
    }
    ui.set_max_width(PLOT_WIDTH);
    let time_axis = ui.scope_id().with("time");
    let height = if units.len() == 1 { 240.0 } else { 140.0 };
    for (row, unit) in units.iter().enumerate() {
        // Above the plot, because a legend inside would cover data.
        ui.horizontal_wrapped(|ui| {
            for (series, color) in signals.iter().zip(SERIES_COLORS) {
                if let Some(series) = series.filter(|s| s.unit == *unit) {
                    let (dot, _) = ui.allocate_exact_size(Vec2::splat(10.0), Sense::hover());
                    ui.painter().circle_filled(dot.center(), 4.0, color);
                    ui.label(&series.name);
                }
            }
        });
        let mut area = Plot::new(("plot", *unit))
            .width(PLOT_WIDTH)
            .height(height)
            .x_grid_spacer(uniform_grid_spacer(|input| {
                [round_step(input.base_step_size * 10.0); 3]
            }))
            .y_grid_spacer(uniform_grid_spacer(|input| {
                [round_step(input.base_step_size * 4.0); 3]
            }))
            .link_axis(time_axis, [true, false])
            .link_cursor(time_axis, [true, false])
            // The wheel belongs to the canvas around the plot.
            .allow_scroll(false)
            .allow_zoom(false)
            .y_axis_min_width(60.0)
            .y_axis_label(*unit);
        if row + 1 == units.len() {
            area = area.x_axis_label("s");
        }
        area.show(ui, |plot_ui| {
            // Until the view is moved, it follows the data and needs all of it.
            let (from, to) = if plot_ui.auto_bounds().x {
                (f64::NEG_INFINITY, f64::INFINITY)
            } else {
                let range = plot_ui.plot_bounds().range_x();
                (*range.start(), *range.end())
            };
            for (series, color) in signals.iter().zip(SERIES_COLORS) {
                let Some(series) = series.filter(|s| s.unit == *unit) else {
                    continue;
                };
                let points = series.visible(from, to, PLOT_WIDTH as usize);
                plot_ui.line(
                    Line::new(series.name.as_str(), points)
                        .color(color)
                        .width(2.0),
                );
            }
        });
    }
    ui.weak("Drag to pan, right-drag to zoom, double-click to reset.");
}

/// The next step up of the form 1, 2 or 5 times a power of ten.
fn round_step(minimum: f64) -> f64 {
    let power = 10f64.powf(minimum.log10().floor());
    let factors = [1.0, 2.0, 5.0];
    let factor = factors.into_iter().find(|f| f * power >= minimum);
    factor.unwrap_or(10.0) * power
}

fn table(ui: &mut Ui, table: &Table) {
    ui.set_max_width(PLOT_WIDTH);
    for line in &table.summary {
        ui.label(line);
    }
    if table.rows.is_empty() {
        ui.weak("nothing to show");
        return;
    }
    ScrollArea::both().max_height(240.0).show(ui, |ui| {
        Grid::new("table").striped(true).show(ui, |ui| {
            for column in &table.columns {
                ui.strong(*column);
            }
            ui.end_row();
            for row in table.rows.iter().take(MAX_TABLE_ROWS) {
                for cell in row {
                    ui.label(cell);
                }
                ui.end_row();
            }
        });
    });
    if let Some(hidden @ 1..) = table.rows.len().checked_sub(MAX_TABLE_ROWS) {
        ui.weak(format!("{hidden} more rows in the CSV export"));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn showing_the_planner_keeps_its_rate_tolerance() {
        for tolerance_percent in [0, 1, 20, 99] {
            let kind = NodeKind::PackingPlanner {
                rates: BitRates::default(),
                fd: false,
                tolerance_percent,
            };
            let mut shown = kind.clone();
            egui::__run_test_ui(|ui| {
                assert!(!settings(ui, &mut shown, &[]).changed);
            });
            assert_eq!(shown, kind);
        }
    }

    #[test]
    fn grid_steps_are_round() {
        let cases = [
            (0.3, 0.5),
            (1.0, 1.0),
            (1.1, 2.0),
            (51.0, 100.0),
            (700.0, 1000.0),
        ];
        for (minimum, step) in cases {
            assert!((round_step(minimum) / step - 1.0).abs() < 1e-9, "{minimum}");
        }
    }
}
