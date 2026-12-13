# Local patch of vte 0.15.0

Source: the crates.io vte 0.15.0 package (Alacritty VTE, original licenses included).

With the `std` feature, upstream buffers OSC payloads in a growing `Vec` until a
terminator arrives. This patch caps that buffer at 2 MiB and discards an oversized
OSC command entirely at its terminator. Parsing resumes normally afterward;
truncated clipboard commands are never dispatched. The limit accommodates a
base64-encoded 1 MiB clipboard payload. The no-std behavior is unchanged.

The unit test checks bounded capacity across an 8 MiB unterminated payload,
whole-command rejection and recovery. CI runs the vendored tests explicitly.
Remove this override once an upstream version provides an equivalent bound.
