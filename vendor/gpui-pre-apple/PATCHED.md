# Local patch of gpui-pre-apple 0.3.12

Only change: `src/shaders.metal` reads the per-instance arrays (quads, shadows,
underlines, monochrome/polychrome/path sprites) from `device const` instead of
`constant` buffers.

Why: `constant` buffers are only reliable up to 64 KB on this hardware. A
MonochromeSprite is 128 bytes, so any frame with more than ~512 glyphs/icons
silently dropped every sprite past that index: text, button labels and whole
menus vanished while their backgrounds (quads) still drew. Reproduced in debug
with ~960 sprites; fixed by this change.

Drop this patch (and the `[patch.crates-io]` section in Cargo.toml) once an
upstream release fixes it.
