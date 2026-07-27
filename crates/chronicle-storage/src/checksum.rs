//! CRC-32 (ISO-HDLC / zlib polynomial) for page and header validation.
//!
//! Implemented locally to avoid an extra dependency for a single checksum.

const POLY: u32 = 0xEDB8_8320;

/// Computes CRC-32 of `data` (reflected, init/xor 0xFFFF_FFFF).
#[must_use]
pub fn crc32(data: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFF_u32;
    for byte in data {
        crc ^= u32::from(*byte);
        for _ in 0..8 {
            if crc & 1 == 1 {
                crc = (crc >> 1) ^ POLY;
            } else {
                crc >>= 1;
            }
        }
    }
    !crc
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn known_vector_empty() {
        assert_eq!(crc32(b""), 0);
    }

    #[test]
    fn known_vector_123456789() {
        // Standard check value for "123456789".
        assert_eq!(crc32(b"123456789"), 0xCBF4_3926);
    }
}
