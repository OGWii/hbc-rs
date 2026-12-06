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

/// Yield printable header text up to the first NUL, without allocating.
pub(crate) fn sanitized_text(bytes: &[u8]) -> impl Iterator<Item = u8> + '_ {
    bytes
        .iter()
        .copied()
        .take_while(|&byte| byte != 0)
        .map(|byte| {
            if (0x20..0x7f).contains(&byte) && byte != b'"' && byte != b'\\' {
                byte
            } else {
                b'?'
            }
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

    #[test]
    fn sanitization_keeps_printable_text_and_stops_at_the_first_nul() {
        assert!(
            sanitized_text(b" \x21\x7e\x1f\x7f\xff\"\\\0ignored").eq(b" !~?????".iter().copied())
        );
        assert_eq!(sanitized_text(b"\0ignored").next(), None);
        assert!(sanitized_text(b"no terminator").eq(b"no terminator".iter().copied()));
    }
}
