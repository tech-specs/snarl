// Made-up bus voltages for tests. The model is ours and simpler than a real bus:
// it shows that the code does what it should, not how well it does on a vehicle.

use super::{Channel, Waveform};

/// A repeatable random sequence (xorshift).
pub struct Random(u64);

impl Random {
    pub fn new(seed: u64) -> Self {
        Self(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1)
    }

    /// From 0 up to 1.
    #[allow(clippy::should_implement_trait)]
    pub fn next(&mut self) -> f64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 11) as f64 / (1u64 << 53) as f64
    }

    pub fn below(&mut self, limit: usize) -> usize {
        (self.next() * limit as f64) as usize
    }

    /// Close to a normal distribution with a deviation of 1.
    fn normal(&mut self) -> f64 {
        (0..12).map(|_| self.next()).sum::<f64>() - 6.0
    }
}

/// How the bus and the sender behave.
#[derive(Clone, Copy)]
pub struct Bus {
    pub bit_rate: f64,
    pub samples_per_bit: f64,
    /// Time constant of the release to recessive, in bits.
    pub release: f64,
    /// Voltage of the ringing after a release.
    pub ringing: f64,
    /// Deviation in volts.
    pub noise: f64,
}

impl Default for Bus {
    fn default() -> Self {
        Self {
            bit_rate: 500_000.0,
            samples_per_bit: 20.0,
            release: 0.03,
            ringing: 0.0,
            noise: 0.0,
        }
    }
}

impl Bus {
    /// The voltages for levels and how long each lasts, in bits of this bus.
    /// `actual` is the real length of the sender's bits, 1 for a perfect clock.
    pub fn capture(&self, levels: &[(bool, f64)], actual: f64, seed: u64) -> Waveform {
        let mut random = Random::new(seed);
        let (mut high, mut low) = (Vec::new(), Vec::new());
        let step = 1.0 / self.samples_per_bit;
        let mut voltage = 0.0;
        let mut end = 0.0;
        let mut time = 0.0;
        for (recessive, bits) in levels {
            let start = end;
            end += bits * actual;
            while time < end {
                // Dominant bits are driven, recessive ones only let go.
                let (target, constant) = if *recessive {
                    (0.0, self.release)
                } else {
                    (2.0, 0.02)
                };
                voltage += (target - voltage) * (1.0 - (-step / constant).exp());
                let since = time - start;
                let ringing = match *recessive {
                    true => self.ringing * (-since / 0.25).exp() * (since * 20.0).sin(),
                    false => 0.0,
                };
                let half = (voltage + ringing + self.noise * random.normal()) / 2.0;
                // Steps of an 8-bit converter.
                let round = |v: f64| ((v / 0.02).round() * 0.02) as f32;
                high.push(round(2.5 + half));
                low.push(round(2.5 - half));
                time += step;
            }
        }
        Waveform::new(
            0.0,
            step / self.bit_rate,
            Channel::new("CANH".into(), high),
            Some(Channel::new("CANL".into(), low)),
            Default::default(),
        )
        .unwrap()
    }

    /// The voltages for bits written as `0` (dominant) and `1`.
    pub fn bits(&self, bits: &str, actual: f64, seed: u64) -> Waveform {
        let levels: Vec<_> = bits.bytes().map(|b| (b == b'1', 1.0)).collect();
        self.capture(&levels, actual, seed)
    }
}
