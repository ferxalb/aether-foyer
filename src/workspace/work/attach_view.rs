//! The attachment tray on the composer: chips for the images waiting to go, the Attach button,
//! and the three ways in (paste, drop, file picker), all ending in `attach::Tray::add`.
//! Attachments belong to Agent mode: they are neither accepted nor shown in Shell mode.

use gpui_kit::{
    ClipboardItem, Context, ExternalPaths, InteractiveElement as _, ParentElement as _,
    PathPromptOptions, SharedString, Styled as _, div, px,
};

use super::{ProjectContext, WorkSurface};
use crate::harness::images::Staged;
use crate::ui::{
    button::{Button, ButtonSize, ButtonVariant},
    theme::UiTheme,
};
use crate::work::composer::Mode;

fn size_label(bytes: usize) -> String {
    if bytes >= 1024 * 1024 {
        format!("{:.1} MB", bytes as f64 / (1024.0 * 1024.0))
    } else {
        format!("{} KB", bytes.div_ceil(1024))
    }
}

impl WorkSurface {
    /// Handles a paste into the composer. True when it carried an image (the text paste is
    /// then skipped); only in Agent mode.
    pub(super) fn paste_attachments(&mut self, item: &ClipboardItem, cx: &mut Context<Self>) -> bool {
        if self.mode != Mode::Instruct {
            return false;
        }
        let ours = self.tray.paste(item);
        if ours {
            cx.notify();
        }
        ours
    }

    pub(super) fn drop_attachments(&mut self, paths: &ExternalPaths, cx: &mut Context<Self>) {
        if self.mode == Mode::Instruct {
            self.tray.add_paths(paths.paths().iter().map(|p| p.as_path()));
            cx.notify();
        }
    }

    pub(super) fn choose_images(&mut self, cx: &mut Context<Self>) {
        let rx = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: true,
            prompt: Some("Attach".into()),
        });
        cx.spawn(async move |this, cx| {
            if let Ok(Ok(Some(paths))) = rx.await {
                this.update(cx, |this, cx| {
                    this.tray.add_paths(paths.iter().map(|p| p.as_path()));
                    cx.notify();
                })
                .ok();
            }
        })
        .detach();
    }

    /// The images that go with the next instruction, if it can be sent. When it cannot (no
    /// agent set up, no folder, or a provider that takes no images), says why and returns
    /// `None`: the images are never dropped silently and nothing is sent without them.
    pub(super) fn images_to_send(&mut self, context: &ProjectContext) -> Option<Vec<Staged>> {
        if self.tray.is_empty() {
            return Some(Vec::new());
        }
        let accepts = self
            .provider
            .current()
            .is_some_and(|p| p.accepts_images());
        let why = if context.folder.is_none() {
            Some("The agent needs a project folder before it can take images.")
        } else if !self.provider.configured() {
            Some("Set up an agent in Settings › Agents to send images, or remove them.")
        } else if !accepts {
            Some("This provider does not take images. Remove them to send the instruction.")
        } else {
            None
        };
        match why {
            Some(why) => {
                self.tray.say(why);
                None
            }
            None => Some(self.tray.items().to_vec()),
        }
    }

    pub(super) fn attach_button(&self, cx: &mut Context<Self>) -> Option<Button> {
        (self.mode == Mode::Instruct).then(|| {
            Button::new("work-attach")
                .variant(ButtonVariant::Ghost)
                .size(ButtonSize::Sm)
                .aria_label("Attach images")
                .label("Attach")
                .on_click(cx.listener(|this, _, _, cx| this.choose_images(cx)))
        })
    }

    /// The chips and the tray's notice; `None` when there is nothing to show.
    pub(super) fn render_tray(
        &self,
        theme: &UiTheme,
        cx: &mut Context<Self>,
    ) -> Option<gpui_kit::Div> {
        if self.mode != Mode::Instruct || (self.tray.is_empty() && self.tray.notice().is_none()) {
            return None;
        }
        let chips = self.tray.items().iter().enumerate().map(|(i, s)| {
            let text: SharedString = format!(
                "{} · {}×{} · {}",
                s.name,
                s.info.width,
                s.info.height,
                size_label(s.info.bytes)
            )
            .into();
            div()
                .debug_selector(move || format!("attachment-{i}"))
                .flex()
                .items_center()
                .gap(theme.space(1.))
                .pl(theme.space(2.))
                .rounded(px(8.))
                .border_1()
                .border_color(theme.colors.border)
                .text_size(theme.text(12.))
                .child(div().max_w(px(280.)).truncate().child(text))
                .child(
                    Button::new(format!("attachment-remove-{i}"))
                        .variant(ButtonVariant::Ghost)
                        .size(ButtonSize::Xs)
                        .aria_label(format!("Remove {}", s.name))
                        .label("×")
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.tray.remove(i);
                            cx.notify();
                        })),
                )
        });
        let notice = self.tray.notice().map(|n| {
            div()
                .text_size(theme.text(12.))
                .text_color(theme.colors.destructive)
                .child(SharedString::from(n.to_string()))
        });
        Some(
            div()
                .flex()
                .flex_col()
                .gap(theme.space(1.))
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .gap(theme.space(1.))
                        .children(chips),
                )
                .children(notice),
        )
    }
}
