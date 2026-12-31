// Node bodies: settings and results.
//
// Drawing never touches files. Buttons that need one return a `FileAction`,
// which the application carries out after the frame.

use std::path::{Path, PathBuf};

use egui::{
    Color32, ComboBox, DragValue, Grid, Id, PopupCloseBehavior, RichText, ScrollArea, Sense,
    TextEdit, Ui, Vec2,
};
use egui_plot::{uniform_grid_spacer, Line, Plot};

use snarl_core::can::bus::BitRates;
use snarl_core::can::receive;
use snarl_core::eval::EvalError;
use snarl_core::node::{NodeKind, Value};
use snarl_core::signal::{Series, Smoothing, MAX_WINDOW};
use snarl_core::table::Table;
use snarl_core::uart::{self, UartOptions};
use snarl_core::wave::csv::{Capture, SecondWire};
use snarl_core::wave::reception::{rate_text, Interface, Reading};
use snarl_core::wave::Trace;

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
    /// The second file of a capture with one file per wire.
    ChooseSecond,
    Reload,
    ExportCsv,
}

#[derive(Default)]
pub struct SettingsResponse {
    pub changed: bool,
    pub file: Option<FileAction>,
}

/// Draws the settings of a node and applies edits to `kind`. `own` is the
/// current result of the node itself.
pub fn settings(
    ui: &mut Ui,
    kind: &mut NodeKind,
    inputs: &[Option<&Value>],
    own: Option<&Value>,
) -> SettingsResponse {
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
            *changed |= path_field(ui, path, "path");
            response.file = file_buttons(ui, path);
        }
        NodeKind::WaveformFile { capture } => {
            ui.set_min_width(BODY_WIDTH);
            let names = match own {
                Some(Value::Waveform(waveform)) => waveform.columns.each_ref().map(Vec::as_slice),
                _ => [&[][..], &[][..]],
            };
            let (edited, file) = capture_settings(ui, capture, names);
            *changed |= edited;
            response.file = file;
        }
        NodeKind::WaveformSlice { trace, range_ms } => {
            ui.set_min_width(BODY_WIDTH);
            *changed |= slice_settings(ui, trace, range_ms, inputs);
        }
        NodeKind::RepairFrames { reading } => {
            ui.set_min_width(BODY_WIDTH);
            *changed |= reading_settings(ui, reading);
        }
        NodeKind::UartDecode { options } => {
            ui.set_min_width(BODY_WIDTH);
            *changed |= uart_settings(ui, options);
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
        | NodeKind::Plot
        | NodeKind::CheckedFrames
        | NodeKind::RepairReport
        | NodeKind::J1939Pgn => {}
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

fn path_field(ui: &mut Ui, path: &mut PathBuf, hint: &str) -> bool {
    let mut text = path.to_string_lossy().into_owned();
    let changed = text_field(ui, &mut text, hint);
    if changed {
        *path = PathBuf::from(text);
    }
    changed
}

fn file_buttons(ui: &mut Ui, path: &Path) -> Option<FileAction> {
    ui.horizontal(|ui| {
        let browse = ui.button("Browse…").clicked();
        let has_path = !path.as_os_str().is_empty();
        let reload = ui
            .add_enabled(has_path, egui::Button::new("Reload"))
            .clicked();
        match (browse, reload) {
            (true, _) => Some(FileAction::Choose),
            (_, true) => Some(FileAction::Reload),
            _ => None,
        }
    })
    .inner
}

/// `names` are the columns of both files, once they could be read.
fn capture_settings(
    ui: &mut Ui,
    capture: &mut Capture,
    names: [&[String]; 2],
) -> (bool, Option<FileAction>) {
    let mut changed = path_field(ui, &mut capture.path, "path");
    let mut file = file_buttons(ui, &capture.path);
    let two_files = !capture.second_path.as_os_str().is_empty();
    ui.collapsing("Columns and probe", |ui| {
        changed |= column_choice(ui, "Time", &mut capture.time, names[0]);
        changed |= column_choice(ui, "First wire", &mut capture.first, names[0]);

        let names = names[usize::from(two_files)];
        let selected = match capture.second {
            SecondWire::Auto => "automatic".to_owned(),
            SecondWire::None => "none".to_owned(),
            SecondWire::Column(column) => column_name(names, column),
        };
        let options = [
            (SecondWire::Auto, "automatic".to_owned()),
            (SecondWire::None, "none".to_owned()),
        ];
        let columns = (0..column_count(names))
            .map(|column| (SecondWire::Column(column), column_name(names, column)));
        changed |= choice(
            ui,
            "Second wire",
            &mut capture.second,
            selected,
            options.into_iter().chain(columns),
        );
        if two_files {
            changed |= column_choice(ui, "Time of second wire", &mut capture.second_time, names);
        }
        changed |= number(
            ui,
            "Multiply voltages by",
            &mut capture.probe_factor,
            0.001..=1000.0,
            "",
        );
        ui.label("If the second wire has its own file:");
        ui.horizontal(|ui| {
            if ui.button("Browse…").clicked() {
                file = Some(FileAction::ChooseSecond);
            }
            if ui
                .add_enabled(two_files, egui::Button::new("Clear"))
                .clicked()
            {
                capture.second_path = PathBuf::new();
                changed = true;
            }
        });
        changed |= path_field(ui, &mut capture.second_path, "no second file");
    });
    (changed, file)
}

/// Columns to offer while the file could not be read.
const UNKNOWN_COLUMNS: usize = 64;

fn column_count(names: &[String]) -> usize {
    match names.len() {
        0 => UNKNOWN_COLUMNS,
        count => count,
    }
}

fn column_name(names: &[String], column: usize) -> String {
    let unnamed = || format!("Column {}", column.saturating_add(1));
    names.get(column).cloned().unwrap_or_else(unnamed)
}

fn column_choice(ui: &mut Ui, label: &str, column: &mut Option<usize>, names: &[String]) -> bool {
    let automatic = || "automatic".to_owned();
    let selected = column.map_or_else(automatic, |c| column_name(names, c));
    let columns = (0..column_count(names)).map(|c| (Some(c), column_name(names, c)));
    let options = [(None, automatic())].into_iter().chain(columns);
    choice(ui, label, column, selected, options)
}

/// A labeled drop-down list.
fn choice<T: PartialEq>(
    ui: &mut Ui,
    label: &str,
    value: &mut T,
    selected: String,
    options: impl Iterator<Item = (T, String)>,
) -> bool {
    let mut changed = false;
    ui.horizontal(|ui| {
        ui.label(label);
        ComboBox::from_id_salt(label)
            .selected_text(selected)
            .show_ui(ui, |ui| {
                for (option, name) in options {
                    changed |= ui.selectable_value(value, option, name).changed();
                }
            });
    });
    changed
}

fn slice_settings(
    ui: &mut Ui,
    trace: &mut Trace,
    range_ms: &mut Option<(f64, f64)>,
    inputs: &[Option<&Value>],
) -> bool {
    let options = Trace::ALL.map(|t| (t, t.title().to_owned()));
    let selected = trace.title().to_owned();
    let mut changed = choice(ui, "Show", trace, selected, options.into_iter());

    let mut limited = range_ms.is_some();
    if ui.checkbox(&mut limited, "Limit time range").changed() {
        *range_ms = limited.then(|| match inputs.first() {
            Some(Some(Value::Waveform(w))) => (w.start_s * 1e3, w.end_s() * 1e3),
            _ => (0.0, 1.0),
        });
        changed = true;
    }
    if let Some((from, to)) = range_ms {
        // Fine enough to pick single bits of a fast bus.
        let speed = ((*to - *from).abs() / 200.0).clamp(1e-5, 100.0);
        for (label, value) in [("From", from), ("To", to)] {
            ui.horizontal(|ui| {
                ui.label(label);
                let field = DragValue::new(value).speed(speed).max_decimals(6);
                changed |= ui.add(field.suffix(" ms")).changed();
            });
        }
    }
    changed
}

fn reading_settings(ui: &mut Ui, reading: &mut Reading) -> bool {
    let interfaces = Interface::ALL.map(|i| (i, i.title().to_owned()));
    let title = reading.interface.title();
    let mut changed = false;
    ui.horizontal(|ui| {
        ui.label("Interface");
        ComboBox::from_id_salt("interface")
            .selected_text(title)
            .show_ui(ui, |ui| {
                for (interface, name) in interfaces {
                    let selected = name == title;
                    // Choosing the current one again keeps its bit rate.
                    if ui.selectable_label(selected, name).clicked() && !selected {
                        reading.interface = interface;
                        changed = true;
                    }
                }
            });
    });
    match &mut reading.interface {
        Interface::ClassicCan { bit_rate } => {
            changed |= bit_rate_choice(ui, bit_rate, &receive::BIT_RATES, receive::MAX_BIT_RATE);
        }
    }
    changed |= number(ui, "Sample point", &mut reading.sample_point, 50..=95, " %");
    changed |= ui.checkbox(&mut reading.invert, "Swap wires").changed();
    ui.weak("Damaged frames are reported, not repaired yet.");
    changed
}

fn uart_settings(ui: &mut Ui, options: &mut UartOptions) -> bool {
    let mut changed = false;
    let mut auto = options.baud.is_none();
    if ui.checkbox(&mut auto, "Auto baud").changed() {
        options.baud = if auto { None } else { Some(115_200) };
        changed = true;
    }
    if let Some(baud) = &mut options.baud {
        changed |= bit_rate_choice(ui, baud, &uart::COMMON_BAUDS, uart::MAX_BAUD);
    }
    changed |= ui.checkbox(&mut options.invert, "Invert idle").changed();
    ui.weak("8N1, idle high. Auto-baud is from start-bit spacing.");
    changed
}

/// A list of common bit rates, and a number field for any other. In bit/s.
fn bit_rate_choice(ui: &mut Ui, bit_rate: &mut u32, common: &[u32], max: u32) -> bool {
    // Remembers the choice of "Custom" while the rate is still a common one.
    let custom_id = ui.make_persistent_id("custom bit rate");
    let was_custom = ui.data(|d| d.get_temp(custom_id)).unwrap_or(false);
    let mut selected = Some(*bit_rate).filter(|rate| !was_custom && common.contains(rate));
    let name = |rate: Option<u32>| rate.map_or_else(|| "Custom".to_owned(), rate_text);
    let options = common.iter().copied().map(Some).chain([None]);
    let shown = name(selected);
    let mut changed = false;
    if choice(
        ui,
        "Bit rate",
        &mut selected,
        shown,
        options.map(|rate| (rate, name(rate))),
    ) {
        ui.data_mut(|d| d.insert_temp(custom_id, selected.is_none()));
        if let Some(rate) = selected {
            changed = rate != *bit_rate;
            *bit_rate = rate;
        }
    }
    if selected.is_none() {
        let mut kbps = f64::from(*bit_rate) / 1e3;
        let limits = 0.001..=f64::from(max) / 1e3;
        if number(ui, "Custom rate", &mut kbps, limits, " kbit/s") {
            let rate = (kbps * 1e3).round() as u32;
            changed |= rate != *bit_rate;
            *bit_rate = rate;
        }
    }
    changed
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
        // Only edits have to stay in range. Showing a value must not change it.
        let field = DragValue::new(value)
            .range(range)
            .clamp_existing_to_range(false);
        ui.add(field.suffix(suffix)).changed()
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
                assert!(!settings(ui, &mut shown, &[], None).changed);
            });
            assert_eq!(shown, kind);
        }
    }

    #[test]
    fn showing_a_number_out_of_range_keeps_it() {
        let mut factor = -10.0;
        egui::__run_test_ui(|ui| {
            assert!(!number(ui, "factor", &mut factor, 0.001..=1000.0, ""));
        });
        assert_eq!(factor, -10.0);
    }

    #[test]
    fn showing_repair_frames_keeps_any_bit_rate() {
        for bit_rate in [1, 33_333, 83_333, 500_000, 1_000_000] {
            let kind = NodeKind::RepairFrames {
                reading: Reading {
                    interface: Interface::ClassicCan { bit_rate },
                    ..Reading::default()
                },
            };
            let mut shown = kind.clone();
            egui::__run_test_ui(|ui| {
                assert!(!settings(ui, &mut shown, &[], None).changed);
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
