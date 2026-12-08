//! The threshold of a 2x2, 4x4 or 8x8 Bayer matrix, built from the 2x2 matrix [0 2; 3 1]:
//! the lowest bit of the cell position carries the largest weight.

/// A value in (0, 1) for the dot at `(x, y)`; `matrix` is 2, 4 or 8.
pub fn threshold(x: u32, y: u32, matrix: u32) -> f32 {
    let cells = (matrix * matrix) as f32;
    let levels = match matrix {
        8 => 3,
        4 => 2,
        _ => 1,
    };
    let (mut cx, mut cy) = (x, y);
    let (mut weight, mut sum) = (cells * 0.25, 0.);
    for _ in 0..levels {
        sum += weight * ((2 * (cx % 2) + 3 * (cy % 2)) % 4) as f32;
        cx /= 2;
        cy /= 2;
        weight *= 0.25;
    }
    (sum + 0.5) / cells
}
