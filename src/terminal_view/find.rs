use super::*;

/// The find bar of one terminal: what was typed and what it matches in the scrollback.
pub(super) struct FindState {
    pub(super) input: Entity<InputState>,
    query: String,
    pub(super) matches: Rc<Vec<Match>>,
    pub(super) current: Option<usize>,
    _subs: Vec<Subscription>,
    refresh: Option<Task<()>>,
}

impl TerminalView {
    /// Coalesce output into at most one search per interval, with a trailing refresh.
    /// No task exists while Find is closed or output is idle.
    pub(super) fn schedule_find(&mut self, cx: &mut Context<Self>) {
        let Some(find) = self.find.as_mut() else {
            return;
        };
        if find.refresh.is_some() || find.input.read(cx).value().is_empty() {
            return;
        }
        find.refresh = Some(cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(std::time::Duration::from_millis(150))
                .await;
            this.update(cx, |this, cx| {
                if let Some(find) = this.find.as_mut() {
                    find.refresh.take();
                }
                this.refind(false, cx);
            })
            .ok();
        }));
    }

    #[cfg(test)]
    pub fn find_refresh_pending(&self) -> bool {
        self.find
            .as_ref()
            .is_some_and(|find| find.refresh.is_some())
    }

    /// (position of the current match, number of matches) while the find bar is open.
    #[cfg(test)]
    pub fn find_status(&self) -> Option<(Option<usize>, usize)> {
        self.find.as_ref().map(|f| (f.current, f.matches.len()))
    }

    /// Opens the find bar (or refocuses it), seeded with a one-line selection.
    pub fn open_find(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.find.is_none() {
            let input = cx.new(|cx| InputState::new(window, cx).placeholder("Find in scrollback"));
            let subs = vec![
                cx.subscribe_in(&input, window, |this, _, event, _, cx| match event {
                    InputEvent::Change => this.refind(true, cx),
                    InputEvent::PressEnter { shift, .. } => {
                        this.find_step(if *shift { -1 } else { 1 }, cx)
                    }
                    _ => {}
                }),
            ];
            self.find = Some(FindState {
                input,
                query: String::new(),
                matches: Rc::default(),
                current: None,
                _subs: subs,
                refresh: None,
            });
            if let Some(text) = self
                .core
                .with_term(|t| t.selection_to_string())
                .filter(|t| !t.is_empty() && !t.contains('\n'))
            {
                self.find
                    .as_ref()
                    .unwrap()
                    .input
                    .update(cx, |i, cx| i.set_value(text, window, cx));
            }
            self.refind(true, cx);
        }
        let input = self.find.as_ref().unwrap().input.clone();
        window.defer(cx, move |window, cx| {
            input.update(cx, |i, cx| i.focus(window, cx))
        });
        cx.notify();
    }

    pub fn close_find(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.find.take().is_some() {
            window.focus(&self.focus, cx);
            cx.notify();
        }
    }

    /// Searches again. With `jump`, lands on the match nearest the top of the view.
    pub(super) fn refind(&mut self, jump: bool, cx: &mut Context<Self>) {
        let Some(find) = self.find.as_mut() else {
            return;
        };
        if jump {
            // Editing the query already searches the latest grid synchronously.
            find.refresh.take();
        }
        let query = find.input.read(cx).value().to_string();
        // Only a different query moves the current match; the same one just refreshes the list.
        let jump = jump && query != find.query;
        let matches = self.core.search(&query);
        find.query = query;
        let top = -(self.core.with_term(|t| t.grid().display_offset()) as i32);
        find.current = if matches.is_empty() {
            None
        } else if jump || find.current.is_none() {
            Some(
                matches
                    .iter()
                    .position(|m| m.line >= top)
                    .unwrap_or(matches.len() - 1),
            )
        } else {
            find.current.map(|c| c.min(matches.len() - 1))
        };
        find.matches = Rc::new(matches);
        if let (true, Some(i)) = (jump, find.current) {
            self.core.reveal(find.matches[i].line);
        }
        cx.notify();
    }

    pub fn find_step(&mut self, delta: isize, cx: &mut Context<Self>) {
        let Some(find) = self.find.as_mut() else {
            return;
        };
        let n = find.matches.len() as isize;
        if n == 0 {
            return;
        }
        let next = (find.current.map_or(0, |c| c as isize) + delta).rem_euclid(n) as usize;
        find.current = Some(next);
        self.core.reveal(find.matches[next].line);
        cx.notify();
    }
}

impl TerminalView {
    /// A small floating bar in the pane's corner: it takes no room from the terminal.
    pub(super) fn render_find(
        &self,
        f: &FindState,
        theme: &UiTheme,
        cx: &mut Context<Self>,
    ) -> gpui_kit::AnyElement {
        let c = &theme.colors;
        let n = f.matches.len();
        let count: SharedString = match (f.current, n) {
            _ if f.input.read(cx).value().is_empty() => "".into(),
            (Some(i), n) if n >= crate::terminal::MAX_MATCHES => {
                format!("{} of {n}+", i + 1).into()
            }
            (Some(i), n) => format!("{} of {n}", i + 1).into(),
            _ => "No results".into(),
        };
        let step = |id: &'static str,
                    icon: HugeIcon,
                    label: &'static str,
                    delta: isize,
                    cx: &mut Context<Self>| {
            div()
                .id(id)
                .flex()
                .items_center()
                .justify_center()
                .size(px(24.))
                .flex_none()
                .rounded(px(6.))
                .cursor_pointer()
                .hover(|s| s.bg(c.accent))
                .aria_label(label)
                .on_click(cx.listener(move |this, _, _, cx| this.find_step(delta, cx)))
                .child(hugeicon(icon).size(px(14.)).text_color(c.muted_foreground))
        };
        div()
            .id("terminal-find")
            .absolute()
            .top(px(8.))
            .right(px(16.))
            .flex()
            .items_center()
            .gap(px(2.))
            .pl(px(2.))
            .pr(px(4.))
            .py(px(3.))
            .rounded(px(10.))
            .bg(c.popover)
            .border_1()
            .border_color(c.border)
            .shadow_md()
            .text_size(theme.text(12.))
            // Clicks here must not pull the keyboard back to the terminal.
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(
                Input::new(&f.input)
                    .aria_label("Find in scrollback")
                    .bordered(false)
                    .w(px(170.))
                    .h(px(26.)),
            )
            .child(
                div()
                    .min_w(px(58.))
                    .text_color(c.muted_foreground)
                    .child(count),
            )
            .child(step(
                "find-prev",
                HugeIcon::ChevronUp,
                "Previous match",
                -1,
                cx,
            ))
            .child(step(
                "find-next",
                HugeIcon::ChevronDown,
                "Next match",
                1,
                cx,
            ))
            .child(
                div()
                    .id("find-close")
                    .flex()
                    .items_center()
                    .justify_center()
                    .size(px(24.))
                    .flex_none()
                    .rounded(px(6.))
                    .cursor_pointer()
                    .hover(|s| s.bg(c.accent))
                    .aria_label("Close find")
                    .on_click(cx.listener(|this, _, window, cx| this.close_find(window, cx)))
                    .child(
                        hugeicon(HugeIcon::X)
                            .size(px(14.))
                            .text_color(c.muted_foreground),
                    ),
            )
            .into_any_element()
    }
}
