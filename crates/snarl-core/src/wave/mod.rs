// Recorded oscilloscope waveforms.
//
// Works on files only and has no UI dependency. Nothing here can send on a bus.
// See docs/adr/0003-waveform-repair.md.

pub mod csv;
pub mod levels;
pub mod reception;
#[cfg(test)]
pub mod synthetic;

use std::sync::Arc;

use serde::{Deserialize, Serialize};

use crate::signal::Series;

/// Larger captures would block the window for too long while they load.
pub const MAX_SAMPLES: usize = 10_000_000;

/// A plotted point takes four times the memory of a stored voltage.
const MAX_SLICE: usize = 1_000_000;

/// Voltages of one wire. All values are finite.
#[derive(Clone, Debug, PartialEq)]
pub struct Channel {
    pub name: String,
    volts: Arc<[f32]>,
    range: (f32, f32),
}

impl Channel {
    pub fn new(name: String, volts: Vec<f32>) -> Self {
        let range = volts
            .iter()
            .fold((f32::INFINITY, f32::NEG_INFINITY), |(low, high), v| {
                (low.min(*v), high.max(*v))
            });
        Self {
            name,
            volts: volts.into(),
            range,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
enum Wires {
    /// CANH and CANL, or the two RS-485 wires. Both have the same length.
    Pair(Channel, Channel),
    /// One wire, such as LIN, or a difference measured by the probe.
    Single(Channel),
}

/// Evenly sampled voltages.
#[derive(Clone, Debug, PartialEq)]
pub struct Waveform {
    pub start_s: f64,
    pub step_s: f64,
    wires: Wires,
    /// Column names of the file or files, for choosing among them.
    pub columns: [Vec<String>; 2],
}

/// What to take from a waveform.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub enum Trace {
    /// First wire minus second. With a single voltage, that voltage.
    #[default]
    Difference,
    First,
    Second,
    /// Average of both wires. Shows a shifted ground.
    CommonMode,
}

impl Trace {
    pub const ALL: [Trace; 4] = [
        Trace::Difference,
        Trace::First,
        Trace::Second,
        Trace::CommonMode,
    ];

    pub fn title(self) -> &'static str {
        match self {
            Trace::Difference => "Difference",
            Trace::First => "First wire",
            Trace::Second => "Second wire",
            Trace::CommonMode => "Common mode",
        }
    }
}

impl Waveform {
    pub fn new(
        start_s: f64,
        step_s: f64,
        first: Channel,
        second: Option<Channel>,
        columns: [Vec<String>; 2],
    ) -> Result<Self, String> {
        if !(start_s.is_finite() && step_s.is_finite() && step_s > 0.0) {
            return Err("the time between samples must be above 0".to_owned());
        }
        if first.volts.is_empty() {
            return Err("the capture has no samples".to_owned());
        }
        if first.volts.len() > MAX_SAMPLES {
            return Err(format!(
                "the capture has {} samples; at most {MAX_SAMPLES} are allowed",
                first.volts.len()
            ));
        }
        let wires = match second {
            Some(second) if second.volts.len() != first.volts.len() => {
                return Err(format!(
                    "the two wires have {} and {} samples",
                    first.volts.len(),
                    second.volts.len()
                ));
            }
            Some(second) => Wires::Pair(first, second),
            None => Wires::Single(first),
        };
        Ok(Self {
            start_s,
            step_s,
            wires,
            columns,
        })
    }

    pub fn samples(&self) -> usize {
        match &self.wires {
            Wires::Pair(channel, _) | Wires::Single(channel) => channel.volts.len(),
        }
    }

    pub fn time(&self, index: usize) -> f64 {
        self.start_s + index as f64 * self.step_s
    }

    /// First wire minus second at one sample. With a single voltage, that one.
    pub fn difference(&self, index: usize) -> f32 {
        match &self.wires {
            Wires::Pair(a, b) => a.volts[index] - b.volts[index],
            Wires::Single(channel) => channel.volts[index],
        }
    }

