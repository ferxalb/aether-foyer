//! The two-pass picture: the field renders small, a mip chain blurs it into a bloom, and each
//! output dot is thresholded against a Bayer matrix. One colour fades from 35% to full opacity,
//! so the result is the colour with an alpha, never a baked background.

use super::bayer::threshold;
use super::field::{self, Frame};
use super::{Params, png};

/// The field renders at this fraction of the CSS size, then blooms.
const FIELD_SCALE: f32 = 0.6;
/// The clock reading of the still frame, so slow motion is well into the picture.
const START: f32 = 10.;
/// Relative opacity of the dimmest, middle and brightest dots; `Params::strength` scales it.
const FADES: [f32; 3] = [0.35, 0.75, 1.];
const LEVELS: usize = 5;
const MAX_SIDE: u32 = 4096;

struct Grid {
    w: usize,
    h: usize,
    data: Vec<f32>,
}

impl Grid {
    fn at(&self, x: isize, y: isize) -> f32 {
        let x = x.clamp(0, self.w as isize - 1) as usize;
        let y = y.clamp(0, self.h as isize - 1) as usize;
        self.data[y * self.w + x]
    }

    /// Bilinear read; `u` and `v` run from 0 to 1 over the grid, clamped at the edges.
    fn sample(&self, u: f32, v: f32) -> f32 {
        let x = u * self.w as f32 - 0.5;
        let y = v * self.h as f32 - 0.5;
        let (x0, y0) = (x.floor(), y.floor());
        let (fx, fy) = (x - x0, y - y0);
        let (x0, y0) = (x0 as isize, y0 as isize);
        let top = self.at(x0, y0) * (1. - fx) + self.at(x0 + 1, y0) * fx;
        let bottom = self.at(x0, y0 + 1) * (1. - fx) + self.at(x0 + 1, y0 + 1) * fx;
        top * (1. - fy) + bottom * fy
    }

    /// Half the size, each texel the mean of 2 x 2.
    fn half(&self) -> Grid {
        let (w, h) = ((self.w / 2).max(1), (self.h / 2).max(1));
        let mut data = Vec::with_capacity(w * h);
        for y in 0..h as isize {
            for x in 0..w as isize {
                let (sx, sy) = (x * 2, y * 2);
                let sum = self.at(sx, sy)
                    + self.at(sx + 1, sy)
                    + self.at(sx, sy + 1)
                    + self.at(sx + 1, sy + 1);
                data.push(sum * 0.25);
            }
        }
        Grid { w, h, data }
    }
}

fn mips(base: Grid) -> Vec<Grid> {
    let mut chain = vec![base];
    for _ in 1..LEVELS {
        let next = chain[chain.len() - 1].half();
        chain.push(next);
    }
    chain
}

/// A read at a fractional mip level, blending the two levels around it.
fn lod(chain: &[Grid], u: f32, v: f32, level: f32) -> f32 {
    let low = (level.floor() as usize).min(chain.len() - 1);
    let high = (low + 1).min(chain.len() - 1);
    let f = level - level.floor();
    chain[low].sample(u, v) * (1. - f) + chain[high].sample(u, v) * f
}

fn field_grid(params: &Params, css: (f32, f32)) -> Grid {
    let w = ((css.0 * FIELD_SCALE).round() as usize).max(1);
    let h = ((css.1 * FIELD_SCALE).round() as usize).max(1);
    let frame = Frame {
        w: css.0,
        h: css.1,
        t: START,
    };
    let mut data = Vec::with_capacity(w * h);
    for j in 0..h {
        let v = 1. - (j as f32 + 0.5) / h as f32;
        for i in 0..w {
            let u = (i as f32 + 0.5) / w as f32;
            data.push(field::eval(params.pattern, u, v, &frame).clamp(0., 1.));
        }
    }
    Grid { w, h, data }
}

/// How bright one dot is after bloom, intensity and the faint-light cut; 0 to 1.
fn brightness(chain: &[Grid], u: f32, v: f32, intensity: f32) -> f32 {
    let base = chain[0].sample(u, v);
    let halo =
        lod(chain, u, v, 1.) * 0.45 + lod(chain, u, v, 2.2) * 0.35 + lod(chain, u, v, 3.4) * 0.2;
    let sum = base + 0.55 * halo;
    let over = (sum - 0.85).max(0.);
    let sum = (sum.min(0.85) + over / (1. + 4. * over)) * intensity;
    // Drop the faintest light, so empty areas stay empty instead of showing an even grid.
    (sum.clamp(0., 1.) - 0.02).max(0.) / 0.98
}

fn alpha_at(level: f32) -> f32 {
    let at = level * (FADES.len() - 1) as f32;
    let i = (at.floor() as usize).min(FADES.len() - 2);
    let f = at - i as f32;
    FADES[i] * (1. - f) + FADES[i + 1] * f
}

/// RGBA bytes, top row first, `width * height * 4` of them.
pub fn render(params: &Params) -> (u32, u32, Vec<u8>) {
    let width = params.width.clamp(1, MAX_SIDE);
    let height = params.height.clamp(1, MAX_SIDE);
    let dot = params.dot.max(1);
    let scale = params.scale.max(0.5);
    let css = (width as f32 / scale, height as f32 / scale);
    let chain = mips(field_grid(params, css));
    let (dots_x, dots_y) = (width.div_ceil(dot), height.div_ceil(dot));
    let mut rgba = vec![0u8; width as usize * height as usize * 4];
    for j in 0..dots_y {
        let v = (j as f32 + 0.5) / dots_y as f32;
        for i in 0..dots_x {
            let u = (i as f32 + 0.5) / dots_x as f32;
            let level = brightness(&chain, u, v, params.intensity);
            if level < threshold(i, j, params.matrix) {
                continue;
            }
            let alpha = (alpha_at(level) * params.strength.clamp(0., 1.) * 255.).round() as u8;
            let pixel = [params.rgb[0], params.rgb[1], params.rgb[2], alpha];
            for y in (j * dot)..((j + 1) * dot).min(height) {
                let row = (y * width) as usize;
                for x in (i * dot)..((i + 1) * dot).min(width) {
                    let at = (row + x as usize) * 4;
                    rgba[at..at + 4].copy_from_slice(&pixel);
                }
            }
        }
    }
    (width, height, rgba)
}

/// The picture as PNG bytes.
pub fn render_png(params: &Params) -> Vec<u8> {
    let (width, height, rgba) = render(params);
    png::encode_rgba(width, height, &rgba)
}
