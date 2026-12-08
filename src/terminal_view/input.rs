use super::*;

impl TerminalView {
    pub(super) fn mode(&self) -> TermMode {
        self.core.with_term(|t| *t.mode())
    }

    pub(super) fn focus_report(&self, focused: bool) {
        if self.mode().contains(TermMode::FOCUS_IN_OUT) {
            self.core.write(if focused { b"\x1b[I" } else { b"\x1b[O" });
        }
    }

    /// Sends typed input, jumping back to the live screen first like any terminal.
    pub(super) fn send(&mut self, bytes: &[u8], cx: &mut Context<Self>) {
        if self.exited.is_some() {
            return;
        }
        self.core.with_term(|t| {
            if t.grid().display_offset() > 0 {
                t.scroll_display(Scroll::Bottom);
            }
            t.selection = None;
        });
        if !self.core.write(bytes) {
            self.input_notice(
                "Input was not sent: this session is busy. Try again when it is ready.",
                cx,
            );
        }
        cx.notify();
    }

    /// ⌘K: wipes the visible screen and the scrollback, then asks the program to redraw (Ctrl-L).
    pub fn clear_screen(&mut self, cx: &mut Context<Self>) {
        self.core.with_term(|t| t.grid_mut().clear_history());
        self.send(b"\x0c", cx);
    }

    pub fn paste(&mut self, cx: &mut Context<Self>) {
        if let Some(item) = cx.read_from_clipboard() {
            // Files and images win over the text entry (a copied file also carries its name).
            if self.paste_attachment(&item, cx) {
                return;
            }
        }
        match cx.read_from_clipboard() {
            None => self.input_notice(
                "Nothing was pasted: the clipboard has no text, image or file this app can read.",
                cx,
            ),
            Some(item) if item.text().is_none() => self.input_notice(
                "Nothing was pasted: the clipboard has no text, and its image or file could not be read.",
                cx,
            ),
            Some(_) => {}
        }
        if let Some(text) = cx.read_from_clipboard().and_then(|c| c.text()) {
            // Check before normalization allocates additional copies. Reserve bracket markers.
            if text.len() > crate::terminal::MAX_INPUT_BYTES - 12 {
                self.input_notice("Paste was not sent: it exceeds 8 MiB. Attach a file to the agent or paste a smaller section.", cx);
                return;
            }
            let bytes = paste_bytes(&text, self.mode());
            self.send(&bytes, cx);
        }
    }

    /// Copied files paste as shell-quoted paths. An image is saved to a temporary file and its
    /// path is pasted, which agent CLIs (Claude Code, Codex) attach as an image.
    fn paste_attachment(&mut self, item: &ClipboardItem, cx: &mut Context<Self>) -> bool {
        let mut paths: Vec<String> = Vec::new();
        let mut image = None;
        for e in item.entries() {
            match e {
                ClipboardEntry::ExternalPaths(p) => {
                    paths.extend(p.paths().iter().map(|p| p.to_string_lossy().into_owned()))
                }
                ClipboardEntry::Image(i) => image = Some(i),
                _ => {}
            }
        }
        if paths.is_empty() {
            if item.text().is_some() {
                return false;
            }
            let Some(img) = image else { return false };
            match save_pasted_image(img) {
                Some(p) => paths.push(p),
                None => {
                    self.input_notice("Image was not pasted: it could not be saved.", cx);
                    return true;
                }
            }
        }
        self.paste_paths(&paths, cx);
        true
    }

    /// Pastes file paths shell-quoted, as a drop or a copied file does.
    pub fn paste_paths(&mut self, paths: &[String], cx: &mut Context<Self>) {
        let quoted: Vec<String> = paths
            .iter()
            .map(|p| format!("'{}'", p.replace('\'', "'\\''")))
            .collect();
        let bytes = paste_bytes(&format!("{} ", quoted.join(" ")), self.mode());
        self.send(&bytes, cx);
    }

    pub fn copy_selection(&mut self, cx: &mut Context<Self>) -> bool {
        match self
            .core
            .with_term(|t| t.selection_to_string())
            .filter(|s| !s.is_empty())
        {
            Some(text) => {
                cx.write_to_clipboard(ClipboardItem::new_string(text));
                true
            }
            None => false,
        }
    }

    pub fn has_selection(&self) -> bool {
        self.core
            .with_term(|t| t.selection_to_string().is_some_and(|s| !s.is_empty()))
    }

