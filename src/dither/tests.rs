use super::*;

fn params(pattern: Pattern) -> Params {
    Params {
        pattern,
        width: 160,
        height: 96,
        scale: 2.,
        dot: 2,
        matrix: 8,
        intensity: 0.75,
        strength: 0.3,
        bias: 0.,
        rgb: [200, 210, 220],
    }
}

#[test]
fn keys_round_trip_and_unknown_keys_are_rejected() {
    for pattern in Pattern::ALL {
        assert_eq!(Pattern::from_key(pattern.key()), Some(pattern));
    }
    assert_eq!(Pattern::from_key("sunset"), None);
}

#[test]
fn bayer_thresholds_are_distinct_and_in_range() {
    for matrix in [2u32, 4, 8] {
        let mut seen: Vec<u32> = (0..matrix * matrix)
            .map(|i| {
                let t = bayer::threshold(i % matrix, i / matrix, matrix);
                assert!(t > 0. && t < 1., "{t}");
                (t * (matrix * matrix) as f32) as u32
            })
            .collect();
        seen.sort_unstable();
        seen.dedup();
        assert_eq!(
            seen.len() as u32,
            matrix * matrix,
            "every cell has its own rank"
        );
    }
}

#[test]
fn every_pattern_draws_some_dots_and_leaves_room() {
    for pattern in Pattern::ALL {
        let (w, h, rgba) = raster::render(&params(pattern));
        assert_eq!(rgba.len(), (w * h * 4) as usize);
        let lit = rgba.chunks_exact(4).filter(|p| p[3] > 0).count();
        let total = (w * h) as usize;
        assert!(lit > total / 200, "{pattern:?} drew {lit} of {total}");
        assert!(lit < total * 9 / 10, "{pattern:?} filled {lit} of {total}");
    }
}

#[test]
fn dots_carry_only_the_requested_colour() {
    let (_, _, rgba) = raster::render(&params(Pattern::Glow));
    assert!(
        rgba.chunks_exact(4)
            .filter(|p| p[3] > 0)
            .all(|p| p[..3] == [200, 210, 220])
    );
}

#[test]
fn rendering_is_deterministic_across_threads() {
    let a = raster::render(&params(Pattern::Aurora));
    assert_eq!(a, raster::render(&params(Pattern::Aurora)));
}

#[test]
fn sizes_round_up_to_whole_dots_and_the_buffer_matches() {
    let mut odd = params(Pattern::Glow);
    (odd.width, odd.height, odd.dot) = (161, 95, 4);
    let (w, h, rgba) = raster::render(&odd);
    assert_eq!((w, h), (164, 96));
    assert_eq!(rgba.len(), (w * h * 4) as usize);
}

#[test]
fn bias_moves_the_light_towards_the_bottom() {
    let lit_rows = |bias: f32| {
        let mut p = params(Pattern::Clouds);
        p.bias = bias;
        let (w, h, rgba) = raster::render(&p);
        let lit = |rows: std::ops::Range<u32>| {
            rows.flat_map(|y| (0..w).map(move |x| (x, y)))
                .filter(|&(x, y)| rgba[((y * w + x) * 4 + 3) as usize] > 0)
                .count()
        };
        (lit(0..h / 2), lit(h / 2..h))
    };
    let (top, bottom) = lit_rows(1.);
    assert!(top < bottom, "top {top} bottom {bottom}");
}

#[test]
fn absurd_sizes_are_clamped() {
    let mut huge = params(Pattern::Waves);
    (huge.width, huge.height, huge.dot) = (0, 0, 0);
    let (w, h, rgba) = raster::render(&huge);
    assert_eq!((w, h, rgba.len()), (1, 1, 4));
}
