//! The composer's approval switch, in Agent mode: Ask (approve each edit and command) or Auto
//! (fixed local rules in `harness::auto` approve the safe ones; risky ones still ask). The
//! choice applies to turns started after it and is saved with the configuration.

use gpui_kit::{Context, InteractiveElement as _, ParentElement as _, div};

use super::WorkSurface;
use crate::ui::tabs::{Tab, Tabs, TabsSize};
use crate::work::composer::Mode;

const ASK: &str = "Ask";
const AUTO: &str = "Auto";

impl WorkSurface {
    pub(super) fn auto_switch(&self, cx: &mut Context<Self>) -> Option<gpui_kit::Div> {
        if self.mode != Mode::Instruct {
            return None;
        }
        let weak = cx.entity().downgrade();
        let selected = if crate::harness::auto::enabled() {
            AUTO
        } else {
            ASK
        };
        let tabs = Tabs::new("work-approvals")
            .size(TabsSize::Sm)
            .aria_label("Approvals")
            .selected(selected)
            .item(Tab::new("work-approvals-ask", ASK, ASK))
            .item(Tab::new("work-approvals-auto", AUTO, AUTO))
            .on_change(move |value, _, cx| {
                crate::harness::auto::set_enabled(value.as_ref() == AUTO);
                weak.update(cx, |_, cx| cx.notify()).ok();
            });
        Some(div().debug_selector(|| "work-approvals".into()).child(tabs))
    }
}

#[cfg(test)]
mod tests {
    use gpui_kit::{TestAppContext, point};

    use super::super::super::test_support::draw;
    use super::super::tests::{MODE_KEY, work, work_project};

    /// Through real clicks on the rendered switch: Auto turns auto mode on, the saved
    /// configuration records it, and Ask turns it off again.
    #[gpui_kit::test]
    fn clicking_the_switch_turns_auto_mode_on_and_off(cx: &mut TestAppContext) {
        let (view, cx, _dir) = work_project(cx, "auto-switch");
        crate::harness::auto::set_enabled(false);
        if work(&view, cx).read_with(cx, |w, _| w.mode) != crate::work::composer::Mode::Instruct {
            cx.simulate_keystrokes(MODE_KEY);
            draw(cx);
        }
        let bounds = cx.debug_bounds("work-approvals").expect("switch on screen");
        let auto = point(bounds.right() - bounds.size.width / 4., bounds.center().y);
        cx.simulate_click(auto, Default::default());
        draw(cx);
        assert!(crate::harness::auto::enabled());
        assert!(view.read_with(cx, |w, _| w.snapshot().work_auto));
        let ask = point(bounds.left() + bounds.size.width / 4., bounds.center().y);
        cx.simulate_click(ask, Default::default());
        draw(cx);
        assert!(!crate::harness::auto::enabled());
    }
}