    /// Time of the last sample.
    pub fn end_s(&self) -> f64 {
        self.time(self.samples() - 1)
    }

    pub fn summary(&self) -> String {
        let mut text = format!(
            "{} samples, {} at {}",
            self.samples(),
            scaled(self.samples() as f64 * self.step_s, "s"),
            scaled(1.0 / self.step_s, "S/s"),
        );
        let channels = match &self.wires {
            Wires::Pair(first, second) => vec![first, second],
            Wires::Single(channel) => vec![channel],
        };
        for channel in channels {
            let (low, high) = channel.range;
            text += &format!("\n{}: {low:.2} to {high:.2} V", channel.name);
        }
        text
    }

    /// One trace as a signal, limited to `range_ms` (from, to) in capture time.
    pub fn slice(&self, trace: Trace, range_ms: Option<(f64, f64)>) -> Result<Series, String> {
        let (start, end) = match range_ms {
            None => (0, self.samples()),
            Some((from, to)) if from.is_finite() && to.is_finite() && from <= to => {
                // A little slack, so rounding does not drop a sample on the edge.
                let index = |ms: f64| (ms / 1e3 - self.start_s) / self.step_s;
                let start = (index(from) - 1e-3).ceil().max(0.0) as usize;
                let end = (index(to) + 1e-3).floor() + 1.0;
                (start, (end.max(0.0) as usize).min(self.samples()))
            }
            Some(_) => return Err("the range must end after it starts".to_owned()),
        };
        if start >= end {
            return Err(format!(
                "the capture has no samples there; it covers {} to {} ms",
                self.start_s * 1e3,
                self.end_s() * 1e3
            ));
        }
        if end - start > MAX_SLICE {
            return Err(format!(
                "{} samples are too many to plot; limit the time range to {} or less",
                end - start,
                scaled(MAX_SLICE as f64 * self.step_s, "s"),
            ));
        }

        let points = |volts: &dyn Fn(usize) -> f64| {
            (start..end)
                .map(|i| [self.time(i), volts(i)])
                .collect::<Vec<_>>()
        };
        let one = |channel: &Channel| {
            (
                channel.name.clone(),
                points(&|i| f64::from(channel.volts[i])),
            )
        };
        let (name, points) = match (&self.wires, trace) {
            (Wires::Single(channel), Trace::Difference | Trace::First)
            | (Wires::Pair(channel, _), Trace::First)
            | (Wires::Pair(_, channel), Trace::Second) => one(channel),
            (Wires::Single(_), Trace::Second | Trace::CommonMode) => {
                return Err("the capture has only one voltage".to_owned());
            }
            (Wires::Pair(a, b), Trace::Difference) => (
                format!("{} - {}", a.name, b.name),
                points(&|i| f64::from(a.volts[i]) - f64::from(b.volts[i])),
            ),
            (Wires::Pair(a, b), Trace::CommonMode) => (
                format!("mean of {} and {}", a.name, b.name),
                points(&|i| (f64::from(a.volts[i]) + f64::from(b.volts[i])) / 2.0),
            ),
        };
        Ok(Series::new(name, "V".to_owned(), points, 0))
    }
}

/// A positive number with an SI prefix, such as `20 MS/s`.
pub fn scaled(value: f64, unit: &str) -> String {
    let steps = [
        (1e9, "G"),
        (1e6, "M"),
        (1e3, "k"),
        (1.0, ""),
        (1e-3, "m"),
        (1e-6, "µ"),
        (1e-9, "n"),
    ];
    let (factor, prefix) = steps
        .into_iter()
        // Seconds are not counted in thousands.
        .filter(|(factor, _)| unit != "s" || *factor <= 1.0)
        .find(|(factor, _)| value >= factor * (1.0 - 1e-9))
        .unwrap_or((1e-9, "n"));
    let text = format!("{:.3}", value / factor);
    let text = text.trim_end_matches('0').trim_end_matches('.');
    format!("{text} {prefix}{unit}")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pair() -> Waveform {
        let high = Channel::new("CANH".into(), vec![2.5, 3.5, 3.5, 2.5]);
        let low = Channel::new("CANL".into(), vec![2.5, 1.5, 1.0, 2.5]);
        Waveform::new(-1e-6, 1e-6, high, Some(low), Default::default()).unwrap()
    }

    fn values(series: &Series) -> Vec<f64> {
        series.points.iter().map(|p| p[1]).collect()
    }

    #[test]
    fn traces_combine_the_wires() {
        let wave = pair();
        let trace = |t| values(&wave.slice(t, None).unwrap());
        assert_eq!(trace(Trace::Difference), [0.0, 2.0, 2.5, 0.0]);
        assert_eq!(trace(Trace::First), [2.5, 3.5, 3.5, 2.5]);
        assert_eq!(trace(Trace::Second), [2.5, 1.5, 1.0, 2.5]);
        assert_eq!(trace(Trace::CommonMode), [2.5, 2.5, 2.25, 2.5]);
    }

    #[test]
    fn a_single_voltage_counts_as_the_difference() {
        let channel = Channel::new("diff".into(), vec![0.0, 2.0]);
        let wave = Waveform::new(0.0, 1.0, channel, None, Default::default()).unwrap();
        let difference = wave.slice(Trace::Difference, None).unwrap();
        assert_eq!(values(&difference), [0.0, 2.0]);
        assert!(wave.slice(Trace::Second, None).is_err());
        assert!(wave.slice(Trace::CommonMode, None).is_err());
    }

    #[test]
    fn ranges_include_both_ends() {
        let wave = pair();
        let times = |from, to| {
            let series = wave.slice(Trace::First, Some((from, to)));
            series.map(|s| s.points.iter().map(|p| (p[0] * 1e6).round()).collect())
        };
        assert_eq!(times(-0.001, 0.001), Ok(vec![-1.0, 0.0, 1.0]));
        assert_eq!(times(0.0, 0.0), Ok(vec![0.0]));
        assert_eq!(times(-5.0, 5.0).map(|t: Vec<f64>| t.len()), Ok(4));
        for (from, to) in [(1.0, 2.0), (-2.0, -1.0), (1.0, 0.0), (f64::NAN, 1.0)] {
            assert!(times(from, to).is_err(), "{from} to {to}");
        }
    }

    #[test]
    fn long_slices_ask_for_a_range() {
        let channel = Channel::new("a".into(), vec![0.0; MAX_SLICE + 1]);
        let wave = Waveform::new(0.0, 1e-6, channel, None, Default::default()).unwrap();
        let error = wave.slice(Trace::First, None).unwrap_err();
        assert!(error.contains("to 1 s or less"), "{error}");
        assert!(wave.slice(Trace::First, Some((0.0, 100.0))).is_ok());
    }

    #[test]
    fn uneven_or_empty_waveforms_are_rejected() {
        let channel = |n| Channel::new("a".into(), vec![0.0; n]);
        let new = |step, a, b| Waveform::new(0.0, step, a, b, Default::default());
        assert!(new(1.0, channel(2), Some(channel(3))).is_err());
        assert!(new(1.0, channel(0), None).is_err());
        assert!(new(0.0, channel(2), None).is_err());
    }

    #[test]
    fn numbers_get_a_fitting_prefix() {
        assert_eq!(scaled(20e6, "S/s"), "20 MS/s");
        assert_eq!(scaled(1.0 / 5e-8, "S/s"), "20 MS/s");
        assert_eq!(scaled(0.0015, "s"), "1.5 ms");
        assert_eq!(scaled(2500.0, "s"), "2500 s");
        assert_eq!(scaled(2e-7, "s"), "200 ns");
    }
}
