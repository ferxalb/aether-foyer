use gpui_kit::{
    AppContext as _, Context, Entity, InteractiveElement as _, ParentElement as _, Styled as _,
    div, px,
};

use super::WorkSurface;
use crate::icons::{HugeIcon, hugeicon};
use crate::ui::{
    button::{ButtonSize, ButtonVariant, style_button},
    menu::{Menu, MenuItem, MenuState},
    theme::UiTheme,
};
use crate::work::composer::Mode;

#[derive(PartialEq)]
struct ModelOptions {
    models: Vec<(String, &'static [&'static str])>,
    selected: String,
    effort: Option<String>,
}

pub(super) struct ModelMenu {
    state: Entity<MenuState>,
    options: Option<ModelOptions>,
}

impl ModelMenu {
    pub(super) fn new(cx: &mut Context<WorkSurface>) -> Self {
        Self {
            state: cx.new(|cx| MenuState::new([], cx).width(px(248.))),
            options: None,
        }
    }
}

impl WorkSurface {
    fn shows_model_menu(&self) -> bool {
        self.mode == Mode::Instruct
            && !self.provider.model.is_empty()
            && !self.provider.is_fixture()
    }

    pub(super) fn sync_model_menu(&mut self, cx: &mut Context<Self>) {
        let options = self.shows_model_menu().then(|| ModelOptions {
            models: self
                .provider
                .models()
                .into_iter()
                .map(|model| (model.to_owned(), self.provider.efforts_for(model)))
                .collect(),
            selected: self.provider.model.clone(),
            effort: self.provider.effective_effort().map(str::to_owned),
        });
        if self.model_menu.options == options {
            return;
        }
        let weak = cx.entity().downgrade();
        let items = options.as_ref().map(|options| {
            options
                .models
                .iter()
                .map(|(model, efforts)| {
                    let current = model == &options.selected;
                    let choices = std::iter::once(None)
                        .chain(efforts.iter().copied().map(Some))
                        .map(|effort| {
                            let weak = weak.clone();
                            let model = model.clone();
                            MenuItem::new(effort.unwrap_or("default"), effort_label(effort))
                                .radio(current && options.effort.as_deref() == effort)
                                .on_click(move |_, window, cx| {
                                    weak.update(cx, |this, cx| {
                                        this.provider.model.clone_from(&model);
                                        this.provider.effort = effort.map(str::to_owned);
                                        this.provider.save();
                                        this.after_provider_change(window, cx);
                                    })
                                    .ok();
                                })
                        });
                    let submenu =
                        std::iter::once(MenuItem::label("reasoning-effort", "Reasoning effort"))
                            .chain(choices);
                    let label = if current {
                        model_and_effort(model, options.effort.as_deref())
                    } else {
                        model_label(model)
                    };
                    MenuItem::submenu(model.clone(), label, submenu)
                })
                .collect::<Vec<_>>()
        });
        self.model_menu.options = options;
        self.model_menu.state.update(cx, |menu, cx| {
            menu.set_items(items.unwrap_or_default(), cx);
        });
    }

    pub(super) fn model_menu_trigger(&self, theme: &UiTheme) -> Option<gpui_kit::Div> {
        let options = self.model_menu.options.as_ref()?;
        let label = model_and_effort(&options.selected, options.effort.as_deref());
        let style = theme.clone();
        Some(
            div()
                .debug_selector(|| "work-model-menu".into())
                .flex_none()
                .max_w_full()
                .child(
                    Menu::new(
                        &self.model_menu.state,
                        format!("Model and reasoning effort, {label}"),
                    )
                    .trigger(
                        div()
                            .flex()
                            .items_center()
                            .min_w_0()
                            .gap(theme.space(2.))
                            .child(div().min_w_0().truncate().child(label))
                            .child(
                                hugeicon(HugeIcon::ChevronDown)
                                    .size(theme.space(3.))
                                    .flex_none(),
                            ),
                    )
                    .trigger_style_with(move |button| {
                        style_button(
                            button,
                            false,
                            ButtonVariant::Outline,
                            ButtonSize::Sm,
                            &style,
                        )
                    }),
                ),
        )
    }
}

fn model_and_effort(model: &str, effort: Option<&str>) -> String {
    format!("{} ({})", model_label(model), effort_label(effort))
}

fn effort_label(effort: Option<&str>) -> String {
    match effort {
        None => "Default".into(),
        Some("xhigh") => "Extra High".into(),
        Some(effort) => title_word(effort),
    }
}

fn model_label(model: &str) -> String {
    if let Some(slug) = model.strip_prefix("gpt-") {
        return format!(
            "GPT {}",
            slug.split('-')
                .map(title_word)
                .collect::<Vec<_>>()
                .join(" ")
        );
    }
    if let Some(slug) = model.strip_prefix("claude-")
        && let Some((family, version)) = slug.split_once('-')
        && version
            .split('-')
            .all(|part| !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit()))
    {
        return format!(
            "Claude {} {}",
            title_word(family),
            version.replace('-', ".")
        );
    }
    model.to_owned()
}

fn title_word(word: &str) -> String {
    let mut chars = word.chars();
    match chars.next() {
        Some(first) => format!("{}{}", first.to_uppercase(), chars.as_str()),
        None => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn model_labels_include_the_selected_reasoning_effort() {
        assert_eq!(
            model_and_effort("gpt-6-luna", Some("medium")),
            "GPT 6 Luna (Medium)"
        );
        assert_eq!(
            model_and_effort("gpt-5.4-mini", None),
            "GPT 5.4 Mini (Default)"
        );
        assert_eq!(
            model_and_effort("claude-opus-5-5", Some("xhigh")),
            "Claude Opus 5.5 (Extra High)"
        );
        assert_eq!(
            model_label("owner/custom-model:tag"),
            "owner/custom-model:tag"
        );
    }
}
