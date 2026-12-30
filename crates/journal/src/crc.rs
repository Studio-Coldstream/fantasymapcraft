//! CRC-32C (Castagnoli), the record checksum: the polynomial of iSCSI (RFC 3720 §12.1), ext4 and
//! many write-ahead logs, chosen for detecting torn and corrupt records (bursts and scattered bit
//! errors), not for resisting deliberate tampering.

/// The reflected Castagnoli polynomial.
const POLY: u32 = 0x82F6_3B78;

const TABLE: [u32; 256] = table();

const fn table() -> [u32; 256] {
    let mut table = [0u32; 256];
    let mut i = 0;
    while i < 256 {
        let mut crc = i as u32;
        let mut bit = 0;
        while bit < 8 {
            crc = if crc & 1 == 1 { (crc >> 1) ^ POLY } else { crc >> 1 };
            bit += 1;
        }
        table[i] = crc;
        i += 1;
    }
    table
}

/// A CRC-32C computed over bytes given in pieces.
pub struct Crc32c(u32);

impl Default for Crc32c {
    fn default() -> Self {
        Self::new()
    }
}

impl Crc32c {
    pub fn new() -> Self {
        Self(!0)
    }

    pub fn update(&mut self, bytes: &[u8]) {
        for &b in bytes {
            // The index is masked to 0..=255, inside the table.
            let i = ((self.0 ^ u32::from(b)) & 0xFF) as usize;
            self.0 = TABLE.get(i).copied().unwrap_or(0) ^ (self.0 >> 8);
        }
    }

    pub fn finish(&self) -> u32 {
        !self.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The published check value of CRC-32C, so the format is readable by any other CRC-32C.
    #[test]
    fn matches_the_standard_check_value() {
        let mut crc = Crc32c::new();
        crc.update(b"1234");
        crc.update(b"56789");
        assert_eq!(crc.finish(), 0xE306_9283, "over bytes given in pieces");
    }
}
