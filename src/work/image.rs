//! What an image attachment is allowed to be, decided from its bytes alone (no GPUI, no I/O).
//!
//! The format comes from the content, never from a file name, a clipboard type or a path:
//! only PNG, JPEG, GIF and WebP are accepted, and the declared dimensions must be readable
//! from the header and within the limits. Anything else is refused with a reason the user can
//! read. Dimensions are only parsed, never decoded, so a hostile file costs a few reads.

use std::fmt;

use sha2::{Digest, Sha256};

/// One image, as bytes. The provider API limit is 5 MB per image.
pub const MAX_BYTES: usize = 5 * 1024 * 1024;
/// The longest side in pixels the providers accept.
pub const MAX_SIDE: u32 = 8000;
/// Images attached to one turn.
pub const MAX_PER_TURN: usize = 8;
/// Bytes of all images attached to one turn.
pub const MAX_TURN_BYTES: usize = 20 * 1024 * 1024;
/// Images sent with a request at most; older ones are replaced by a note (see `harness::images`).
pub const MAX_IN_CONTEXT: usize = 8;
/// Longest display name kept, in bytes.
pub const MAX_NAME: usize = 120;
/// What one image is charged against the context budget, in estimated tokens. Providers
/// resize large images to about this many tokens at most, so it is an upper bound, never
/// reduced by guessing; the provider's reported usage stays the authority.
pub const REQUEST_TOKENS: u64 = 1_600;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    Png,
    Jpeg,
    Gif,
    Webp,
}

impl Format {
    pub fn media_type(self) -> &'static str {
        match self {
            Self::Png => "image/png",
            Self::Jpeg => "image/jpeg",
            Self::Gif => "image/gif",
            Self::Webp => "image/webp",
        }
    }

    /// The format of a recorded media type; `None` for anything this module would refuse.
    pub fn from_media_type(media_type: &str) -> Option<Self> {
        [Self::Png, Self::Jpeg, Self::Gif, Self::Webp]
            .into_iter()
            .find(|f| f.media_type() == media_type)
    }
}

/// A validated image: what the log records about it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Info {
    pub format: Format,
    pub width: u32,
    pub height: u32,
    pub bytes: usize,
    /// Lowercase hex SHA-256 of the bytes: the image's identity in the store.
    pub sha256: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Refusal {
    Empty,
    TooLarge(usize),
    Unsupported,
    Malformed(&'static str),
    Dimensions { width: u32, height: u32 },
}

impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Empty => f.write_str("the file is empty"),
            Self::TooLarge(n) => write!(
                f,
                "{} MB is over the {} MB limit for one image",
                n.div_ceil(1024 * 1024),
                MAX_BYTES / (1024 * 1024)
            ),
            Self::Unsupported => f.write_str("only PNG, JPEG, GIF and WebP images can be attached"),
            Self::Malformed(why) => write!(f, "the image is damaged ({why})"),
            Self::Dimensions { width, height } => write!(
                f,
                "{width}×{height} px is outside 1–{MAX_SIDE} px per side"
            ),
        }
    }
}

/// Validates `bytes` as an attachable image.
pub fn inspect(bytes: &[u8]) -> Result<Info, Refusal> {
    if bytes.is_empty() {
        return Err(Refusal::Empty);
    }
    if bytes.len() > MAX_BYTES {
        return Err(Refusal::TooLarge(bytes.len()));
    }
    let (format, (width, height)) = if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        (Format::Png, png(bytes)?)
    } else if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        (Format::Jpeg, jpeg(bytes)?)
    } else if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
        (Format::Gif, gif(bytes)?)
    } else if bytes.len() >= 12 && &bytes[..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        (Format::Webp, webp(bytes)?)
    } else {
        return Err(Refusal::Unsupported);
    };
    if width == 0 || height == 0 || width > MAX_SIDE || height > MAX_SIDE {
        return Err(Refusal::Dimensions { width, height });
    }
    Ok(Info {
        format,
        width,
        height,
        bytes: bytes.len(),
        sha256: hex(&Sha256::digest(bytes)),
    })
}

pub fn hex(digest: &[u8]) -> String {
    digest.iter().map(|b| format!("{b:02x}")).collect()
}

