//! Images in the model's context. The log records only an image's identity and metadata
//! (`image.attached`); what a request sends is decided here, the same way live and after a
//! restore:
//!
//! * the newest [`MAX_IN_CONTEXT`] distinct images of the session are sent, as base64 `image`
//!   blocks in the canonical (Anthropic) shape that the OpenAI adapters translate;
//! * an older image is replaced by a note saying so, and one whose file is missing or no
//!   longer matches its hash by a note saying that, never by silence and never by unchecked
//!   bytes (`work::blobs` re-hashes on every read);
//! * an image is charged [`REQUEST_TOKENS`] against the context budget whatever its bytes
//!   would measure, so a megabyte of base64 never counts as a megabyte of text.
//!
//! The set is fixed when a turn starts, so every request of the turn sends the same bytes in
//! the same place and the provider's prompt cache stays valid.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use base64::Engine as _;
use serde_json::{Value, json};

use crate::work::blobs::Blobs;
use crate::work::image::{self, Format, Info, MAX_IN_CONTEXT, REQUEST_TOKENS};
use crate::work::turn::{ImageAttachment, Turn};

/// An image the user attached, validated and not yet recorded.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Staged {
    pub info: Info,
    pub name: String,
    pub data: Arc<Vec<u8>>,
}

impl Staged {
    /// Validates `bytes`; the name is reduced to a safe display name.
    pub fn new(name: &str, bytes: Vec<u8>) -> Result<Self, image::Refusal> {
        let info = image::inspect(&bytes)?;
        Ok(Self {
            info,
            name: image::display_name(name),
            data: Arc::new(bytes),
        })
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Slot {
    /// Base64 of the verified bytes.
    Data(Arc<str>),
    /// Older than the newest [`MAX_IN_CONTEXT`].
    Omitted,
    Unavailable(String),
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Images {
    slots: HashMap<String, Slot>,
}

fn encode(bytes: &[u8]) -> Arc<str> {
    base64::engine::general_purpose::STANDARD
        .encode(bytes)
        .into()
}

impl Images {
    /// What a turn sends: the newest images across `earlier` turns and the `staged` ones of
    /// the turn being started. `blobs` is `None` for a session with no store (then earlier
    /// images are unavailable, and say so).
    pub fn select<T: std::borrow::Borrow<Turn>>(
        blobs: Option<&Blobs>,
        earlier: &[T],
        staged: &[Staged],
    ) -> Self {
        let mut order: Vec<&str> = earlier
            .iter()
            .flat_map(|t| t.borrow().images.iter().map(|i| i.sha256.as_str()))
            .chain(staged.iter().map(|s| s.info.sha256.as_str()))
            .collect();
        // Newest first, each image once.
        order.reverse();
        let mut seen = HashSet::new();
        order.retain(|sha| seen.insert(*sha));
        let mut slots = HashMap::new();
        for (rank, sha) in order.into_iter().enumerate() {
            let slot = if rank >= MAX_IN_CONTEXT {
                Slot::Omitted
            } else if let Some(s) = staged.iter().find(|s| s.info.sha256 == sha) {
                Slot::Data(encode(&s.data))
            } else {
                Self::load(blobs, earlier, sha)
            };
            slots.insert(sha.to_string(), slot);
        }
        Self { slots }
    }

    fn load<T: std::borrow::Borrow<Turn>>(
        blobs: Option<&Blobs>,
        earlier: &[T],
        sha: &str,
    ) -> Slot {
        let Some(blobs) = blobs else {
            return Slot::Unavailable("this session has no image store".into());
        };
        let Some(recorded) = earlier
            .iter()
            .flat_map(|t| &t.borrow().images)
            .find(|i| i.sha256 == sha)
        else {
            return Slot::Unavailable("it is not in the record".into());
        };
        match blobs.get(sha, recorded.bytes as usize) {
            Ok(bytes) => Slot::Data(encode(&bytes)),
            Err(e) => Slot::Unavailable(e.to_string()),
        }
    }

    /// The opening blocks for `turn`'s images, in the order they were attached.
    pub fn blocks(&self, turn: &Turn) -> Vec<Value> {
        let total = turn.images.len();
        let mut out = Vec::with_capacity(total * 2);
        for (n, image) in turn.images.iter().enumerate() {
            let label = format!(
                "attached image {} of {total}: \"{}\", {}×{} px",
                n + 1,
                image.name,
                image.width,
                image.height
            );
            match self.slots.get(&image.sha256) {
                Some(Slot::Data(data)) => {
                    out.push(json!({ "type": "text", "text": format!("[Foyer: {label}]") }));
                    out.push(block(image, data));
                }
                Some(Slot::Omitted) => out.push(note(format!(
                    "{label} is not included: only the {MAX_IN_CONTEXT} most recent images are \
                     sent with a request"
                ))),
                Some(Slot::Unavailable(why)) => out.push(note(format!(
                    "{label} is unavailable ({why}). Say so if you need it"
                ))),
                None => out.push(note(format!("{label} was not loaded"))),
            }
        }
        out
    }
}

fn note(text: String) -> Value {
    json!({ "type": "text", "text": format!("[Foyer: {text}.]") })
}

fn block(image: &ImageAttachment, data: &str) -> Value {
    json!({
        "type": "image",
        "source": { "type": "base64", "media_type": image.media_type, "data": data },
    })
}

/// Whether a content block is an image in the canonical shape, and its media type and data.
pub fn image_parts(block: &Value) -> Option<(&str, &str)> {
    if block["type"] != "image" || block["source"]["type"] != "base64" {
        return None;
    }
    let media_type = block["source"]["media_type"].as_str()?;
    Format::from_media_type(media_type)?;
    Some((media_type, block["source"]["data"].as_str()?))
}

struct ByteCounter(usize);

impl std::io::Write for ByteCounter {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.0 += buf.len();
        Ok(buf.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// Serialized JSON byte length of `value` without allocating a `String`.
pub(super) fn serialized_len(value: &Value) -> usize {
    let mut counter = ByteCounter(0);
    if serde_json::to_writer(&mut counter, value).is_ok() {
        counter.0
    } else {
        0
    }
}

/// The serialized length of a message for the context estimate: its bytes, with each image's
/// base64 replaced by the length that [`REQUEST_TOKENS`] stands for (the estimator counts
/// three bytes per token).
pub fn wire_len(message: &Value) -> usize {
    let mut len = serialized_len(message);
    let charge = REQUEST_TOKENS as usize * 3;
    for block in message["content"].as_array().into_iter().flatten() {
        if let Some((_, data)) = image_parts(block) {
            len = len.saturating_sub(data.len()) + charge;
        }
    }
    len
}

/// Serialized length of `{"role":"user","content":[...]}` using the same image charge as
/// [`wire_len`], without cloning `blocks`.
pub(super) fn wire_len_blocks(blocks: &[Value]) -> usize {
    const PREFIX_LEN: usize = r#"{"role":"user","content":["# .len();
    const SUFFIX_LEN: usize = "]}" .len();
    let charge = REQUEST_TOKENS as usize * 3;
    let mut len = PREFIX_LEN + SUFFIX_LEN + blocks.len().saturating_sub(1);
    for block in blocks {
        let mut block_len = serialized_len(block);
        if let Some((_, data)) = image_parts(block) {
            block_len = block_len.saturating_sub(data.len()) + charge;
        }
        len += block_len;
    }
    len
}

#[cfg(test)]
#[path = "images_tests.rs"]
mod tests;
