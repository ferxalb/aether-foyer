//! The composer's attachment tray: the images waiting to go with the next instruction. State
//! and rules only; `attach_view.rs` draws it and wires paste, drop and the file picker.
//!
//! Every way in (paste, drop, picker) ends in [`Tray::add`], which validates the bytes as an
//! image (`work::image`), enforces the per-message limits, refuses a duplicate, and reports
//! why in a notice the user can read. Nothing is read from a path that is not a regular file
//! no larger than the limit, so a FIFO or a device cannot stall the interface. Attachments
//! never carry over to another project and are never sent without the user pressing Send.

use std::fs::File;
use std::io::Read as _;
use std::path::Path;

use gpui_kit::{ClipboardEntry, ClipboardItem, ImageFormat};

use crate::harness::images::Staged;
use crate::work::image::{self, MAX_BYTES, MAX_PER_TURN, MAX_TURN_BYTES};

#[derive(Default)]
pub(super) struct Tray {
    items: Vec<Staged>,
    notice: Option<String>,
}

/// File extensions that make a pasted or dropped path an attachment candidate. The bytes are
/// still validated by content; this only decides whether a paste is ours or ordinary text.
const EXTENSIONS: [&str; 5] = ["png", "jpg", "jpeg", "gif", "webp"];

pub(super) fn looks_like_image(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| EXTENSIONS.contains(&e.to_ascii_lowercase().as_str()))
}

/// The bytes of a user-chosen image file, bounded before and while reading.
pub(super) fn read_file(path: &Path) -> Result<Vec<u8>, String> {
    let meta = std::fs::metadata(path).map_err(|e| format!("cannot read the file: {e}"))?;
    if !meta.is_file() {
        return Err("it is not a regular file".into());
    }
    if meta.len() > MAX_BYTES as u64 {
        return Err(image::Refusal::TooLarge(meta.len() as usize).to_string());
    }
    let mut bytes = Vec::with_capacity(meta.len() as usize);
    File::open(path)
        .and_then(|f| f.take(MAX_BYTES as u64 + 1).read_to_end(&mut bytes))
        .map_err(|e| format!("cannot read the file: {e}"))?;
    Ok(bytes)
}

impl Tray {
    pub fn items(&self) -> &[Staged] {
        &self.items
    }

    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    pub fn notice(&self) -> Option<&str> {
        self.notice.as_deref()
    }

    pub fn say(&mut self, notice: impl Into<String>) {
        self.notice = Some(notice.into());
    }

    pub fn clear(&mut self) {
        self.items.clear();
        self.notice = None;
    }

    pub fn remove(&mut self, index: usize) {
        if index < self.items.len() {
            self.items.remove(index);
            self.notice = None;
        }
    }

    /// Adds one image. Returns whether it was added; if not, the notice says why.
    pub fn add(&mut self, name: &str, bytes: Vec<u8>) -> bool {
        match self.try_add(name, bytes) {
            Ok(()) => {
                self.notice = None;
                true
            }
            Err(why) => {
                self.notice = Some(why);
                false
            }
        }
    }

    fn try_add(&mut self, name: &str, bytes: Vec<u8>) -> Result<(), String> {
        let shown = image::display_name(name);
        let staged = Staged::new(name, bytes).map_err(|e| format!("{shown}: {e}"))?;
        if self.items.len() >= MAX_PER_TURN {
            return Err(format!("At most {MAX_PER_TURN} images go with one message."));
        }
        let held: usize = self.items.iter().map(|s| s.info.bytes).sum();
        if held + staged.info.bytes > MAX_TURN_BYTES {
            return Err(format!(
                "{shown}: the images of one message may total {} MB.",
                MAX_TURN_BYTES / (1024 * 1024)
            ));
        }
        if self
            .items
            .iter()
            .any(|s| s.info.sha256 == staged.info.sha256)
        {
            return Err(format!("{shown} is already attached."));
        }
        self.items.push(staged);
        Ok(())
    }

    pub fn add_file(&mut self, path: &Path) -> bool {
        let name = path.to_string_lossy();
        match read_file(path) {
            Ok(bytes) => self.add(&name, bytes),
            Err(why) => {
                self.notice = Some(format!("{}: {why}", image::display_name(&name)));
                false
            }
        }
    }

    /// Attaches what a paste carries. Returns whether the paste was ours (an image or an image
    /// file); anything else is left to be pasted as text.
    pub fn paste(&mut self, item: &ClipboardItem) -> bool {
        let mut ours = false;
        for entry in item.entries() {
            match entry {
                ClipboardEntry::Image(picture) => {
                    ours = true;
                    let name = format!("pasted-image.{}", extension(picture.format));
                    self.add(&name, picture.bytes.clone());
                }
                ClipboardEntry::ExternalPaths(paths) => {
                    for path in paths.paths().iter().filter(|p| looks_like_image(p)) {
                        ours = true;
                        self.add_file(path);
                    }
                }
                ClipboardEntry::String(_) => {}
            }
        }
        ours
    }

    /// Attaches dropped or chosen files; those that are not images say so.
    pub fn add_paths<'a>(&mut self, paths: impl IntoIterator<Item = &'a Path>) {
        for path in paths {
            self.add_file(path);
        }
    }
}

fn extension(format: ImageFormat) -> &'static str {
    match format {
        ImageFormat::Png => "png",
        ImageFormat::Jpeg => "jpg",
        ImageFormat::Webp => "webp",
        ImageFormat::Gif => "gif",
        _ => "img",
    }
}

#[cfg(test)]
#[path = "attach_tests.rs"]
mod tests;
