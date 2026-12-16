//! Run the same production PNG checks on the host and the acceptance guest.
extern crate alloc;
use hbc_rs::png;

#[path = "../src/acceptance/portable_png.rs"]
mod checks;

#[test]
fn png_decode_exact_channels_and_caller_limits() {
    assert_eq!(checks::decode(), Ok(()));
}
#[test]
fn png_encode_exact_channels_and_invalid_dimensions() {
    assert_eq!(checks::encode(), Ok(()));
}
#[test]
fn gx_convert_exact_tiles_and_partial_edge_padding() {
    assert_eq!(checks::gx_tiles(), Ok(()));
}
#[test]
fn texture_constructor_owns_full_tiles_and_rejects_wrong_length() {
    assert_eq!(checks::texture_constructor(), Ok(()));
}
#[test]
fn texture_byte_view_after_source_drop_and_owner_move() {
    assert_eq!(checks::texture_bytes(), Ok(()));
}
#[test]
fn texture_pointer_alignment_and_identity_survive_move() {
    assert_eq!(checks::texture_pointer(), Ok(()));
}
#[test]
fn texture_length_counts_padded_tiles() {
    assert_eq!(checks::texture_length(), Ok(()));
}
#[test]
fn texture_is_nonempty_for_each_valid_fixture() {
    assert_eq!(checks::texture_nonempty(), Ok(()));
}
