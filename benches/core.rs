//! Core benchmarks. No GPUI: they time what the app controls between the PTY and the paint.
//! Run `cargo bench --bench core` (release profile, thin LTO). Numbers print as a table.
#![allow(dead_code, unused_imports)]
#[path = "../src/terminal.rs"]
mod terminal;

use std::time::{Duration, Instant};
use terminal::{Core, Msg, SpawnSpec};

fn spec(program: &str, args: &[&str], cols: u16, rows: u16) -> SpawnSpec {
    SpawnSpec {
        program: program.into(),
        args: args.iter().map(|s| s.to_string()).collect(),
        cwd: std::env::temp_dir(),
        env: vec![],
        cols,
        rows,
    }
}

fn pct(v: &mut [Duration], p: f64) -> Duration {
    v.sort();
    v[((v.len() as f64 - 1.0) * p).round() as usize]
}

fn us(d: Duration) -> String {
    format!("{:>9.1} µs", d.as_secs_f64() * 1e6)
}

/// Key write -> tty echo -> VT parse -> UI wakeup, i.e. everything before the paint.
fn echo_latency() {
    let (core, rx) = Core::spawn(&spec("/bin/cat", &[], 120, 40)).unwrap();
    let wait = |rx: &terminal::EventReceiver| loop {
        if matches!(rx.recv_blocking(), Ok(Msg::Wakeup)) {
            return;
        }
    };
    for _ in 0..50 {
        core.write(b"w");
        wait(&rx);
        core.take_dirty();
    }
    let mut v = Vec::new();
    for _ in 0..2000 {
        let t = Instant::now();
        core.write(b"x");
        wait(&rx);
        v.push(t.elapsed());
        core.take_dirty();
    }
    println!(
        "keystroke -> parsed + wakeup   p50 {}   p99 {}   max {}",
        us(pct(&mut v, 0.5)),
        us(pct(&mut v, 0.99)),
        us(pct(&mut v, 1.0))
    );
    core.kill();
}

/// The UI-thread cost of `Core::write` alone (what a key press pays before returning).
fn write_cost() {
    let (core, _rx) = Core::spawn(&spec("/bin/cat", &[], 120, 40)).unwrap();
    let mut v = Vec::new();
    for _ in 0..5000 {
        let t = Instant::now();
        core.write(b"x");
        v.push(t.elapsed());
    }
    println!(
        "Core::write (UI thread)        p50 {}   p99 {}   max {}",
        us(pct(&mut v, 0.5)),
        us(pct(&mut v, 0.99)),
        us(pct(&mut v, 1.0))
    );
    // A 4 MiB paste into a child that never reads must not block the caller.
    let (stuck, _r) = Core::spawn(&spec("/bin/sleep", &["5"], 120, 40)).unwrap();
    let big = vec![b'a'; 4 << 20];
    let t = Instant::now();
    stuck.write(&big);
    println!("4 MiB write, child not reading {}", us(t.elapsed()));
    stuck.kill();
    core.kill();
}

fn throughput() {
    // Pre-generate the text so only the PTY + VT path is timed (no `tr | fold` in the loop).
    let path = std::env::temp_dir().join("foyer-bench-vt.txt");
    let line = format!(
        "{}\n",
        "the quick brown fox \x1b[32mjumps\x1b[0m over the lazy dog ".repeat(2)
    );
    let n = 32usize << 20;
    std::fs::write(&path, line.repeat(n / line.len())).unwrap();
    let n = n / line.len() * line.len();
    let (core, rx) = Core::spawn(&spec("/bin/cat", &[path.to_str().unwrap()], 120, 40)).unwrap();
    let t = Instant::now();
    while let Ok(m) = rx.recv_blocking() {
        match m {
            Msg::Exited(_) => break,
            Msg::Wakeup => core.take_dirty(),
            _ => {}
        }
    }
    let s = t.elapsed().as_secs_f64();
    std::fs::remove_file(&path).ok();
    println!(
        "PTY+VT throughput (cat file)   {:.0} MB/s ({} MiB in {:.2}s)",
        n as f64 / s / 1e6,
        n >> 20,
        s
    );
}

/// What a frame costs under the term lock: walking every visible cell.
fn grid_walk() {
    let (core, rx) = Core::spawn(&spec("/bin/sh", &["-c", "seq 1 200000"], 200, 50)).unwrap();
    while let Ok(m) = rx.recv_blocking() {
        if matches!(m, Msg::Exited(_)) {
            break;
        }
    }
    std::thread::sleep(Duration::from_millis(100));
    let mut v = Vec::new();
    for _ in 0..500 {
        let t = Instant::now();
        let n = core.with_term(|t| {
            let c = t.renderable_content();
            c.display_iter.filter(|i| i.cell.c != ' ').count()
        });
        std::hint::black_box(n);
        v.push(t.elapsed());
    }
    println!(
        "grid walk 200x50 (lock held)   p50 {}   p99 {}",
        us(pct(&mut v, 0.5)),
        us(pct(&mut v, 0.99))
    );
    let mut v = Vec::new();
    for _ in 0..20 {
        let t = Instant::now();
        std::hint::black_box(core.search("99"));
        v.push(t.elapsed());
    }
    println!(
        "search 10k-line scrollback     p50 {}   p99 {}",
        us(pct(&mut v, 0.5)),
        us(pct(&mut v, 0.99))
    );
}

fn main() {
    println!(
        "AETHER Foyer core benchmarks ({} build)",
        if cfg!(debug_assertions) {
            "DEBUG"
        } else {
            "release"
        }
    );
    echo_latency();
    write_cost();
    grid_walk();
    throughput();
}
