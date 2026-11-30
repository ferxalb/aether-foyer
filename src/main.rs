mod agent;
mod config;
mod icons;
mod panes;
mod terminal;
mod terminal_view;
#[allow(unused_imports, dead_code)]
mod ui;
mod usage;
mod workspace;

use config::Config;
use gpui_kit::{Bounds, WindowBounds, WindowOptions, point, px, size};
use ui::theme::Appearance;
use ui::{
    app::{AppConfig, run},
    app_theme,
    title_bar::title_bar_options,
};
use workspace::Workspace;

pub static START: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();

fn main() {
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
    START.get_or_init(std::time::Instant::now);
    // Demo runs never read or write the user's configuration.
    let path = if std::env::var_os("AETHER_DEMO").is_some() {
        None
    } else {
        Config::default_path()
    };
    let config = path.as_deref().map(Config::load).unwrap_or_default();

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
        titlebar: Some(title_bar_options()),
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
    run(
        AppConfig::new("AETHER Foyer")
            .themes(app_theme::light(), app_theme::dark())
            .appearance(appearance)
            .window_options(options),
        move |window, cx| Workspace::new(config, path, window, cx),
    );
}
