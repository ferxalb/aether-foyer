use super::super::palette::{ANSI_DARK, hsla, rgb};
use super::*;
use crate::terminal::SpawnSpec;

#[test]
fn combining_marks_stay_with_their_base_cell() {
    // "e" + U+0301 (combining acute), then a plain "x".
    let (core, _rx) = Core::spawn(&SpawnSpec {
        program: crate::terminal::posix_sh().into(),
        args: vec!["-c".into(), "printf 'e\\314\\201x\\r\\n'".into()],
        cwd: std::env::temp_dir(),
        env: Vec::new(),
        cols: 20,
        rows: 4,
    })
    .unwrap();
    let start = Instant::now();
    while !core.text().contains('x') {
        assert!(start.elapsed().as_secs() < 10, "no output");
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    let pal = Palette {
        fg: hsla(rgb(1, 2, 3)),
        bg: hsla(rgb(9, 9, 9)),
        cursor: hsla(rgb(1, 2, 3)),
        selection: hsla(rgb(0, 0, 255)),
        find: hsla(rgb(255, 255, 0)),
        find_current: hsla(rgb(255, 128, 0)),
        ansi: ANSI_DARK,
    };
    let snap = snapshot(&core, &pal, false, &Highlights::default());
    let first = &snap.cells[0];
    assert_eq!(first.ch, 'e');
    assert_eq!(first.marks.as_deref(), Some(&['\u{301}'][..]));
    assert!(snap.cells[1].marks.is_none(), "the next cell has no mark");
}
