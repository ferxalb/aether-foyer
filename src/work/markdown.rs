//! A narrow Markdown model for model responses: headings, paragraphs, list items, quotes,
//! fenced code and rules, with inline code, strong and emphasis. Model text is untrusted
//! presentation data: nothing here produces a link, an action or anything executable; link
//! syntax is kept as its visible text followed by the address.
//!
//! [`Doc::update`] grows a parse as streamed text arrives: blocks before the last one are final
//! (text only ever appends), so only the last block is parsed again. All work is bounded.

/// Blocks kept per document; the rest of a longer text is one plain paragraph.
pub const MAX_BLOCKS: usize = 4000;
/// List nesting shown; deeper items are drawn at this depth.
pub const MAX_DEPTH: u8 = 6;
/// Characters per paragraph block; longer runs are split at a space so no row is enormous.
pub const MAX_PARAGRAPH: usize = 4000;

#[derive(Clone, Debug, PartialEq)]
pub enum Block {
    Heading { level: u8, text: String },
    Paragraph(String),
    Item { marker: Marker, depth: u8, text: String },
    Quote(String),
    Code { lang: String, lines: Vec<String>, closed: bool },
    Rule,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Marker {
    Bullet,
    Number(u32),
}

#[derive(Clone, Debug, PartialEq)]
pub enum Span {
    Text(String),
    Code(String),
    Strong(String),
    Emph(String),
}

/// A parsed text and where each block starts in it.
#[derive(Clone, Debug, Default)]
pub struct Doc {
    pub blocks: Vec<Block>,
    starts: Vec<usize>,
    len: usize,
    /// Bytes parsed over the document's life (incremental-work evidence for tests and timing).
    pub parsed_bytes: usize,
}

impl Doc {
    #[cfg(test)]
    pub fn parse(src: &str) -> Self {
        let mut doc = Self::default();
        doc.update(src);
        doc
    }

    /// Brings the parse up to `src`. When `src` extends the text parsed before, only its last
    /// block is parsed again; any other change parses from the start.
    pub fn update(&mut self, src: &str) {
        if src.len() == self.len && self.len > 0 {
            return;
        }
        let from = match self.starts.last() {
            Some(&last) if src.len() > self.len && src.is_char_boundary(last) => last,
            _ => 0,
        };
        // A long paragraph is several blocks with one start: drop them all.
        let keep = match from {
            0 => 0,
            at => self.starts.iter().position(|&s| s == at).unwrap_or(0),
        };
        self.blocks.truncate(keep);
        self.starts.truncate(keep);
        self.parsed_bytes += src.len() - from;
        parse_into(&src[from..], from, &mut self.blocks, &mut self.starts);
        self.len = src.len();
    }
}

fn parse_into(src: &str, base: usize, blocks: &mut Vec<Block>, starts: &mut Vec<usize>) {
    let mut lines = LineIter { src, at: 0 };
    let mut para: Option<(usize, String)> = None;
    let flush = |para: &mut Option<(usize, String)>, b: &mut Vec<Block>, s: &mut Vec<usize>| {
        if let Some((at, text)) = para.take() {
            push_paragraph(at, text, b, s);
        }
    };
    while let Some((at, line)) = lines.next() {
        if blocks.len() >= MAX_BLOCKS {
            flush(&mut para, blocks, starts);
            let rest = &src[at..];
            blocks.push(Block::Paragraph(rest.chars().take(MAX_PARAGRAPH).collect()));
            starts.push(base + at);
            return;
        }
        let trimmed = line.trim_start();
        let indent = line.len() - trimmed.len();
        if let Some(fence) = fence_of(trimmed) {
            flush(&mut para, blocks, starts);
            let lang = trimmed[fence.len()..].trim().to_string();
            let mut code = Vec::new();
            let mut closed = false;
            while let Some((_, inner)) = lines.next() {
                if inner.trim_start().starts_with(fence) && inner.trim().len() >= fence.len() {
                    closed = true;
                    break;
                }
                code.push(inner.to_string());
            }
            blocks.push(Block::Code { lang, lines: code, closed });
            starts.push(base + at);
            continue;
        }
        if trimmed.is_empty() {
            flush(&mut para, blocks, starts);
            continue;
        }
        let single = if let Some(level) = heading_level(trimmed) {
            let text = trimmed[level as usize..].trim().trim_end_matches('#').trim();
            Some(Block::Heading { level, text: text.to_string() })
        } else if is_rule(trimmed) {
            Some(Block::Rule)
        } else if let Some((marker, text)) = list_item(trimmed) {
            let depth = ((indent / 2) as u8).min(MAX_DEPTH);
            Some(Block::Item { marker, depth, text: text.to_string() })
        } else {
            trimmed
                .strip_prefix('>')
                .map(|quote| Block::Quote(quote.trim_start().to_string()))
        };
        match single {
            Some(block) => {
                flush(&mut para, blocks, starts);
                blocks.push(block);
                starts.push(base + at);
            }
            None => match &mut para {
                Some((_, text)) => {
                    text.push(' ');
                    text.push_str(trimmed.trim_end());
                }
                None => para = Some((at, trimmed.trim_end().to_string())),
            },
        }
    }
    if let Some((at, text)) = para {
        push_paragraph(base + at, text, blocks, starts);
    }
}

/// A paragraph, split into blocks of at most [`MAX_PARAGRAPH`] characters at a space.
fn push_paragraph(at: usize, text: String, blocks: &mut Vec<Block>, starts: &mut Vec<usize>) {
    if text.len() <= MAX_PARAGRAPH {
        blocks.push(Block::Paragraph(text));
        starts.push(at);
        return;
    }
    let mut rest = text.as_str();
    while !rest.is_empty() {
        let mut cut = rest.len().min(MAX_PARAGRAPH);
        while !rest.is_char_boundary(cut) {
            cut -= 1;
        }
        if cut < rest.len()
            && let Some(space) = rest[..cut].rfind(' ')
            && space > 0
        {
            cut = space;
        }
        blocks.push(Block::Paragraph(rest[..cut].trim().to_string()));
        starts.push(at);
        rest = &rest[cut..];
    }
}

struct LineIter<'a> {
    src: &'a str,
    at: usize,
}

