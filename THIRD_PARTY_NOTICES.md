# Third-Party Notices

This document lists third-party software, fonts, icons, and vendored crates
included in or used by **Foyer** (`aether-foyer`). Each third-party component
remains under its original license; nothing in Foyer's Apache-2.0 `LICENSE`
relicenses third-party code or assets.

---

## 1. Vendored Crates (`vendor/`)

### `gpui-pre-apple` 0.3.12 (`vendor/gpui-pre-apple/`)

- **License**: Apache-2.0 ([vendor/gpui-pre-apple/LICENSE-APACHE](vendor/gpui-pre-apple/LICENSE-APACHE))
- **Upstream**: Zed (`gpui_apple` snapshot `d2a4fb6ded7c470be25d1541281da3882495b65b`),
  <https://github.com/zed-industries/zed>
- **Local modifications**: Metal shader `device const` buffer fix documented in
  [vendor/gpui-pre-apple/PATCHED.md](vendor/gpui-pre-apple/PATCHED.md).

### `vte` 0.15.0 (`vendor/vte/`)

- **License**: Apache-2.0 OR MIT
  ([vendor/vte/LICENSE-APACHE](vendor/vte/LICENSE-APACHE),
  [vendor/vte/LICENSE-MIT](vendor/vte/LICENSE-MIT))
- **Copyright**: Joe Wilm `<joe@jwilm.com>`, Christian Duerr `<contact@christianduerr.com>`
- **Upstream**: Alacritty VTE, <https://github.com/alacritty/vte>
- **Local modifications**: 2 MiB OSC payload bound documented in
  [vendor/vte/PATCHED.md](vendor/vte/PATCHED.md).

---

## 2. Generated UI Components (`src/ui/`)

### `gpuicn` v0.13.8

- **Source**: <https://github.com/karyalabs/gpuicn> (tag `v0.13.8`, configured in `gpuicn.toml`)
- **License**: MIT License

```text
MIT License

Copyright (c) Karya Labs

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
```

---

## 3. Bundled Icons (`assets/icons/hugeicons/`)

### Hugeicons (`core-free-icons` 4.4.0)

- **License**: MIT License ([assets/icons/hugeicons/LICENSE.md](assets/icons/hugeicons/LICENSE.md))

```text
MIT License

Copyright (c) 2025 Hugeicons

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
```

---

## 4. Bundled Fonts (`assets/fonts/`)

### Geist and Geist Mono

- **Files**: `Geist-Regular.ttf`, `Geist-Medium.ttf`, `Geist-SemiBold.ttf`, `GeistMono-Regular.ttf`
- **Source**: <https://github.com/vercel/geist-font>
- **License**: SIL Open Font License, Version 1.1 ([assets/fonts/OFL.txt](assets/fonts/OFL.txt))

```text
Copyright 2024 The Geist Project Authors (https://github.com/vercel/geist-font)

This Font Software is licensed under the SIL Open Font License, Version 1.1.
This license is copied below, and is also available with a FAQ at:
https://openfontlicense.org


-----------------------------------------------------------
SIL OPEN FONT LICENSE Version 1.1 - 26 February 2007
-----------------------------------------------------------

PREAMBLE
The goals of the Open Font License (OFL) are to stimulate worldwide
development of collaborative font projects, to support the font creation
efforts of academic and linguistic communities, and to provide a free and
open framework in which fonts may be shared and improved in partnership
with others.

The OFL allows the licensed fonts to be used, studied, modified and
redistributed freely as long as they are not sold by themselves. The
fonts, including any derivative works, can be bundled, embedded, 
redistributed and/or sold with any software provided that any reserved
names are not used by derivative works. The fonts and derivatives,
however, cannot be released under any other type of license. The
requirement for fonts to remain under this license does not apply
to any document created using the fonts or their derivatives.

DEFINITIONS
"Font Software" refers to the set of files released by the Copyright
Holder(s) under this license and clearly marked as such. This may
include source files, build scripts and documentation.

"Reserved Font Name" refers to any names specified as such after the
copyright statement(s).

"Original Version" refers to the collection of Font Software components as
distributed by the Copyright Holder(s).

"Modified Version" refers to any derivative made by adding to, deleting,
or substituting -- in part or in whole -- any of the components of the
Original Version, by changing formats or by porting the Font Software to a
new environment.

"Author" refers to any designer, engineer, programmer, technical
writer or other person who contributed to the Font Software.

PERMISSION & CONDITIONS
Permission is hereby granted, free of charge, to any person obtaining
a copy of the Font Software, to use, study, copy, merge, modify,
redistribute, and sell modified and unmodified copies of the Font
Software, subject to the following conditions:

1) Neither the Font Software nor any of its individual components,
in Original or Modified Versions, may be sold by itself.

2) Original or Modified Versions of the Font Software may be bundled,
redistributed and/or sold with any software, provided that each copy
contains the above copyright notice and this license. These can be
included either as stand-alone text files, human-readable headers or
in the appropriate machine-readable metadata fields within text or
binary files as long as those fields can be easily viewed by the user.

3) No Modified Version of the Font Software may use the Reserved Font
Name(s) unless explicit written permission is granted by the corresponding
Copyright Holder. This restriction only applies to the primary font name as
presented to the users.

4) The name(s) of the Copyright Holder(s) or the Author(s) of the Font
Software shall not be used to promote, endorse or advertise any
Modified Version, except to acknowledge the contribution(s) of the
Copyright Holder(s) and the Author(s) or with their explicit written
permission.

5) The Font Software, modified or unmodified, in part or in whole,
must be distributed entirely under this license, and must not be
distributed under any other license. The requirement for fonts to
remain under this license does not apply to any document created
using the Font Software.

TERMINATION
This license becomes null and void if any of the above conditions are
not met.

DISCLAIMER
THE FONT SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND,
EXPRESS OR IMPLIED, INCLUDING BUT NOT LIMITED TO ANY WARRANTIES OF
MERCHANTABILITY, FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT
OF COPYRIGHT, PATENT, TRADEMARK, OR OTHER RIGHT. IN NO EVENT SHALL THE
COPYRIGHT HOLDER BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER LIABILITY,
INCLUDING ANY GENERAL, SPECIAL, INDIRECT, INCIDENTAL, OR CONSEQUENTIAL
DAMAGES, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING
FROM, OUT OF THE USE OR INABILITY TO USE THE FONT SOFTWARE OR FROM
OTHER DEALINGS IN THE FONT SOFTWARE.
```

