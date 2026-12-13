use super::*;

// ---- colors ----------------------------------------------------------------

#[derive(Clone)]
pub struct Palette {
    pub fg: Hsla,
    pub bg: Hsla,
    pub cursor: Hsla,
    pub selection: Hsla,
    /// Background of search matches, and of the match being looked at.
    pub find: Hsla,
    pub find_current: Hsla,
    pub ansi: [Rgb; 16],
}

pub(super) const fn rgb(r: u8, g: u8, b: u8) -> Rgb {
    Rgb { r, g, b }
}

pub(super) const ANSI_DARK: [Rgb; 16] = [
    rgb(0x1f, 0x1f, 0x23),
    rgb(0xf2, 0x5f, 0x5c),
    rgb(0x5f, 0xd3, 0x8d),
    rgb(0xe9, 0xc4, 0x6a),
    rgb(0x6c, 0xa4, 0xf8),
    rgb(0xc0, 0x8b, 0xf0),
    rgb(0x5f, 0xd1, 0xd1),
    rgb(0xd4, 0xd4, 0xd8),
    rgb(0x6b, 0x6b, 0x75),
    rgb(0xff, 0x7b, 0x78),
    rgb(0x7e, 0xe8, 0xa8),
    rgb(0xf5, 0xd8, 0x8a),
    rgb(0x8f, 0xbc, 0xff),
    rgb(0xd4, 0xa8, 0xff),
    rgb(0x84, 0xe6, 0xe6),
    rgb(0xfa, 0xfa, 0xfa),
];
const ANSI_LIGHT: [Rgb; 16] = [
    rgb(0x24, 0x24, 0x2a),
    rgb(0xc4, 0x2b, 0x2b),
    rgb(0x1f, 0x8a, 0x4c),
    rgb(0x9a, 0x6b, 0x00),
    rgb(0x1f, 0x5f, 0xd1),
    rgb(0x8a, 0x3f, 0xc7),
    rgb(0x0e, 0x7f, 0x8a),
    rgb(0x8a, 0x8a, 0x94),
    rgb(0x55, 0x55, 0x5f),
    rgb(0xd9, 0x3c, 0x3c),
    rgb(0x23, 0xa0, 0x5a),
    rgb(0xb0, 0x7d, 0x00),
    rgb(0x2f, 0x72, 0xe6),
    rgb(0xa0, 0x55, 0xdd),
    rgb(0x16, 0x95, 0xa1),
    rgb(0x3a, 0x3a, 0x42),
];

pub(super) fn hsla(c: Rgb) -> Hsla {
    gpui_kit::rgb(((c.r as u32) << 16) | ((c.g as u32) << 8) | c.b as u32).into()
}

pub(super) fn to_rgb(c: Hsla) -> Rgb {
    let c: gpui_kit::Rgba = c.into();
    let q = |v: f32| (v.clamp(0., 1.) * 255.).round() as u8;
    rgb(q(c.r), q(c.g), q(c.b))
}

impl Palette {
    pub fn from_theme(theme: &UiTheme) -> Self {
        let c = &theme.colors;
        let bg: Hsla = c.background.into();
        let light = bg.l > 0.5;
        Self {
            fg: c.foreground.into(),
            bg,
            cursor: c.foreground.into(),
            selection: Hsla::from(c.primary).opacity(0.35),
            find: Hsla::from(c.warning).opacity(0.38),
            find_current: Hsla::from(c.warning).opacity(0.95),
            ansi: if light { ANSI_LIGHT } else { ANSI_DARK },
        }
    }

    /// Resolves a VT color. `overrides` are colors the program changed at runtime (OSC 4/10/11).
    pub fn resolve(
        &self,
        color: AnsiColor,
        overrides: &alacritty_terminal::term::color::Colors,
        bold: bool,
    ) -> Hsla {
        match color {
            AnsiColor::Spec(rgb) => hsla(rgb),
            AnsiColor::Indexed(i) => self.indexed(i as usize, overrides, bold),
            AnsiColor::Named(n) => match n {
                NamedColor::Foreground | NamedColor::BrightForeground => {
                    overrides[256].map(hsla).unwrap_or(self.fg)
                }
                NamedColor::DimForeground => {
                    overrides[256].map(hsla).unwrap_or(self.fg).opacity(0.7)
                }
                NamedColor::Background => overrides[257].map(hsla).unwrap_or(self.bg),
                NamedColor::Cursor => overrides[258].map(hsla).unwrap_or(self.cursor),
                n => {
                    let i = n as usize;
                    // Dim variants (261+) map onto the normal 0-7 colors, faded.
                    if i >= NamedColor::DimBlack as usize {
                        let base = i - NamedColor::DimBlack as usize;
                        return self.indexed(base, overrides, false).opacity(0.7);
                    }
                    self.indexed(i, overrides, bold)
                }
            },
        }
    }

    fn indexed(
        &self,
        i: usize,
        overrides: &alacritty_terminal::term::color::Colors,
        bold: bool,
    ) -> Hsla {
        // Bold text in the eight base colors uses the bright variant, as classic terminals do.
        let i = if bold && i < 8 { i + 8 } else { i };
        if let Some(c) = overrides[i] {
            return hsla(c);
        }
        match i {
            0..=15 => hsla(self.ansi[i]),
            16..=231 => {
                let n = i - 16;
                let level = |v: usize| if v == 0 { 0 } else { (55 + v * 40) as u8 };
                hsla(rgb(level(n / 36), level(n / 6 % 6), level(n % 6)))
            }
            232..=255 => {
                let v = (8 + (i - 232) * 10) as u8;
                hsla(rgb(v, v, v))
            }
            _ => self.fg,
        }
    }

    /// Colors the engine may ask about (OSC 10/11/12 and indexed colors), for query replies.
    pub fn query(&self, index: usize) -> Rgb {
        match index {
            0..=15 => self.ansi[index],
            256 => to_rgb(self.fg),
            257 => to_rgb(self.bg),
            258 => to_rgb(self.cursor),
            _ => to_rgb(self.indexed(index, &Default::default(), false)),
        }
    }
}
