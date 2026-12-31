// Bit-level rules of classic CAN, shared by everything that counts or reads bits.

/// A bit of the opposite value follows this many equal bits.
pub const STUFF_AFTER: u32 = 5;

/// Checksum of classic CAN frames (CRC-15/CAN).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Crc15(u16);

impl Crc15 {
    pub fn push(&mut self, bit: bool) {
        let feedback = bit != (self.0 & 0x4000 != 0);
        self.0 = self.0 << 1 & 0x7FFF;
        if feedback {
            self.0 ^= 0x4599;
        }
    }

    pub fn value(self) -> u16 {
        self.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn checksum_matches_the_published_check_value() {
        let mut crc = Crc15::default();
        for byte in b"123456789" {
            for i in (0..8).rev() {
                crc.push(byte >> i & 1 != 0);
            }
        }
        assert_eq!(crc.value(), 0x059E); // CRC-15/CAN
    }
}
