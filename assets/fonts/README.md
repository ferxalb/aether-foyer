# Bundled fonts

| File | Family | Source | License |
| --- | --- | --- | --- |
| `Geist-Regular.ttf`, `Geist-Medium.ttf`, `Geist-SemiBold.ttf` | Geist (interface text) | https://github.com/vercel/geist-font | SIL OFL 1.1, `OFL.txt` |
| `GeistMono-Regular.ttf` | Geist Mono (kept as the switch-back mono face) | https://github.com/vercel/geist-font | SIL OFL 1.1, `OFL.txt` |
| `OpenMono-Regular.ttf`, `OpenMono-Bold.ttf` | OpenMono (code, commands, paths, terminal) | OpenMono release `v1.001`, https://github.com/anomalyco/openmono/releases/tag/v1.001 | SIL OFL 1.1, `OpenMono-OFL.txt` |

OpenMono is built on Iosevka by Belleve Invis. Copyright (c) 2015-2026 Renzhi Li (aka Belleve
Invis); copyright (c) 2025 Ahmed Hatem; copyright (c) 2026 Anomaly. It is redistributed
unmodified under the SIL Open Font License 1.1, whose full text is in `OpenMono-OFL.txt`.

## OpenMono pin

- Release archive: `OpenMono-1.001.zip` (tag `v1.001`, tag object `0dc828c9f1cde2bd10b76c9ae6783934820d5c0a`, commit `3eeaab3859c4bc7e4bb1a3502900fcdb6c6cffff`)
- Archive SHA-256: `9432b508cb1e7a839262616e6967c58cdafcf18d1ef6dba46d11ac3695637477`
- `OpenMono-1.001/ttf/OpenMono-Regular.ttf` SHA-256: `4c3f6c78487ec5c8fce902696f6a3500cf180142288653bf03eeb3cd5d7f23ef`
- `OpenMono-1.001/ttf/OpenMono-Bold.ttf` SHA-256: `6435449680d059347ced35a45387fec151f28fbca37c450025cba45ec582bec3`
- Two of the release's 90 styles are bundled, each with a demonstrated use: Regular (the
  terminal grid, and code, commands, paths and output in the work surface) and Bold (terminal
  text with the bold attribute). Italic terminal text is drawn with the Regular face, as before.

## Ligatures

OpenMono turns on code ligatures through `calt` by default. Foyer turns `calt` and `liga` off
wherever it draws mono text (`terminal_view::literal_mono_features`), so `--`, `=>`, `!=` and
`===` show as the characters typed and every character keeps its own cell.

## Switching back

Set `--font-mono: "Geist Mono", monospace;` in `assets/theme.css`. Both faces stay bundled.
