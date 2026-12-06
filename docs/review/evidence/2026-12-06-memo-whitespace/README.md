# Memo wrapping with preserved whitespace

Reborn's `font_wrap_string` uses ASCII spaces as preferred wrap points.
Interior repeated spaces, blank rows, and nonbreaking spaces survive.
Rust now preserves them in both the measured theme-font layout and the
fallback layout. The app controller uses the same fallback wrapper for
scroll bounds. Carriage returns are not drawn. The Rust implementation
does not cut through UTF-8 or allow a glyph wider than the memo.

The C fixture compiles the pinned C line breaker with deterministic unit
glyph metrics and checks four cases also covered by the Rust host tests:

```sh
python3 tools/check_reborn_memo_reference.py /path/to/hbc-reborn
cargo test --lib text_layout::tests
```

The [Dolphin result](result.json) compares two private SD images created
from the same fixture. The first app has the following long description:

```text
ALPHA     BETA

A B café
```

With the default theme, the same emulated A press opens App Details in
both builds. The new build draws the full gap before BETA. The lower line,
blank-row spacing, and buttons stay in place. The nonbreaking wrap case is
verified by the host fixtures, not by the screenshot. This does not claim
exact C/FreeType wrapping at the last pixel, custom-font parity, or a
physical Wii result.