    pub(super) fn on_key_down(
        &mut self,
        ev: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let ks = &ev.keystroke;
        let m = ks.modifiers;
        if !self.focus.is_focused(window) {
            // The key came from the find bar inside this view: it is not terminal input.
            if self.find.is_some() && ks.key == "escape" {
                self.close_find(window, cx);
                cx.stop_propagation();
            }
            return;
        }
        if self.find.is_some() && ks.key == "escape" && !m.platform {
            self.close_find(window, cx);
            cx.stop_propagation();
            return;
        }
        // ⌘C/⌘V on macOS; Ctrl-Shift-C/V elsewhere so Ctrl-C still interrupts.
        let chord = if cfg!(target_os = "macos") {
            m.platform && !m.shift
        } else {
            m.control && m.shift
        };
        if chord && (ks.key == "c" || ks.key == "v") {
            if ks.key == "c" {
                self.copy_selection(cx);
            } else {
                self.paste(cx);
            }
            cx.stop_propagation();
            return;
        }
        if let Some(bytes) = keys::key_bytes_with_caps(ks, self.mode(), window.capslock().on) {
            self.send(&bytes, cx);
            cx.stop_propagation();
        }
    }

    pub(super) fn cell_at(&self, pos: Point<Pixels>) -> (usize, usize, Side) {
        let l = self.layout.get();
        let x = (f32::from(pos.x) - f32::from(l.origin.x)).max(0.);
        let y = (f32::from(pos.y) - f32::from(l.origin.y)).max(0.);
        let col = ((x / l.cell_w.max(1.)) as usize).min(l.cols.saturating_sub(1));
        let row = ((y / l.cell_h.max(1.)) as usize).min(l.rows.saturating_sub(1));
        let side = if x % l.cell_w.max(1.) < l.cell_w / 2. {
            Side::Left
        } else {
            Side::Right
        };
        (col, row, side)
    }

    pub(super) fn reporting(&self, shift: bool) -> bool {
        !shift && self.mode().intersects(TermMode::MOUSE_MODE)
    }

    pub(super) fn mouse_mods(m: gpui_kit::Modifiers) -> u8 {
        4 * m.shift as u8 + 8 * m.alt as u8 + 16 * m.control as u8
    }

    pub(super) fn on_mouse_down(
        &mut self,
        ev: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        window.focus(&self.focus, cx);
        let (col, row, side) = self.cell_at(ev.position);
        if self.reporting(ev.modifiers.shift) {
            let b = match ev.button {
                MouseButton::Left => 0,
                MouseButton::Middle => 1,
                MouseButton::Right => 2,
                _ => return,
            };
            self.drag_button = Some(ev.button);
            if let Some(r) = mouse_report(
                b + Self::mouse_mods(ev.modifiers),
                col,
                row,
                false,
                self.mode(),
            ) {
                self.core.write(&r);
            }
            return;
        }
        if ev.button != MouseButton::Left {
            return;
        }
        self.clicks = if self.clicks.0.elapsed().as_millis() < 400 {
            (Instant::now(), self.clicks.1 % 3 + 1)
        } else {
            (Instant::now(), 1)
        };
        let ty = match self.clicks.1 {
            2 => SelectionType::Semantic,
            3 => SelectionType::Lines,
            _ => SelectionType::Simple,
        };
        self.core.with_term(|t| {
            let p = GridPoint::new(
                Line(row as i32 - t.grid().display_offset() as i32),
                Column(col),
            );
            t.selection = Some(Selection::new(ty, p, side));
        });
        self.selecting = true;
        cx.notify();
    }

    pub(super) fn on_mouse_move(
        &mut self,
        ev: &MouseMoveEvent,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (col, row, side) = self.cell_at(ev.position);
        if self.reporting(ev.modifiers.shift) {
            let mode = self.mode();
            let wants = mode.contains(TermMode::MOUSE_MOTION)
                || (mode.contains(TermMode::MOUSE_DRAG) && self.drag_button.is_some());
            if wants {
                let b = match self.drag_button {
                    Some(MouseButton::Left) => 0,
                    Some(MouseButton::Middle) => 1,
                    Some(MouseButton::Right) => 2,
                    _ => 3,
                };
                if let Some(r) = mouse_report(
                    32 + b + Self::mouse_mods(ev.modifiers),
                    col,
                    row,
                    false,
                    mode,
                ) {
                    self.core.write(&r);
                }
            }
            return;
        }
        if self.selecting && ev.pressed_button == Some(MouseButton::Left) {
            self.core.with_term(|t| {
                let off = t.grid().display_offset() as i32;
                if let Some(s) = t.selection.as_mut() {
                    s.update(GridPoint::new(Line(row as i32 - off), Column(col)), side);
                }
            });
            cx.notify();
        }
    }