/// A SHA-256 as the store spells it: exactly 64 lowercase hex digits.
pub fn is_sha256(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

/// A display name that is safe to show and record: the last path component, control
/// characters removed, bounded, never empty.
pub fn display_name(raw: &str) -> String {
    let last = raw.rsplit(['/', '\\']).next().unwrap_or_default();
    let mut name: String = last.chars().filter(|c| !c.is_control()).collect();
    let mut end = name.len().min(MAX_NAME);
    while !name.is_char_boundary(end) {
        end -= 1;
    }
    name.truncate(end);
    let name = name.trim();
    if name.is_empty() {
        "image".into()
    } else {
        name.to_string()
    }
}

fn be32(b: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_be_bytes(b.get(at..at + 4)?.try_into().ok()?))
}

fn be16(b: &[u8], at: usize) -> Option<u32> {
    Some(u32::from(u16::from_be_bytes(b.get(at..at + 2)?.try_into().ok()?)))
}

fn le16(b: &[u8], at: usize) -> Option<u32> {
    Some(u32::from(u16::from_le_bytes(b.get(at..at + 2)?.try_into().ok()?)))
}

fn png(b: &[u8]) -> Result<(u32, u32), Refusal> {
    let bad = Refusal::Malformed("no PNG header");
    if b.get(12..16) != Some(b"IHDR".as_slice()) || be32(b, 8) != Some(13) {
        return Err(bad);
    }
    match (be32(b, 16), be32(b, 20)) {
        (Some(w), Some(h)) => Ok((w, h)),
        _ => Err(bad),
    }
}

fn gif(b: &[u8]) -> Result<(u32, u32), Refusal> {
    match (le16(b, 6), le16(b, 8)) {
        (Some(w), Some(h)) => Ok((w, h)),
        _ => Err(Refusal::Malformed("no GIF header")),
    }
}

fn jpeg(b: &[u8]) -> Result<(u32, u32), Refusal> {
    let bad = Refusal::Malformed("no JPEG frame header");
    let mut i = 2;
    while i + 1 < b.len() {
        if b[i] != 0xFF {
            return Err(bad);
        }
        let marker = b[i + 1];
        match marker {
            0xFF => i += 1,
            // Markers without a length: padding, TEM, RSTn, SOI.
            0x00 | 0x01 | 0xD0..=0xD8 => i += 2,
            0xD9 | 0xDA => return Err(bad),
            // Frame headers (not DHT, JPG, DAC): precision, height, width.
            0xC0..=0xCF if !matches!(marker, 0xC4 | 0xC8 | 0xCC) => {
                return match (be16(b, i + 5), be16(b, i + 7)) {
                    (Some(h), Some(w)) => Ok((w, h)),
                    _ => Err(bad),
                };
            }
            _ => {
                let len = be16(b, i + 2).ok_or(bad.clone())? as usize;
                if len < 2 {
                    return Err(bad);
                }
                i += 2 + len;
            }
        }
    }
    Err(bad)
}

fn webp(b: &[u8]) -> Result<(u32, u32), Refusal> {
    let bad = Refusal::Malformed("no WebP header");
    let data = 20;
    match b.get(12..16) {
        Some(b"VP8 ") => {
            if b.get(data + 3..data + 6) != Some([0x9D, 0x01, 0x2A].as_slice()) {
                return Err(bad);
            }
            match (le16(b, data + 6), le16(b, data + 8)) {
                (Some(w), Some(h)) => Ok((w & 0x3FFF, h & 0x3FFF)),
                _ => Err(bad),
            }
        }
        Some(b"VP8L") => {
            if b.get(data) != Some(&0x2F) {
                return Err(bad);
            }
            let bits = u32::from_le_bytes(b.get(data + 1..data + 5).ok_or(bad)?.try_into().unwrap());
            Ok(((bits & 0x3FFF) + 1, ((bits >> 14) & 0x3FFF) + 1))
        }
        Some(b"VP8X") => {
            let at = |o: usize| -> Option<u32> {
                let s = b.get(data + o..data + o + 3)?;
                Some(u32::from(s[0]) | u32::from(s[1]) << 8 | u32::from(s[2]) << 16)
            };
            match (at(4), at(7)) {
                (Some(w), Some(h)) => Ok((w + 1, h + 1)),
                _ => Err(bad),
            }
        }
        _ => Err(bad),
    }
}

#[cfg(test)]
#[path = "image_tests.rs"]
mod tests;
