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
fn rendering_is_deterministic() {
    assert_eq!(
        raster::render_png(&params(Pattern::Aurora)),
        raster::render_png(&params(Pattern::Aurora))
    );
}

#[test]
fn the_png_has_a_valid_signature_and_header() {
    let bytes = raster::render_png(&params(Pattern::Clouds));
    assert_eq!(&bytes[..8], b"\x89PNG\r\n\x1a\n");
    assert_eq!(&bytes[12..16], b"IHDR");
    assert_eq!(u32::from_be_bytes(bytes[16..20].try_into().unwrap()), 160);
    assert_eq!(u32::from_be_bytes(bytes[20..24].try_into().unwrap()), 96);
    assert_eq!(&bytes[bytes.len() - 8..bytes.len() - 4], b"IEND");
}

#[test]
fn absurd_sizes_are_clamped() {
    let mut huge = params(Pattern::Waves);
    (huge.width, huge.height, huge.dot) = (0, 0, 0);
    let (w, h, rgba) = raster::render(&huge);
    assert_eq!((w, h, rgba.len()), (1, 1, 4));
}