### OpenMono (`v1.001`)

- **Files**: `OpenMono-Regular.ttf`, `OpenMono-Bold.ttf`
- **Source**: <https://github.com/anomalyco/openmono/releases/tag/v1.001>
- **License**: SIL Open Font License, Version 1.1 ([assets/fonts/OpenMono-OFL.txt](assets/fonts/OpenMono-OFL.txt))
- **Copyright**:
  `Copyright (c) 2015-2026, Renzhi Li (aka. Belleve Invis, belleve@typeof.net)`;
  `Copyright (c) 2025, Ahmed Hatem (https://github.com/ahatem)`;
  `Copyright (c) 2026, Anomaly`.
  (Redistributed unmodified under SIL OFL 1.1; see `assets/fonts/OpenMono-OFL.txt`
  for the full license text.)

---

## 5. MPL-2.0 Dependencies (Source Availability)

The following unmodified Rust crates in `Cargo.lock` are licensed under the
**Mozilla Public License, Version 2.0 (MPL-2.0)**. Under Section 3.2 of the
MPL-2.0, the source code for each exact version used is available from the
upstream repository and crates.io:

| Crate | Version | Role | Source Location |
| --- | --- | --- | --- |
| `cbindgen` | `0.28.0` | Build-time dependency (`gpui-pre-apple` / `gpui-fast-apple`) | <https://github.com/mozilla/cbindgen> (`https://crates.io/crates/cbindgen/0.28.0`) |
| `dwrote` | `0.11.5` | Windows font backend (`zed-font-kit`) | <https://github.com/servo/dwrote-rs> (`https://crates.io/crates/dwrote/0.11.5`) |
| `option-ext` | `0.2.0` | Transitive dependency (`dirs-sys`) | <https://github.com/soc/option-ext> (`https://crates.io/crates/option-ext/0.2.0`) |

Foyer does not modify any MPL-2.0-covered files. Any future modifications to
MPL-2.0-covered files must remain licensed under the MPL-2.0.

---

## 6. Other Transitive Rust Dependencies

All remaining direct and transitive Rust dependencies in `Cargo.lock` are
licensed under permissive or compatible open-source licenses:

- **Dual-licensed with permissive election**:
  - `self_cell` `1.3.0` (`Apache-2.0 OR GPL-2.0-only`, elected `Apache-2.0`) — <https://github.com/Voultapher/self_cell>
  - `r-efi` `5.3.0`, `6.0.0` (`MIT OR Apache-2.0 OR LGPL-2.1-or-later`, elected `Apache-2.0` / `MIT`) — <https://github.com/r-efi/r-efi>
- **Cryptographic & TLS root data**:
  - `ring` `0.17.14` (`Apache-2.0 AND ISC`) — <https://github.com/briansmith/ring>
  - `webpki-roots` `0.26.11`, `1.0.12` (`CDLA-Permissive-2.0`) — <https://github.com/rustls/webpki-roots>
- **Unicode & ICU4X**:
  - `icu_collections`, `icu_locale_core`, `icu_locale_fallback`, `icu_locale_fallback_data`,
    `icu_normalizer`, `icu_normalizer_data`, `icu_properties`, `icu_properties_data`,
    `icu_provider`, `icu_segmenter`, `icu_segmenter_data`, `litemap`, `potential_utf`,
    `tinystr`, `writeable`, `yoke`, `yoke-derive`, `zerofrom`, `zerofrom-derive`,
    `zerotrie`, `zerovec`, `zerovec-derive` (`Unicode-3.0`) — <https://github.com/unicode-org/icu4x>
  - `unicode-ident`, `unicode-properties` (`(MIT OR Apache-2.0) AND Unicode-3.0`)
- **NCSA / BSD / ISC / Zlib / BSL-1.0 / 0BSD / CC0-1.0 / Unlicense / MIT / Apache-2.0**:
  - `libfuzzer-sys` `0.4.13` (`(MIT OR Apache-2.0) AND NCSA`, via `rav1e`)
  - `encoding_rs` `0.8.44` (`(Apache-2.0 OR MIT) AND BSD-3-Clause`)
  - `arrayref`, `av1-grain`, `rav1e`, `v_frame` (`BSD-2-Clause`)
  - `avif-serialize`, `exr`, `instant`, `lebe`, `ravif`, `sha1_smol`, `subtle`,
    `tiny-skia`, `tiny-skia-path` (`BSD-3-Clause`)
  - `inotify`, `inotify-sys`, `libloading`, `rustls-webpki`, `untrusted` (`ISC`)
  - `foldhash`, `slotmap`, `zlib-rs` (`Zlib`)
  - `ryu` (`Apache-2.0 OR BSL-1.0`)
  - `enum-iterator`, `enum-iterator-derive` (`0BSD`)
  - All other crates in `Cargo.lock` are licensed under `MIT`, `Apache-2.0`,
    `MIT OR Apache-2.0`, `CC0-1.0`, `Unlicense`, or `Zlib`/`BSD`/`ISC` dual licenses.
