//! Shared wire-format rules for retained crash and last-log records.

/// Fold complete big-endian words; any trailing bytes are ignored.
pub(crate) fn checksum(bytes: &[u8]) -> u32 {
    bytes
        .as_chunks::<4>()
        .0
        .iter()
        .fold(0x5a17_c0de, |value, word| {
            value.rotate_left(5) ^ u32::from_be_bytes(*word)
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn checksum_folds_big_endian_words_and_ignores_partial_words() {
        let bytes = b"\x01\x02\x03\x04\xde\xad\xbe\xef\xfe\xaa\x55";
        assert_eq!(checksum(&[]), 0x5a17_c0de);
        for end in 1..4 {
            assert_eq!(checksum(&bytes[..end]), 0x5a17_c0de);
        }
        assert_eq!(checksum(&bytes[..4]), 0x43fa_18cf);
        for end in 8..=bytes.len() {
            assert_eq!(checksum(&bytes[..end]), 0xa1ee_a707);
        }
    }
}
