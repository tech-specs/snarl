// Time series and smoothing.

use serde::{Deserialize, Serialize};

pub const MAX_WINDOW: usize = 101;

/// Values over time. Points are `[seconds, value]`, ordered by time and finite.
#[derive(Clone, Debug, PartialEq)]
pub struct Series {
    pub name: String,
    pub unit: String,
    pub points: Vec<[f64; 2]>,
    /// Samples that could not be decoded.
    pub dropped: usize,
    range: Option<(f64, f64)>,
}

impl Series {
    pub fn new(name: String, unit: String, points: Vec<[f64; 2]>, dropped: usize) -> Self {
        let range = points.iter().fold(None, |range, [_, v]| match range {
            None => Some((*v, *v)),
            Some((low, high)) => Some((v.min(low), v.max(high))),
        });
        Self {
            name,
            unit,
            points,
            dropped,
            range,
        }
    }

    pub fn label(&self) -> String {
        if self.unit.is_empty() {
            self.name.clone()
        } else {
            format!("{} [{}]", self.name, self.unit)
        }
    }

    pub fn summary(&self) -> String {
        let mut text = match self.range {
            Some((low, high)) => format!(
                "{} points, {} to {} {}",
                self.points.len(),
                short(low),
                short(high),
                self.unit
            ),
            None => "no points".to_owned(),
        };
        if self.dropped > 0 {
            text += &format!("\n{} frames had no valid value", self.dropped);
        }
        text
    }

    /// Points to draw for `from..=to` seconds: at most four per pixel column,
    /// always including the extremes, so no spike disappears.
    pub fn visible(&self, from: f64, to: f64, columns: usize) -> Vec<[f64; 2]> {
        // One extra point on each side, so lines run to the edge.
        let start = self.points.partition_point(|p| p[0] < from);
        let end = self.points.partition_point(|p| p[0] <= to);
        let points = &self.points[start.saturating_sub(1)..(end + 1).min(self.points.len())];
        let columns = columns.max(1);
        if points.len() <= columns * 4 {
            return points.to_vec();
        }
        let mut out = Vec::with_capacity(columns * 4);
        for chunk in points.chunks(points.len().div_ceil(columns)) {
            let by_value = |a: &&[f64; 2], b: &&[f64; 2]| a[1].total_cmp(&b[1]);
            let picks = [
                chunk.first(),
                chunk.iter().min_by(by_value),
                chunk.iter().max_by(by_value),
                chunk.last(),
            ];
            let mut picks: Vec<[f64; 2]> = picks.into_iter().flatten().copied().collect();
            picks.sort_by(|a, b| a[0].total_cmp(&b[0]));
            picks.dedup();
            out.extend(picks);
        }
        out
    }
}

/// Up to four significant decimals, without trailing zeros.
fn short(value: f64) -> String {
    if value != 0.0 && (value.abs() < 1e-3 || value.abs() >= 1e9) {
        return format!("{value:.3e}");
    }
    let text = format!("{value:.4}");
    text.trim_end_matches('0').trim_end_matches('.').to_owned()
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Smoothing {
    /// Removes single spikes and keeps edges sharp.
    Median {
        window: usize,
    },
    MovingAverage {
        window: usize,
    },
    /// First-order low-pass. Uses only past values, so it lags slightly.
    LowPass {
        cutoff_hz: f64,
    },
}

impl Default for Smoothing {
    fn default() -> Self {
        Smoothing::Median { window: 5 }
    }
}

impl Smoothing {
    pub fn title(&self) -> &'static str {
        match self {
            Smoothing::Median { .. } => "Median",
            Smoothing::MovingAverage { .. } => "Moving average",
            Smoothing::LowPass { .. } => "Low-pass",
        }
    }

    pub fn apply(&self, series: &Series) -> Result<Series, String> {
        let input = &series.points;
        let (points, setting) = match *self {
            Smoothing::Median { window } => (
                centered(input, window, |values| {
                    let middle = values.len() / 2;
                    let (_, median, _) = values.select_nth_unstable_by(middle, f64::total_cmp);
                    *median
                })?,
                window.to_string(),
            ),
            Smoothing::MovingAverage { window } => (
                centered(input, window, |values| {
                    let count = values.len() as f64;
                    // Divide first: the sum of large values could overflow.
                    values.iter().map(|v| v / count).sum()
                })?,
                window.to_string(),
            ),
            Smoothing::LowPass { cutoff_hz } => {
                if !(cutoff_hz.is_finite() && cutoff_hz > 0.0) {
                    return Err("the cutoff must be above 0 Hz".to_owned());
                }
                (
                    low_pass(input, cutoff_hz),
                    format!("{} Hz", short(cutoff_hz)),
                )
            }
        };
        let name = format!(
            "{} ({} {setting})",
            series.name,
            self.title().to_lowercase()
        );
        Ok(Series::new(
            name,
            series.unit.clone(),
            points,
            series.dropped,
        ))
    }
}