impl<'a> Iterator for LineIter<'a> {
    type Item = (usize, &'a str);
    fn next(&mut self) -> Option<Self::Item> {
        if self.at >= self.src.len() {
            return None;
        }
        let start = self.at;
        let rest = &self.src[start..];
        let (line, used) = match rest.find('\n') {
            Some(i) => (&rest[..i], i + 1),
            None => (rest, rest.len()),
        };
        self.at += used;
        Some((start, line.strip_suffix('\r').unwrap_or(line)))
    }
}

fn fence_of(line: &str) -> Option<&'static str> {
    ["```", "~~~"].into_iter().find(|f| line.starts_with(f))
}

fn heading_level(line: &str) -> Option<u8> {
    let level = line.bytes().take_while(|b| *b == b'#').count();
    ((1..=6).contains(&level) && line[level..].starts_with(' ')).then_some(level as u8)
}

fn is_rule(line: &str) -> bool {
    let t: String = line.chars().filter(|c| !c.is_whitespace()).collect();
    t.len() >= 3 && ["-", "*", "_"].iter().any(|m| t.chars().all(|c| c.to_string() == *m))
}

fn list_item(line: &str) -> Option<(Marker, &str)> {
    for bullet in ["- ", "* ", "+ "] {
        if let Some(text) = line.strip_prefix(bullet) {
            return Some((Marker::Bullet, text.trim()));
        }
    }
    let digits = line.bytes().take_while(u8::is_ascii_digit).count();
    if (1..=9).contains(&digits) {
        let rest = &line[digits..];
        if let Some(text) = rest.strip_prefix(". ").or_else(|| rest.strip_prefix(") ")) {
            let n = line[..digits].parse().ok()?;
            return Some((Marker::Number(n), text.trim()));
        }
    }
    None
}

/// Inline spans of one block's text. Unclosed markers stay as written. Links show their text
/// and address as plain text: model output never becomes something to click.
pub fn spans(text: &str) -> Vec<Span> {
    let mut out = Vec::new();
    let mut plain = String::new();
    let mut rest = text;
    while let Some(c) = rest.chars().next() {
        let taken = match c {
            '`' => delimited(rest, "`").map(|(inner, n)| (Span::Code(inner.into()), n)),
            '*' | '_' if rest[1..].starts_with(c) => {
                let mark = &rest[..2];
                delimited(rest, mark).map(|(inner, n)| (Span::Strong(inner.into()), n))
            }
            '*' | '_' if word_start(&plain) => {
                delimited(rest, &rest[..1]).map(|(inner, n)| (Span::Emph(inner.into()), n))
            }
            '[' => link(rest).map(|(shown, n)| (Span::Text(shown), n)),
            _ => None,
        };
        match taken {
            Some((Span::Text(shown), n)) => {
                plain.push_str(&shown);
                rest = &rest[n..];
            }
            Some((span, n)) => {
                if !plain.is_empty() {
                    out.push(Span::Text(std::mem::take(&mut plain)));
                }
                out.push(span);
                rest = &rest[n..];
            }
            None => {
                plain.push(c);
                rest = &rest[c.len_utf8()..];
            }
        }
    }
    if !plain.is_empty() {
        out.push(Span::Text(plain));
    }
    out
}

fn word_start(before: &str) -> bool {
    before.chars().last().is_none_or(|c| !c.is_alphanumeric())
}

/// `mark inner mark` at the start of `s`: the inner text and the bytes used.
fn delimited<'a>(s: &'a str, mark: &str) -> Option<(&'a str, usize)> {
    let body = &s[mark.len()..];
    let end = body.find(mark)?;
    (end > 0 && !body[..end].starts_with(' ')).then(|| (&body[..end], mark.len() * 2 + end))
}

/// `[text](address)` as `text (address)`.
fn link(s: &str) -> Option<(String, usize)> {
    let close = s.find("](")?;
    let end = s[close..].find(')')? + close;
    let (text, address) = (&s[1..close], &s[close + 2..end]);
    (!text.contains('[')).then(|| (format!("{text} ({address})"), end + 1))
}

#[cfg(test)]
#[path = "markdown_tests.rs"]
mod tests;
