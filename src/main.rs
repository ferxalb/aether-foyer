#![forbid(unsafe_code)]

mod agent;
mod agent_search;
mod config;
mod dither;
mod harness;
mod home;
mod icons;
mod onboarding;
mod panes;
mod startup;
mod terminal;
mod terminal_view;
#[cfg(test)]
mod test_script;
// Some error variants and helpers are exercised only by tests until the release pipeline
// publishes updates.
#[allow(dead_code)]
mod update;
#[allow(unused_imports, dead_code)]
mod ui;
mod usage;
mod window_chrome;
mod work;
mod workspace;

use config::Config;
use gpui_kit::{Bounds, WindowBounds, WindowOptions, point, px, size};
use ui::theme::Appearance;
use ui::{
    app::{AppConfig, run},
    app_theme,
};
use workspace::Workspace;

fn main() {
    if matches!(std::env::args().nth(1).as_deref(), Some("--version" | "-V")) {
        println!("aether-foyer {}", env!("CARGO_PKG_VERSION"));
        return;
    }
    // `--hook`: Claude Code lifecycle hook recorder; must stay silent and never open a window.
    if std::env::args().nth(1).as_deref() == Some("--hook") {
        agent::run_hook();
        return;
    }
    // `--statusline`: Claude Code status line recorder (opt-in usage adapter); also silent.
    if std::env::args().nth(1).as_deref() == Some("--statusline") {
        usage::claude::run_statusline();
        return;
    }
    // `--agent-eval [--live] [--json <file>]`: the agent evaluation harness; never opens a window.
    if std::env::args().nth(1).as_deref() == Some("--agent-eval") {
        let args: Vec<String> = std::env::args().skip(2).collect();
        std::process::exit(harness::eval::main(&args));
    }
    startup::begin();
    // Demo runs never read or write the user's configuration.
    let path = if std::env::var_os("AETHER_DEMO").is_some() {
        None
    } else {
        Config::default_path()
    };
    let config = path.as_deref().map(Config::load).unwrap_or_default();
    // The ambient dither switch is process-wide: restore it once here, at startup.
    dither::apply(config.dither, &config.dither_pattern);
    startup::mark("config loaded");

    let sane = |v: f32, lo: f32, hi: f32| v.is_finite() && (lo..=hi).contains(&v);
    let [x, y, w, h] = match config.window {
        Some([x, y, w, h])
            if sane(x, -4000., 8000.)
                && sane(y, 0., 5000.)
                && sane(w, 640., 8000.)
                && sane(h, 420., 5000.) =>
        {
            [x, y, w, h]
        }
        _ => [120., 80., 1180., 760.],
    };
    let options = WindowOptions {
        titlebar: Some(window_chrome::titlebar_options()),
        window_bounds: Some(WindowBounds::Windowed(Bounds {
            origin: point(px(x), px(y)),
            size: size(px(w), px(h)),
        })),
        window_min_size: Some(size(px(640.), px(420.))),
        ..Default::default()
    };
    let appearance = match config.appearance.as_str() {
        "light" => Appearance::Light,
        "system" => Appearance::System,
        _ => Appearance::Dark,
    };
    startup::mark("options built, entering run");
    run(
        AppConfig::new("AETHER Foyer")
            .themes(app_theme::light(), app_theme::dark())
            .appearance(appearance)
            .window_options(options),
        move |window, cx| Workspace::new(config, path, window, cx),
    );
}
