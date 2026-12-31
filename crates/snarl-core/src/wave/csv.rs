// Oscilloscope captures exported as CSV.
//
// Vendors agree on little more than "rows of numbers", so the reader looks for
// the first row of numbers and uses the text above it only for names, units
// and, if there is no time column, the time between samples.

use std::borrow::Cow;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use super::{Channel, Waveform, MAX_SAMPLES};

/// Text above the first row of numbers. Real files have a few dozen lines.
const MAX_HEADER_LINES: usize = 1000;

/// Settings of a capture. Columns count from 0; `None` means the reader's guess.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Capture {
    pub path: PathBuf,
    /// For scopes that write one file per channel. Empty if there is none.
    pub second_path: PathBuf,
    pub time: Option<usize>,
    pub first: Option<usize>,
    pub second: SecondWire,
    /// Time column of the second file.
    #[serde(default)]
    pub second_time: Option<usize>,
    /// Voltages are multiplied by this.
    pub probe_factor: f64,
}

impl Default for Capture {
    fn default() -> Self {
        Self {
            path: PathBuf::new(),
            second_path: PathBuf::new(),
            time: None,
            first: None,
            second: SecondWire::Auto,
            second_time: None,
            probe_factor: 1.0,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub enum SecondWire {
    /// The next voltage in the file, or the first one of the second file.
    Auto,
    None,
    Column(usize),
}

impl Capture {
    /// Combines the file contents. `second` is the content of `second_path`.
    pub fn parse(&self, first: &[u8], second: Option<&[u8]>) -> Result<Waveform, String> {
        if !(self.probe_factor.is_finite() && self.probe_factor != 0.0) {
            return Err("the probe factor must not be 0".to_owned());
        }
        let text = decode(first);
        let layout = Layout::detect(&text)?;
        let time = self.time.or(layout.time);
        let first = match self.first {
            Some(column) => column,
            None => layout
                .first_voltage(time)
                .ok_or_else(|| layout.explain("no voltage column found"))?,
        };

        let Some(second) = second else {
            let other = match self.second {
                SecondWire::Auto => layout.next_column(first.saturating_add(1), time),
                SecondWire::None => None,
                SecondWire::Column(column) => Some(column),
            };
            let columns: Vec<usize> = [first].into_iter().chain(other).collect();
            let data = layout.read(&text, time, &columns, self.probe_factor)?;
            let mut channels = data.channels.into_iter();
            let first = channels.next().ok_or("no voltage column found")?;
            let names = [layout.names(), Vec::new()];
            return Waveform::new(data.start_s, data.step_s, first, channels.next(), names);
        };

        let other_text = decode(second);
        let other = Layout::detect(&other_text).map_err(in_second_file)?;
        let other_time = self.second_time.or(other.time);
        let column = match self.second {
            SecondWire::Column(column) => column,
            SecondWire::Auto => other
                .first_voltage(other_time)
                .ok_or_else(|| in_second_file(other.explain("no voltage column found")))?,
            SecondWire::None => {
                return Err("a second file is chosen, but the second wire is off".to_owned())
            }
        };
        let a = layout.read(&text, time, &[first], self.probe_factor)?;
        let b = other
            .read(&other_text, other_time, &[column], self.probe_factor)
            .map_err(in_second_file)?;
        let apart = |x: f64, y: f64| (x - y).abs() > 0.5 * a.step_s;
        let end = |data: &Data| data.start_s + data.step_s * data.samples() as f64;
        if a.samples() != b.samples() || apart(a.start_s, b.start_s) || apart(end(&a), end(&b)) {
            return Err(format!(
                "the two files do not line up: {} samples from {} s and {} samples from {} s",
                a.samples(),
                a.start_s,
                b.samples(),
                b.start_s
            ));
        }
        let mut channels = a.channels.into_iter().chain(b.channels);
        let first = channels.next().ok_or("no voltage column found")?;
        let names = [layout.names(), other.names()];
        Waveform::new(a.start_s, a.step_s, first, channels.next(), names)
    }
}

/// Damaged characters only matter in names. A byte order mark would hide the
/// first number of a file without a header.
fn decode(bytes: &[u8]) -> Cow<'_, str> {
    String::from_utf8_lossy(bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(bytes))
}

fn in_second_file(error: String) -> String {
    format!("second file: {error}")
}

struct Column {
    name: String,
    /// Factor to seconds or volts.
    scale: f64,
    /// Has a value in the first row of numbers.
    used: bool,
}

/// How the numbers are arranged, found from the start of the file.
struct Layout {
    delimiter: char,
    /// Index of the first line of numbers.
    first_line: usize,
    columns: Vec<Column>,
    time: Option<usize>,
    /// Start and step in seconds, from the header. Replaces the time column.
    timing: Option<(f64, f64)>,
    max_samples: usize,
}

struct Data {
    start_s: f64,
    step_s: f64,
    channels: Vec<Channel>,
}

impl Data {
    fn samples(&self) -> usize {
        self.channels.first().map_or(0, |c| c.volts.len())
    }
}

impl Layout {
    fn detect(text: &str) -> Result<Self, String> {
        let mut header: Vec<&str> = Vec::new();
        let mut start = None;
        for (number, line) in text.lines().take(MAX_HEADER_LINES).enumerate() {
            // Comma last: with another delimiter it is the decimal sign.
            let delimiter = [';', '\t', ',']
                .into_iter()
                .find(|d| is_number_row(line, *d));
            if let Some(delimiter) = delimiter {
                start = Some((number, line, delimiter));
                break;
            }
            header.push(line);
        }
        let Some((first_line, row, delimiter)) = start else {
            return Err("no rows of numbers found; expected a CSV file".to_owned());
        };

        let cells: Vec<&str> = split(row, delimiter).collect();
        let mut columns: Vec<Column> = cells
            .iter()
            .enumerate()
            .map(|(i, cell)| Column {
                name: format!("Column {}", i + 1),
                scale: 1.0,
                used: !cell.is_empty(),
            })
            .collect();
        let rows: Vec<Vec<&str>> = header
            .iter()
            .filter(|line| !line.trim().is_empty())
            .map(|line| split(line, delimiter).collect())
            .collect();
        name_columns(&mut columns, &rows);

        let timing = header_timing(&rows, delimiter);
        let time = if timing.is_some() {
            // The first column then only counts the samples.
            columns.iter().position(|c| c.used)
        } else {
            let named = columns.iter().position(|c| {
                let name = c.name.to_lowercase();
                c.used && name.contains("time") && !name.contains("trigger")
            });
            named.or_else(|| columns.iter().position(|c| c.used))
        };
        Ok(Self {
            delimiter,
            first_line,
            columns,
            time,
            timing,
            max_samples: MAX_SAMPLES,
        })
    }

    /// First voltage: the next column after the time, or else any other.
    fn first_voltage(&self, time: Option<usize>) -> Option<usize> {
        let start = time.map_or(0, |t| t.saturating_add(1));
        self.next_column(start, time)
            .or_else(|| self.next_column(0, time))
    }

    fn next_column(&self, start: usize, time: Option<usize>) -> Option<usize> {
        (start..self.columns.len()).find(|i| self.columns[*i].used && Some(*i) != time)
    }

    fn names(&self) -> Vec<String> {
        self.columns.iter().map(|c| c.name.clone()).collect()
    }

    fn explain(&self, problem: &str) -> String {
        format!("{problem}; the file has: {}", self.names().join(", "))
    }

    fn read(
        &self,
        text: &str,
        time: Option<usize>,
        voltages: &[usize],
        factor: f64,
    ) -> Result<Data, String> {
        let time = time.ok_or_else(|| self.explain("no time column found"))?;
        for (i, column) in voltages.iter().enumerate() {
            if *column == time || voltages[..i].contains(column) {
                return Err("time and voltages must be different columns".to_owned());
            }
        }
        let wanted: Vec<usize> = [time].into_iter().chain(voltages.iter().copied()).collect();
        if let Some(column) = wanted.iter().find(|c| **c >= self.columns.len()) {
            return Err(self.explain(&format!("there is no column {}", column.saturating_add(1))));
        }

        let mut clock = Clock::default();
        let mut volts: Vec<Vec<f32>> = vec![Vec::new(); voltages.len()];
        let mut row: Vec<Option<f64>> = vec![None; wanted.len()];
        for (number, line) in text.lines().enumerate().skip(self.first_line) {
            if line.trim().is_empty() {
                continue;
            }
            row.fill(None);
            for (index, cell) in split(line, self.delimiter).enumerate() {
                for (value, _) in row.iter_mut().zip(&wanted).filter(|(_, w)| **w == index) {
                    *value = parse_number(cell, self.delimiter);
                }
            }
            let number = number + 1;
            let missing = || format!("line {number}: a value is missing or not a number");
            let position = row[0].ok_or_else(missing)?;
            clock.add(position, number);
            for ((values, value), column) in volts.iter_mut().zip(&row[1..]).zip(voltages) {
                let volt = value.ok_or_else(missing)? * self.columns[*column].scale * factor;
                let volt = volt as f32;
                if !volt.is_finite() {
                    return Err(format!("line {number}: the voltage is out of range"));
                }
                values.push(volt);
            }
            if volts[0].len() > self.max_samples {
                return Err(format!(
                    "the capture has more than {} samples; export a shorter part",
                    self.max_samples
                ));
            }
        }
        let (start, step) = clock.finish()?;
        let (start_s, step_s) = match self.timing {
            // The column then only counts the samples.
            Some(timing) if (step - 1.0).abs() < 1e-6 => timing,
            Some(_) => {
                return Err(format!(
                    "the header gives the time between samples, but their numbers go up by {step}"
                ))
            }
            None => {
                let scale = self.columns[time].scale;
                (start * scale, step * scale)
            }
        };
        let channels = voltages
            .iter()
            .zip(volts)
            .map(|(column, values)| Channel::new(self.columns[*column].name.clone(), values))
            .collect();
        Ok(Data {
            start_s,
            step_s,
            channels,
        })
    }
}

/// Checks that times are evenly spaced.
#[derive(Default)]
struct Clock {
    times: Vec<f64>,
    /// Smallest and largest step, each with the line it leads to.
    shortest: Option<(f64, usize)>,
    longest: Option<(f64, usize)>,
}

impl Clock {
    fn add(&mut self, time: f64, line: usize) {
        if let Some(last) = self.times.last() {
            let step = time - last;
            if self.shortest.is_none_or(|(s, _)| step < s) {
                self.shortest = Some((step, line));
            }
            if self.longest.is_none_or(|(s, _)| step > s) {
                self.longest = Some((step, line));
            }
        }
        self.times.push(time);
    }

    fn finish(self) -> Result<(f64, f64), String> {
        let (Some(shortest), Some(longest), [start, .., last]) =
            (self.shortest, self.longest, self.times.as_slice())
        else {
            return Err("the capture has only one sample".to_owned());
        };
        let step = (last - start) / (self.times.len() - 1) as f64;
        // Written times are rounded, so steps vary, but a missing sample
        // doubles one.
        let uneven = |line: usize| {
            format!(
                "line {line}: the samples are not evenly spaced. Samples are missing, \
                 this is not the time column, or its times are rounded too much"
            )
        };
        if shortest.0 <= 0.5 * step {
            return Err(uneven(shortest.1));
        }
        if longest.0 >= 1.5 * step {
            return Err(uneven(longest.1));
        }
        // Small differences can add up, for example if the rate changes.
        let off = |(i, time): (usize, &f64)| (time - (start + i as f64 * step)).abs();
        if self
            .times
            .iter()
            .enumerate()
            .map(off)
            .any(|d| d > 0.5 * step)
        {
            return Err(
                "the time between samples changes during the capture; it must stay the same"
                    .to_owned(),
            );
        }
        Ok((*start, step))
    }
}

fn split(line: &str, delimiter: char) -> impl Iterator<Item = &str> {
    line.split(delimiter)
        .map(|cell| cell.trim().trim_matches('"').trim())
}

fn parse_number(cell: &str, delimiter: char) -> Option<f64> {
    let value: f64 = match cell.parse() {
        Ok(value) => value,
        Err(_) if delimiter != ',' && cell.contains(',') => cell.replace(',', ".").parse().ok()?,
        Err(_) => return None,
    };
    value.is_finite().then_some(value)
}

/// At least two numbers and nothing else but empty cells.
fn is_number_row(line: &str, delimiter: char) -> bool {
    let mut numbers = 0;
    for cell in split(line, delimiter).filter(|c| !c.is_empty()) {
        if parse_number(cell, delimiter).is_none() {
            return false;
        }
        numbers += 1;
    }
    numbers >= 2
}

/// Factor to seconds or volts, for the units that scopes write.
fn unit_scale(unit: &str) -> Option<f64> {
    Some(match unit.trim_matches(['(', ')', '[', ']', ' ']) {
        "s" | "S" | "sec" | "Second" | "second" | "Seconds" | "seconds" => 1.0,
        "V" | "v" | "Volt" | "volt" | "Volts" | "volts" => 1.0,
        "ms" | "mV" => 1e-3,
        "us" | "µs" | "μs" | "uV" | "µV" | "μV" => 1e-6,
        "ns" => 1e-9,
        "kV" => 1e3,
        _ => return None,
    })
}

/// Unit in brackets at the end of a name, as in `Time [s]` or `CH1 (mV)`.
fn unit_in_name(name: &str) -> Option<(&str, f64)> {
    let open = name.rfind(['[', '('])?;
    let scale = unit_scale(&name[open..])?;
    let name = name[..open].trim();
    (!name.is_empty()).then_some((name, scale))
}

/// Takes names and units from the lines above the numbers.
fn name_columns(columns: &mut [Column], rows: &[Vec<&str>]) {
    // `Key, value` lines, as Keysight writes them for a single channel.
    let value_of = |key: &str| {
        let row = rows.iter().find(|r| r[0].eq_ignore_ascii_case(key))?;
        row.get(1).copied().filter(|v| !v.is_empty())
    };
    let source = value_of("Source Name");
    if columns.len() == 2 && source.is_some() {
        for (column, (name, unit)) in columns.iter_mut().zip([
            (Some("Time"), value_of("X Units")),
            (source, value_of("Y Units")),
        ]) {
            column.name = name.unwrap_or(&column.name).to_owned();
            column.scale = unit.and_then(unit_scale).unwrap_or(1.0);
        }
        return;
    }

    // Otherwise the names are right above the numbers, or above a row of units.
    let complete = |row: &&Vec<&str>| {
        columns.iter().enumerate().all(|(i, column)| {
            let cell = row.get(i).copied().unwrap_or("");
            !column.used || (!cell.is_empty() && cell.parse::<f64>().is_err())
        })
    };
    let mut above = rows.iter().rev();
    let Some(mut names) = above.next().filter(complete) else {
        return;
    };
    let is_units = columns
        .iter()
        .zip(names)
        .all(|(column, cell)| !column.used || *cell == "Sequence" || unit_scale(cell).is_some());
    if is_units {
        for (column, cell) in columns.iter_mut().zip(names) {
            column.scale = unit_scale(cell).unwrap_or(1.0);
        }
        let complete = |row: &&Vec<&str>| {
            columns
                .iter()
                .enumerate()
                .all(|(i, column)| !column.used || row.get(i).is_some_and(|cell| !cell.is_empty()))
        };
        match above.next().filter(complete) {
            Some(row) => names = row,
            None => return,
        }
    }
    for (column, name) in columns.iter_mut().zip(names).filter(|(c, _)| c.used) {
        match unit_in_name(name) {
            Some((name, scale)) => {
                name.clone_into(&mut column.name);
                column.scale = scale;
            }
            None => (*name).clone_into(&mut column.name),
        }
    }
}

/// `Start` and `Increment` columns whose values are in the line below, in
/// files that number their samples.
fn header_timing(rows: &[Vec<&str>], delimiter: char) -> Option<(f64, f64)> {
    rows.windows(2).find_map(|pair| {
        let value = |name: &str| {
            let column = pair[0].iter().position(|c| c.eq_ignore_ascii_case(name))?;
            parse_number(pair[1].get(column)?, delimiter)
        };
        Some((value("Start")?, value("Increment")?))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wave::Trace;

    fn parse(text: &str) -> Result<Waveform, String> {
        Capture::default().parse(text.as_bytes(), None)
    }

    /// Values of one trace, rounded to what the tests write.
    fn volts(wave: &Waveform, trace: Trace) -> Vec<f64> {
        let series = wave.slice(trace, None).unwrap();
        let round = |v: f64| (v * 1e4).round() / 1e4;
        series.points.iter().map(|p| round(p[1])).collect()
    }

    #[track_caller]
    fn check(wave: &Waveform, start_s: f64, step_s: f64, first: &[f64], second: &[f64]) {
        assert!((wave.start_s - start_s).abs() < 1e-12, "{}", wave.start_s);
        assert!((wave.step_s / step_s - 1.0).abs() < 1e-6, "{}", wave.step_s);
        assert_eq!(volts(wave, Trace::First), first);
        if second.is_empty() {
            assert!(wave.slice(Trace::Second, None).is_err());
        } else {
            assert_eq!(volts(wave, Trace::Second), second);
        }
    }

    #[test]
    fn reads_saleae_files() {
        let wave = parse(
            "Trigger [s],Time [s],CANH,CANL\n\
             0,0.000001,2.5,2.4\n0,0.000002,3.5,1.5\n0,0.000003,3.4,1.6\n",
        )
        .unwrap();
        check(&wave, 1e-6, 1e-6, &[2.5, 3.5, 3.4], &[2.4, 1.5, 1.6]);
        assert_eq!(wave.columns[0], ["Trigger", "Time", "CANH", "CANL"]);
    }

    const KEYSIGHT: &str = "File Format, WaveformXYValues\nFormat Version, 2\n\
        Instrument, D9300A\nPoints, 3\nSource Name, Channel 1\nX Units, Second\n\
        Y Units, Volt\nData, \ndouble, float\n\
        -5.0E-08, 0.25\n0.0E+00, 0.5\n5.0E-08, 0.75\n";

    #[test]
    fn reads_keysight_files_one_per_wire() {
        let wave = parse(KEYSIGHT).unwrap();
        check(&wave, -5e-8, 5e-8, &[0.25, 0.5, 0.75], &[]);
        assert_eq!(wave.columns[0], ["Time", "Channel 1"]);

        let second = KEYSIGHT.replace("Channel 1", "Channel 2");
        let read =
            |second: &str| Capture::default().parse(KEYSIGHT.as_bytes(), Some(second.as_bytes()));
        let wave = read(&second).unwrap();
        check(&wave, -5e-8, 5e-8, &[0.25, 0.5, 0.75], &[0.25, 0.5, 0.75]);
        assert_eq!(volts(&wave, Trace::Difference), [0.0; 3]);

        let shifted = second
            .replace("-5.0E-08", "1.0E-07")
            .replace("0.0E+00", "1.5E-07")
            .replace("\n5.0E-08", "\n2.0E-07");
        let shorter = second.replace("5.0E-08, 0.75\n", "");
        for bad in [shifted, shorter] {
            assert!(read(&bad).unwrap_err().contains("do not line up"));
        }
        assert!(read("no numbers").unwrap_err().starts_with("second file"));
    }

    #[test]
    fn reads_numbered_samples_with_timing_in_the_header() {
        let wave = parse(
            "X,CH1,CH2,Start,Increment,\nSequence,Volt,Volt,-6.0e-03,2.0e-06\n\
             0,1.2,0.8,,\n1,1.3,0.7,,\n",
        )
        .unwrap();
        check(&wave, -6e-3, 2e-6, &[1.2, 1.3], &[0.8, 0.7]);
        assert_eq!(wave.columns[0][..3], ["X", "CH1", "CH2"]);
    }

    #[test]
    fn timing_in_the_header_can_use_decimal_commas() {
        let text = "X;CH1;Start;Increment\nSequence;Volt;-1,5;0,5\n0;1,2;;\n1;1,3;;\n";
        check(&parse(text).unwrap(), -1.5, 0.5, &[1.2, 1.3], &[]);
    }

    #[test]
    fn numbered_samples_must_be_complete() {
        for numbers in [[0, 1, 3], [0, 1, 1], [2, 1, 0], [0, 2, 4]] {
            let mut text = "X,CH1,Start,Increment\nSequence,Volt,0,0.001\n".to_owned();
            for number in numbers {
                text += &format!("{number},1.5,,\n");
            }
            assert!(parse(&text).is_err(), "{numbers:?}");
        }
    }

    #[test]
    fn a_changing_sample_rate_is_rejected() {
        let mut time = 0.0;
        let mut text = "t,v\n".to_owned();
        for i in 0..100 {
            text += &format!("{time:.1},1\n");
            time += if i < 50 { 1.0 } else { 1.4 };
        }
        let error = parse(&text).unwrap_err();
        assert!(error.contains("changes during the capture"), "{error}");
    }

    #[test]
    fn the_time_column_of_the_second_file_can_be_chosen() {
        let first = b"v,t\n1,0\n5,1\n2,2\n";
        let second = b"v,t\n3,0\n1,1\n4,2\n";
        let mut capture = Capture {
            time: Some(1),
            ..Capture::default()
        };
        assert!(capture.parse(first, Some(second)).is_err());
        capture.second_time = Some(1);
        let wave = capture.parse(first, Some(second)).unwrap();
        check(&wave, 0.0, 1.0, &[1.0, 5.0, 2.0], &[3.0, 1.0, 4.0]);
    }

    #[test]
    fn applies_units_from_a_row_of_their_own() {
        let wave = parse(
            "Time,Channel A,Channel B\n(ms),(mV),(V)\n\n-0.5,2500,1\n-0.4,3500,2\n-0.3,3000,3\n",
        )
        .unwrap();
        check(&wave, -5e-4, 1e-4, &[2.5, 3.5, 3.0], &[1.0, 2.0, 3.0]);
    }

    #[test]
    fn reads_decimal_commas_and_tabs() {
        for delimiter in [";", "\t"] {
            let text = "Zeit|CAN\n0,0|1,5\n0,5|2,5\n1,0|3,5\n".replace('|', delimiter);
            check(&parse(&text).unwrap(), 0.0, 0.5, &[1.5, 2.5, 3.5], &[]);
        }
    }

    #[test]
    fn reads_files_without_a_header_and_with_windows_line_ends() {
        let wave = parse("\u{feff}0,1\r\n1,2\r\n2,3\r\n\r\n").unwrap();
        check(&wave, 0.0, 1.0, &[1.0, 2.0, 3.0], &[]);
        assert_eq!(wave.columns[0], ["Column 1", "Column 2"]);
    }

    #[test]
    fn chosen_columns_and_probe_factor_apply() {
        let text = "a,b,c,t\n1,2,3,0\n2,3,4,1\n";
        let capture = Capture {
            time: Some(3),
            first: Some(2),
            second: SecondWire::Column(0),
            probe_factor: 10.0,
            ..Capture::default()
        };
        let wave = capture.parse(text.as_bytes(), None).unwrap();
        check(&wave, 0.0, 1.0, &[30.0, 40.0], &[10.0, 20.0]);

        let single = Capture {
            second: SecondWire::None,
            ..capture.clone()
        };
        let wave = single.parse(text.as_bytes(), None).unwrap();
        assert!(wave.slice(Trace::Second, None).is_err());

        for (time, first) in [(3, 3), (3, 0), (9, 2), (3, 9)] {
            let bad = Capture {
                time: Some(time),
                first: Some(first),
                ..capture.clone()
            };
            assert!(bad.parse(text.as_bytes(), None).is_err(), "{time} {first}");
        }
    }

    #[test]
    fn rounded_times_pass_but_gaps_do_not() {
        let rows =
            |times: &[f64]| -> String { times.iter().map(|t| format!("{t:.1},1.0\n")).collect() };
        let even: Vec<f64> = (0..100).map(|i| f64::from(i) * 0.33).collect();
        assert!(parse(&rows(&even)).is_ok());

        let mut gap = even.clone();
        gap.remove(50);
        let error = parse(&rows(&gap)).unwrap_err();
        assert!(
            error.starts_with("line 51: the samples are not evenly"),
            "{error}"
        );

        for bad in [&[0.0, 1.0, 1.0][..], &[2.0, 1.0, 0.0], &[0.0]] {
            assert!(parse(&rows(bad)).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn damaged_rows_are_reported_with_their_line() {
        for bad in ["1,", "1", "1,x", "1,NaN", "1,1e300"] {
            let error = parse(&format!("t,v\n0,1\n{bad}\n2,1\n")).unwrap_err();
            assert!(error.starts_with("line 3:"), "{bad}: {error}");
        }
        for text in ["", "hello", "t,v\n", "1\n2\n"] {
            assert!(parse(text).unwrap_err().contains("no rows of numbers"));
        }
    }

    #[test]
    fn captures_over_the_limit_are_refused() {
        let text = "t,v\n0,1\n1,1\n2,1\n";
        let mut layout = Layout::detect(text).unwrap();
        assert_eq!(layout.max_samples, MAX_SAMPLES);
        layout.max_samples = 3;
        assert!(layout.read(text, Some(0), &[1], 1.0).is_ok());
        layout.max_samples = 2;
        let error = layout.read(text, Some(0), &[1], 1.0).err().unwrap();
        assert!(error.contains("more than 2 samples"), "{error}");
    }

    #[test]
    fn voltages_before_a_chosen_time_column_are_found() {
        let capture = Capture {
            time: Some(2),
            ..Capture::default()
        };
        let wave = capture.parse(b"a,b,t\n1,2,0\n2,3,1\n", None).unwrap();
        check(&wave, 0.0, 1.0, &[1.0, 2.0], &[2.0, 3.0]);
    }
}
