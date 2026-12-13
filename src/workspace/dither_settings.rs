//! Settings › Appearance: the ambient dither switch and its pattern. The preferences live in
//! `crate::dither` (process-wide, saved as `dither` and `dither_pattern`); the work surface
//! reads them when it renders an empty session.

use super::*;
use crate::dither::{self, Pattern};

type Row<'a> = &'a dyn Fn(SharedString, SharedString, gpui_kit::AnyElement) -> gpui_kit::Div;

impl Workspace {
    pub(in crate::workspace::root) fn dither_settings(
        &self,
        row: Row,
        cx: &mut Context<Self>,
    ) -> gpui_kit::Div {
        let on = dither::enabled();
        let switch = row(
            "Ambient dither".into(),
            "A quiet field of dots behind a new session's empty page. It is drawn once, never \
             animates, and never sits behind a session you are reading."
                .into(),
            div()
                .debug_selector(|| "ambient-dither".into())
                .child(
                    Switch::new("ambient-dither")
                        .aria_label("Ambient dither")
                        .checked(on)
                        .on_change(cx.listener(|this, value: &bool, _, cx| {
                            dither::set_enabled(*value);
                            this.work.update(cx, |_, cx| cx.notify());
                            cx.notify();
                        })),
                )
                .into_any_element(),
        );
        div()
            .child(switch)
            .children(on.then(|| self.dither_pattern_row(row, cx)))
    }

    fn dither_pattern_row(&self, row: Row, cx: &mut Context<Self>) -> gpui_kit::Div {
        let weak = cx.entity().downgrade();
        let tabs = Pattern::ALL.into_iter().fold(
            Tabs::new("dither-pattern")
                .aria_label("Dither pattern")
                .selected(dither::pattern().key()),
            |tabs, pattern| {
                tabs.item(Tab::new(
                    SharedString::from(format!("dither-tab-{}", pattern.key())),
                    pattern.key(),
                    pattern.label(),
                ))
            },
        );
        row(
            "Dither pattern".into(),
            "The picture drawn in the ambient dither, in the theme's own colors.".into(),
            tabs.on_change(move |value, _, cx| {
                if let Some(pattern) = Pattern::from_key(value.as_ref()) {
                    dither::set_pattern(pattern);
                    weak.update(cx, |this, cx| {
                        this.work.update(cx, |_, cx| cx.notify());
                        cx.notify();
                    })
                    .ok();
                }
            })
            .into_any_element(),
        )
    }
}
