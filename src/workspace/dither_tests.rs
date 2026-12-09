//! Settings › Appearance › Ambient dither, through a real click on the switch, and the
//! configuration file it is saved in.

use super::test_support::*;
use super::*;
use crate::dither;
use gpui_kit::{TestAppContext, VisualTestContext};

fn click(cx: &mut VisualTestContext, selector: &'static str) {
    let bounds = cx
        .debug_bounds(selector)
        .unwrap_or_else(|| panic!("{selector} is not on screen"));
    cx.simulate_click(bounds.center(), Default::default());
    draw(cx);
}

#[gpui_kit::test]
fn the_switch_turns_the_dither_on_and_off_and_the_choice_is_saved(cx: &mut TestAppContext) {
    let _switch = dither::switch_lock();
    dither::apply(false, "horizon");
    let path = tmp("dither-setting").join("config");
    let (view, cx) = open(cx, Config::default(), Some(path.clone()));
    view.update(cx, |t, _| t.settings = Some(Section::Appearance));
    draw(cx);
    assert!(
        cx.debug_bounds("ambient-dither").is_some(),
        "the switch is on screen"
    );

    click(cx, "ambient-dither");
    let on = dither::enabled();
    view.update(cx, |t, _| t.save_now());
    let saved_on = Config::load(&path);

    click(cx, "ambient-dither");
    let off = !dither::enabled();
    view.update(cx, |t, _| t.save_now());
    let saved_off = Config::load(&path);

    assert!(
        on && saved_on.dither,
        "one click turns it on and it is saved"
    );
    assert!(
        off && !saved_off.dither,
        "a second click turns it off and it is saved"
    );
}

#[test]
fn the_configuration_keeps_the_pattern_and_ignores_unknown_ones() {
    let config = Config::parse("dither=1\ndither_pattern=aurora\n");
    assert!(config.dither);
    assert_eq!(config.dither_pattern, "aurora");
    let config = Config::parse("dither_pattern=sunset\n");
    assert!(!config.dither, "off by default");
    assert_eq!(
        config.dither_pattern, "horizon",
        "an unknown pattern keeps the default"
    );
    assert_eq!(Config::parse(&config.serialize()), config);
}
