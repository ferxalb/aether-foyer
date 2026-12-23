use super::*;

impl Render for TerminalView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = UiTheme::read(cx).clone();
        let pal = Palette::from_theme(&theme);
        self.palette.set(Some(pal.clone()));
        let focused = self.focus.is_focused(window);
        let family = theme.fonts.mono.clone();
        let (core, layout) = (self.core.clone(), self.layout.clone());
        let hl = self
            .find
            .as_ref()
            .map(|f| Highlights {
                matches: f.matches.clone(),
                current: f.current,
            })
            .unwrap_or_default();
        let target = PaintTarget {
            core: self.core.clone(),
            pal: pal.clone(),
            focused,
            hl,
            family: family.clone(),
            scratch: self.paint_scratch.clone(),
        };

        let grid = canvas(
            move |bounds, window, cx| {
                // Measure the cell from the real font, then fit the PTY to the pane.
                let ts = window.text_system();
                let font_id = ts.resolve_font(&font(family.clone()));
                let size = px(FONT_SIZE);
                let cell_w = ts
                    .advance(font_id, size, 'm')
                    .map(|s| f32::from(s.width))
                    .unwrap_or(8.)
                    .max(1.);
                let cell_h = (f32::from(ts.ascent(font_id, size))
                    + f32::from(ts.descent(font_id, size)).abs())
                .ceil()
                .max(1.)
                    + 2.;
                let cols = (f32::from(bounds.size.width) / cell_w).floor().max(2.) as usize;
                let rows = (f32::from(bounds.size.height) / cell_h).floor().max(1.) as usize;
                let l = Layout {
                    origin: bounds.origin,
                    cell_w,
                    cell_h,
                    cols,
                    rows,
                };
                layout.set(l);
                core.resize(cols as u16, rows as u16, cell_w as u16, cell_h as u16);
                let _ = cx;
                l
            },
            move |_, l, window, cx| {
                // Re-arm the wakeup before reading, so output that lands mid-paint schedules a frame.
                let sample = target.core.begin_paint();
                target.core.take_dirty();
                paint_grid(&target, l, window, cx);
                target.core.finish_paint(sample);
            },
        )
        .size_full();

        let exit_banner = self.exited.map(|e| {
            let c = &theme.colors;
            let msg: SharedString = if e.code == 0 {
                "Process exited".into()
            } else {
                format!("Process exited with code {}", e.code).into()
            };
            div()
                .flex()
                .items_center()
                .justify_between()
                .gap(px(12.))
                .px(px(12.))
                .py(px(6.))
                .border_t_1()
                .border_color(c.border)
                .bg(c.card)
                .text_size(theme.text(12.))
                .text_color(c.muted_foreground)
                .child(div().truncate().child(msg))
                .child(
                    div()
                        .flex()
                        .gap(px(8.))
                        .child(
                            crate::ui::button::Button::new("terminal-restart")
                                .variant(crate::ui::button::ButtonVariant::Outline)
                                .size(crate::ui::button::ButtonSize::Sm)
                                .label("Restart")
                                .on_click(
                                    cx.listener(|_, _, _, cx| cx.emit(TerminalEvent::Restart)),
                                ),
                        )
                        .child(
                            crate::ui::button::Button::new("terminal-close")
                                .variant(crate::ui::button::ButtonVariant::Ghost)
                                .size(crate::ui::button::ButtonSize::Sm)
                                .label("Close")
                                .on_click(cx.listener(|_, _, _, cx| cx.emit(TerminalEvent::Close))),
                        ),
                )
        });

        let find_bar = self.find.as_ref().map(|f| self.render_find(f, &theme, cx));

        div()
            .id("terminal")
            .key_context("Terminal")
            .track_focus(&self.focus)
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .bg(pal.bg)
            .on_action(cx.listener(|this, _: &Find, window, cx| this.open_find(window, cx)))
            .on_action(cx.listener(|this, _: &FindNext, _, cx| this.find_step(1, cx)))
            .on_action(cx.listener(|this, _: &FindPrev, _, cx| this.find_step(-1, cx)))
            .on_action(cx.listener(|this, _: &ClearTerminal, _, cx| this.clear_screen(cx)))
            .on_action(cx.listener(|this, _: &SendTab, _, cx| this.send(b"\t", cx)))
            .on_action(cx.listener(|this, _: &SendBackTab, _, cx| this.send(b"\x1b[Z", cx)))
            .on_drop(cx.listener(|this, paths: &ExternalPaths, window, cx| {
                window.focus(&this.focus, cx);
                let paths: Vec<String> = paths
                    .paths()
                    .iter()
                    .map(|p| p.to_string_lossy().into_owned())
                    .collect();
                this.paste_paths(&paths, cx);
            }))
            .on_key_down(cx.listener(Self::on_key_down))
            .on_mouse_down(MouseButton::Left, cx.listener(Self::on_mouse_down))
            .on_mouse_down(MouseButton::Middle, cx.listener(Self::on_mouse_down))
            .on_mouse_down(MouseButton::Right, cx.listener(Self::on_mouse_down))
            .on_mouse_move(cx.listener(Self::on_mouse_move))
            .on_mouse_up(MouseButton::Left, cx.listener(Self::on_mouse_up))
            .on_mouse_up(MouseButton::Middle, cx.listener(Self::on_mouse_up))
            .on_mouse_up(MouseButton::Right, cx.listener(Self::on_mouse_up))
            .on_mouse_up_out(MouseButton::Left, cx.listener(Self::on_mouse_up))
            .on_scroll(cx.listener(Self::on_scroll))
            .child(div().flex_1().min_h_0().px(px(10.)).py(px(8.)).child(grid))
            .children(self.render_notices(&theme, cx))
            .children(exit_banner)
            .children(find_bar)
    }
}