/// Replaces each value with `f` of the window around it. The window shrinks
/// evenly at both ends, which keeps it odd and centered.
fn centered(
    points: &[[f64; 2]],
    window: usize,
    f: impl Fn(&mut [f64]) -> f64,
) -> Result<Vec<[f64; 2]>, String> {
    if window.is_multiple_of(2) || window > MAX_WINDOW {
        return Err(format!("the window must be odd and at most {MAX_WINDOW}"));
    }
    let mut buffer = Vec::with_capacity(window);
    let smoothed = points.iter().enumerate().map(|(i, [time, _])| {
        let reach = (window / 2).min(i).min(points.len() - 1 - i);
        buffer.clear();
        buffer.extend(points[i - reach..=i + reach].iter().map(|p| p[1]));
        [*time, f(&mut buffer)]
    });
    Ok(smoothed.collect())
}

fn low_pass(points: &[[f64; 2]], cutoff_hz: f64) -> Vec<[f64; 2]> {
    let mut previous: Option<[f64; 2]> = None;
    points
        .iter()
        .map(|&[time, value]| {
            // From the actual time step, because CAN messages are not evenly spaced.
            let smoothed = previous.map_or(value, |[last_time, last]| {
                let weight = 1.0 - (-std::f64::consts::TAU * cutoff_hz * (time - last_time)).exp();
                last * (1.0 - weight) + value * weight
            });
            previous = Some([time, smoothed]);
            [time, smoothed]
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn series(values: &[f64]) -> Series {
        let points = values
            .iter()
            .enumerate()
            .map(|(i, v)| [i as f64 * 0.01, *v])
            .collect();
        Series::new("s".into(), "V".into(), points, 0)
    }

    fn values(series: &Series) -> Vec<f64> {
        series.points.iter().map(|p| p[1]).collect()
    }

    #[test]
    fn median_removes_a_spike_and_keeps_an_edge() {
        let smoothed = Smoothing::Median { window: 3 }
            .apply(&series(&[1.0, 1.0, 99.0, 1.0, 1.0, 5.0, 5.0, 5.0]))
            .unwrap();
        assert_eq!(values(&smoothed), [1.0, 1.0, 1.0, 1.0, 1.0, 5.0, 5.0, 5.0]);
        assert_eq!(smoothed.name, "s (median 3)");
    }

    #[test]
    fn moving_average_is_centered() {
        let smoothed = Smoothing::MovingAverage { window: 3 }
            .apply(&series(&[0.0, 3.0, 6.0, 0.0]))
            .unwrap();
        assert_eq!(values(&smoothed), [0.0, 3.0, 3.0, 0.0]);
    }

    #[test]
    fn low_pass_follows_the_step_response() {
        // After one time constant a first-order filter reaches 1 - 1/e.
        let cutoff_hz = 1.0 / std::f64::consts::TAU;
        let points = vec![[0.0, 0.0], [0.3, 1.0], [1.0, 1.0]];
        let smoothed = Smoothing::LowPass { cutoff_hz }
            .apply(&Series::new("s".into(), String::new(), points, 0))
            .unwrap();
        let expected = 1.0 - (-1.0f64).exp();
        assert!((smoothed.points[2][1] - expected).abs() < 1e-12);
    }

    #[test]
    fn bad_settings_and_empty_input() {
        let empty = series(&[]);
        for good in [
            Smoothing::default(),
            Smoothing::MovingAverage { window: 1 },
            Smoothing::LowPass { cutoff_hz: 1.0 },
        ] {
            assert!(good.apply(&empty).unwrap().points.is_empty());
        }
        for bad in [
            Smoothing::Median { window: 0 },
            Smoothing::Median { window: 4 },
            Smoothing::MovingAverage { window: 1001 },
            Smoothing::LowPass { cutoff_hz: 0.0 },
            Smoothing::LowPass {
                cutoff_hz: f64::NAN,
            },
        ] {
            assert!(bad.apply(&empty).is_err());
        }
    }

    #[test]
    fn drawing_keeps_spikes() {
        let mut data = vec![0.0; 100_000];
        data[54_321] = 7.0;
        let series = series(&data);
        let drawn = series.visible(0.0, 1e9, 100);
        assert!(drawn.len() <= 400);
        assert!(drawn.contains(&[543.21, 7.0]));
        assert!(drawn.is_sorted_by(|a, b| a[0] <= b[0]));
        // Zoomed in: every point, plus one on each side.
        assert_eq!(series.visible(1.0, 1.05, 100).len(), 8);
        assert!(series.visible(1e9, 2e9, 100).len() <= 1);
    }
}