    pub(super) fn on_mouse_up(
        &mut self,
        ev: &MouseUpEvent,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (col, row, _) = self.cell_at(ev.position);
        if let Some(button) = self.drag_button.take() {
            if self.reporting(ev.modifiers.shift) {
                let b = match button {
                    MouseButton::Left => 0,
                    MouseButton::Middle => 1,
                    _ => 2,
                };
                if let Some(r) = mouse_report(
                    b + Self::mouse_mods(ev.modifiers),
                    col,
                    row,
                    true,
                    self.mode(),
                ) {
                    self.core.write(&r);
                }
                return;
            }
        }
        if self.selecting {
            self.selecting = false;
            // A click without a drag leaves no selection behind.
            if self.clicks.1 == 1 && !self.has_selection() {
                self.core.with_term(|t| t.selection = None);
            }
            cx.notify();
        }
    }

    pub(super) fn on_scroll(&mut self, ev: &ScrollEvent, _: &mut Window, cx: &mut Context<Self>) {
        let l = self.layout.get();
        let dy = f32::from(ev.delta.pixel_delta(px(l.cell_h.max(1.))).y);
        self.scroll_remainder += dy / l.cell_h.max(1.);
        let lines = self.scroll_remainder.trunc() as i32;
        if lines == 0 {
            return;
        }
        self.scroll_remainder -= lines as f32;
        let mode = self.mode();
        let (col, row, _) = self.cell_at(ev.position);
        if self.reporting(ev.modifiers.shift) {
            // Wheel up is button 64, down 65; positive `lines` scrolls toward history (up).
            let b = if lines > 0 { 64 } else { 65 } + Self::mouse_mods(ev.modifiers);
            for _ in 0..lines.unsigned_abs() {
                if let Some(r) = mouse_report(b, col, row, false, mode) {
                    self.core.write(&r);
                }
            }
        } else if mode.contains(TermMode::ALT_SCREEN) && mode.contains(TermMode::ALTERNATE_SCROLL) {
            let key = match (lines > 0, mode.contains(TermMode::APP_CURSOR)) {
                (true, true) => "\x1bOA",
                (true, false) => "\x1b[A",
                (false, true) => "\x1bOB",
                (false, false) => "\x1b[B",
            };
            for _ in 0..lines.unsigned_abs() {
                self.core.write(key.as_bytes());
            }
        } else {
            self.core
                .with_term(|t| t.scroll_display(Scroll::Delta(lines)));
            cx.notify();
        }
    }
}

/// Writes a clipboard image under the temp folder (owner-only) and returns its path.
fn save_pasted_image(img: &gpui_kit::Image) -> Option<String> {
    let dir = std::env::temp_dir().join("aether-foyer-paste");
    create_private_dir(&dir)?;
    let path = dir.join(format!("image-{:016x}.{}", img.id, img.format.extension()));
    let mut f = create_private_file(&path)?;
    std::io::Write::write_all(&mut f, &img.bytes).ok()?;
    Some(path.to_string_lossy().into_owned())
}

/// Owner-only folder on Unix; the per-user temp folder is already private elsewhere.
#[cfg(unix)]
fn create_private_dir(dir: &std::path::Path) -> Option<()> {
    use std::os::unix::fs::DirBuilderExt;
    std::fs::DirBuilder::new()
        .mode(0o700)
        .recursive(true)
        .create(dir)
        .ok()
}

#[cfg(not(unix))]
fn create_private_dir(dir: &std::path::Path) -> Option<()> {
    std::fs::create_dir_all(dir).ok()
}

/// Owner-only file on Unix (truncated if it exists).
#[cfg(unix)]
fn create_private_file(path: &std::path::Path) -> Option<std::fs::File> {
    use std::os::unix::fs::OpenOptionsExt;
    std::fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .open(path)
        .ok()
}

#[cfg(not(unix))]
fn create_private_file(path: &std::path::Path) -> Option<std::fs::File> {
    std::fs::File::create(path).ok()
}
