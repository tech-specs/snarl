// The two bus levels of a waveform, and when it changes between them.

use super::Waveform;

/// Where the voltage crosses a threshold. Positions count samples and can lie
/// between two of them.
pub struct Levels {
    /// Whether the voltage starts above the threshold.
    starts_high: bool,
    /// Ordered. The level alternates at each one.
    crossings: Vec<f64>,
    /// Position of the last sample.
    pub end: f64,
    /// Lowest and highest voltage.
    pub range: (f32, f32),
}

/// A change to a level that then lasts.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Edge {
    pub at: f64,
    pub high: bool,
}

impl Levels {
    /// `invert` swaps the two wires.
    pub fn new(waveform: &Waveform, threshold: f32, invert: bool) -> Self {
        let sign = if invert { -1.0 } else { 1.0 };
        let volts = |i| sign * waveform.difference(i);
        let mut previous = volts(0);
        let mut range = (previous, previous);
        let mut crossings = Vec::new();
        for i in 1..waveform.samples() {
            let current = volts(i);
            range = (range.0.min(current), range.1.max(current));
            if (current > threshold) != (previous > threshold) {
                // Not zero, as the two are on different sides.
                let slope = f64::from(current) - f64::from(previous);
                let part = (f64::from(threshold) - f64::from(previous)) / slope;
                crossings.push((i - 1) as f64 + part);
            }
            previous = current;
        }
        Self {
            starts_high: volts(0) > threshold,
            crossings,
            end: (waveform.samples() - 1) as f64,
            range,
        }
    }

    pub fn is_high(&self, position: f64) -> bool {
        let passed = self.crossings.partition_point(|c| *c <= position);
        self.starts_high != (passed % 2 == 1)
    }

    /// Part of the time between two positions that the level is high, 0 to 1.
    pub fn high_share(&self, from: f64, to: f64) -> f64 {
        let first = self.crossings.partition_point(|c| *c <= from);
        let inside = self.crossings[first..].iter().take_while(|c| **c < to);
        let mut high = self.starts_high != (first % 2 == 1);
        let mut total = 0.0;
        let mut previous = from;
        for position in inside.chain([&to]) {
            if high {
                total += position - previous;
            }
            high = !high;
            previous = *position;
        }
        total / (to - from)
    }

    /// The first level and the changes to levels that last at least `shortest`.
    /// Shorter ones are ringing or noise.
    pub fn edges(&self, shortest: f64) -> (bool, Vec<Edge>) {
        let mut edges = Vec::new();
        // A short pulse at the start says as little as any other. A short low
        // level is kept, because a frame may start right after it.
        let first_end = self.crossings.first().copied().unwrap_or(self.end);
        let starts_high = self.starts_high && first_end >= shortest;
        let mut lasting = starts_high;
        let ends = self.crossings.iter().skip(1).chain([&self.end]);
        for (i, (from, to)) in self.crossings.iter().zip(ends).enumerate() {
            let high = self.starts_high != (i % 2 == 0);
            if high != lasting && to - from >= shortest {
                lasting = high;
                edges.push(Edge { at: *from, high });
            }
        }
        (starts_high, edges)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wave::Channel;

    fn levels(volts: &[f32], invert: bool) -> Levels {
        let channel = Channel::new("d".into(), volts.to_vec());
        let wave = Waveform::new(0.0, 1.0, channel, None, Default::default()).unwrap();
        Levels::new(&wave, 1.0, invert)
    }

    #[test]
    fn crossings_lie_between_samples() {
        let levels = levels(&[0.0, 4.0, 4.0, 0.0], false);
        assert_eq!(levels.crossings, [0.25, 2.75]);
        assert_eq!(levels.range, (0.0, 4.0));
        for (position, high) in [(0.0, false), (0.3, true), (2.7, true), (3.0, false)] {
            assert_eq!(levels.is_high(position), high, "{position}");
        }
        assert_eq!(levels.high_share(0.0, 2.75), 2.5 / 2.75);
        assert_eq!(levels.high_share(1.0, 2.0), 1.0);
        assert_eq!(levels.high_share(2.8, 3.0), 0.0);
    }

    #[test]
    fn short_pulses_are_not_edges() {
        let volts = [0.0, 2.0, 0.0, 0.0, 0.0, 2.0, 2.0, 2.0, 0.0, 2.0, 2.0, 2.0];
        let (first, edges) = levels(&volts, false).edges(1.5);
        assert!(!first);
        assert_eq!(
            edges,
            [Edge {
                at: 4.5,
                high: true
            }]
        );
        let (first, edges) = levels(&[2.0, 0.0, 0.0, 0.0, 2.0, 2.0, 2.0], false).edges(1.5);
        assert!(!first);
        assert_eq!(edges.len(), 1);
    }

    #[test]
    fn swapped_wires_invert_the_voltage() {
        assert!(levels(&[-2.0, 0.0], true).is_high(0.0));
        assert!(!levels(&[-2.0, 0.0], false).is_high(0.0));
    }
}
