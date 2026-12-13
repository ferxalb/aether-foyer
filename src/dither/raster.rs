//! The two-pass picture: the field renders small, a mip chain blurs it into a bloom, and each
//! output dot is thresholded against a Bayer matrix. One colour fades from 35% to full opacity,
//! so the result is the colour with an alpha, never a baked background. Rows are split across
//! the available cores; every dot depends only on its own position, so the result does not.

use super::Params;
use super::bayer::threshold;
use super::field::{self, Frame};

/// The field renders at this fraction of the CSS size, then blooms.
const FIELD_SCALE: f32 = 0.6;
/// The clock reading of the still frame, so slow motion is well into the picture.
const START: f32 = 10.;
/// Relative opacity of the dimmest, middle and brightest dots; `Params::strength` scales it.
const FADES: [f32; 3] = [0.35, 0.75, 1.];
const LEVELS: usize = 5;
const MAX_SIDE: u32 = 4096;
const MAX_THREADS: usize = 8;
/// Brightness is raised to this power: faint haze thins out and the bright shapes stay, so the
/// picture has empty space instead of an even grain.
const GAMMA: f32 = 1.4;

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

/// Runs `fill(first_row, band)` on contiguous bands of `out`, one thread per band. `out` holds
/// `rows` equal rows.
fn par_rows<T: Send>(out: &mut [T], rows: usize, fill: impl Fn(usize, &mut [T]) + Sync) {
    let threads = std::thread::available_parallelism()
        .map_or(1, |n| n.get())
        .clamp(1, MAX_THREADS);
    let per = rows.div_ceil(threads).max(1);
    let stride = (out.len() / rows.max(1)).max(1);
    std::thread::scope(|scope| {
        for (k, band) in out.chunks_mut(per * stride).enumerate() {
            let fill = &fill;
            scope.spawn(move || fill(k * per, band));
        }
    });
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
    let mut data = vec![0.; w * h];
    par_rows(&mut data, h, |first, band| {
        for (r, row) in band.chunks_mut(w).enumerate() {
            let v = 1. - ((first + r) as f32 + 0.5) / h as f32;
            for (i, cell) in row.iter_mut().enumerate() {
                let u = (i as f32 + 0.5) / w as f32;
                *cell = field::eval(params.pattern, u, v, &frame).clamp(0., 1.);
            }
        }
    });
    Grid { w, h, data }
}

/// How bright one dot is after bloom, intensity and the faint-light cut; 0 to 1. `row` runs from
/// 0 at the top to 1 at the bottom and weights the picture towards the bottom by `params.bias`.
fn brightness(chain: &[Grid], u: f32, v: f32, row: f32, params: &Params) -> f32 {
    let base = chain[0].sample(u, v);
    let halo =
        lod(chain, u, v, 1.) * 0.45 + lod(chain, u, v, 2.2) * 0.35 + lod(chain, u, v, 3.4) * 0.2;
    let sum = base + 0.55 * halo;
    let over = (sum - 0.85).max(0.);
    let sum = (sum.min(0.85) + over / (1. + 4. * over)) * params.intensity;
    let weight = (1. - params.bias) + params.bias * row.powf(1.6);
    let lit = (sum * weight).clamp(0., 1.).powf(GAMMA);
    // Drop the faintest light, so empty areas stay empty instead of showing an even grid.
    (lit - 0.02).max(0.) / 0.98
}

fn alpha_at(level: f32) -> f32 {
    let at = level * (FADES.len() - 1) as f32;
    let i = (at.floor() as usize).min(FADES.len() - 2);
    let f = at - i as f32;
    FADES[i] * (1. - f) + FADES[i + 1] * f
}

/// RGBA bytes, top row first, `width * height * 4` of them. Both sizes are rounded up to a whole
/// number of dots, so the returned size can be a little larger than asked.
pub fn render(params: &Params) -> (u32, u32, Vec<u8>) {
    let dot = params.dot.max(1);
    let width = params.width.clamp(1, MAX_SIDE).next_multiple_of(dot);
    let height = params.height.clamp(1, MAX_SIDE).next_multiple_of(dot);
    let scale = params.scale.max(0.5);
    let css = (width as f32 / scale, height as f32 / scale);
    let chain = mips(field_grid(params, css));
    let (dots_x, dots_y) = ((width / dot) as usize, (height / dot) as usize);
    let strength = params.strength.clamp(0., 1.);
    let mut rgba = vec![0u8; width as usize * height as usize * 4];
    par_rows(&mut rgba, dots_y, |first, band| {
        let band_row = dot as usize * width as usize * 4;
        for (r, dot_row) in band.chunks_mut(band_row).enumerate() {
            let j = first + r;
            let row = (j as f32 + 0.5) / dots_y as f32;
            for i in 0..dots_x {
                let u = (i as f32 + 0.5) / dots_x as f32;
                let level = brightness(&chain, u, row, row, params);
                if level < threshold(i as u32, j as u32, params.matrix) {
                    continue;
                }
                let alpha = (alpha_at(level) * strength * 255.).round() as u8;
                let pixel = [params.rgb[0], params.rgb[1], params.rgb[2], alpha];
                for y in 0..dot as usize {
                    for x in 0..dot as usize {
                        let at = (y * width as usize + i * dot as usize + x) * 4;
                        dot_row[at..at + 4].copy_from_slice(&pixel);
                    }
                }
            }
        }
    });
    (width, height, rgba)
}
