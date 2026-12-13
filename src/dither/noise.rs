//! Value noise and fractal noise, ported from the shader the effect is based on. Pure `f32`
//! math, so the same input gives the same picture on every platform that rounds alike.

/// Smooth step between `a` and `b` (either order).
pub fn ss(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0., 1.);
    t * t * (3. - 2. * t)
}

fn hash(x: f32, y: f32) -> f32 {
    let v = (x * 127.1 + y * 311.7).sin() * 43_758.547;
    v - v.floor()
}

fn noise(x: f32, y: f32) -> f32 {
    let (ix, iy) = (x.floor(), y.floor());
    let (fx, fy) = (x - ix, y - iy);
    let (fx, fy) = (fx * fx * (3. - 2. * fx), fy * fy * (3. - 2. * fy));
    let a = hash(ix, iy);
    let b = hash(ix + 1., iy);
    let c = hash(ix, iy + 1.);
    let d = hash(ix + 1., iy + 1.);
    let top = a + (b - a) * fx;
    let bottom = c + (d - c) * fx;
    top + (bottom - top) * fy
}

/// Five octaves of value noise, each turned and doubled; 0 to about 1.
pub fn fbm(mut x: f32, mut y: f32) -> f32 {
    let (mut sum, mut amp) = (0., 0.5);
    for _ in 0..5 {
        sum += amp * noise(x, y);
        let (nx, ny) = (0.8 * x - 0.6 * y, 0.6 * x + 0.8 * y);
        x = nx * 2. + 11.7;
        y = ny * 2. + 11.7;
        amp *= 0.5;
    }
    sum
}
