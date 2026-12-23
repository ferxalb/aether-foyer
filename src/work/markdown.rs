//! A narrow, streaming-safe Markdown model for model responses: headings, paragraphs, list
//! items, quotes, tables, fenced code and rules, with inline code, strong, emphasis,
//! strikethrough and safe links (`http://`, `https://`, `mailto:`).
//!
//! [`Doc::update`] grows a parse as streamed text arrives: blocks before the last one are final
//! (text only ever appends), so only the last block is parsed again. All work is bounded.

/// Blocks kept per document; the rest of a longer text is one plain paragraph.
pub const MAX_BLOCKS: usize = 4000;
/// List nesting shown; deeper items are drawn at this depth.
pub const MAX_DEPTH: u8 = 6;
/// Characters per paragraph block; longer runs are split at a space so no row is enormous.
pub const MAX_PARAGRAPH: usize = 4000;
/// Maximum columns parsed in a Markdown table.
pub const MAX_TABLE_COLS: usize = 32;
/// Maximum body rows parsed in a Markdown table.
pub const MAX_TABLE_ROWS: usize = 200;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Align {
    #[default]
    Left,
    Center,
    Right,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Block {
    Heading { level: u8, text: String },
    Paragraph(String),
    Item { marker: Marker, depth: u8, text: String },
    Quote(String),
    Table { headers: Vec<String>, alignments: Vec<Align>, rows: Vec<Vec<String>> },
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
    Strike(String),
    Link { text: String, url: String },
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
            at => self.starts.partition_point(|&s| s < at),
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
            for (_, inner) in lines.by_ref() {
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
        if let Some(table) = try_parse_table(trimmed, &mut lines) {
            flush(&mut para, blocks, starts);
            blocks.push(table);
            starts.push(base + at);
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

impl<'a> LineIter<'a> {
    fn peek(&self) -> Option<(usize, &'a str)> {
        if self.at >= self.src.len() {
            return None;
        }
        let rest = &self.src[self.at..];
        let line = match rest.find('\n') {
            Some(i) => &rest[..i],
            None => rest,
        };
        Some((self.at, line.strip_suffix('\r').unwrap_or(line)))
    }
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

/// Parses a GFM pipe table starting at `header_line` if the immediately following line is a
/// valid separator row (`| --- | :---: | ---: |`).
fn try_parse_table(header_line: &str, lines: &mut LineIter<'_>) -> Option<Block> {
    if !header_line.contains('|') {
        return None;
    }
    let (_, sep_line) = lines.peek()?;
    let alignments = parse_table_separator(sep_line.trim())?;
    let headers = split_table_row(header_line);
    if headers.is_empty() || headers.len() != alignments.len() {
        return None;
    }
    let cols = headers.len().min(MAX_TABLE_COLS);
    let headers: Vec<String> = headers.into_iter().take(cols).collect();
    let alignments: Vec<Align> = alignments.into_iter().take(cols).collect();
    // Consume the separator line.
    lines.next();
    let mut rows = Vec::new();
    while let Some((_, next_line)) = lines.peek() {
        let trimmed = next_line.trim();
        if trimmed.is_empty()
            || !trimmed.contains('|')
            || fence_of(trimmed).is_some()
            || heading_level(trimmed).is_some()
        {
            break;
        }
        lines.next();
        if rows.len() < MAX_TABLE_ROWS {
            let mut cells = split_table_row(trimmed);
            cells.truncate(cols);
            while cells.len() < cols {
                cells.push(String::new());
            }
            rows.push(cells);
        }
    }
    Some(Block::Table {
        headers,
        alignments,
        rows,
    })
}

fn split_table_row(line: &str) -> Vec<String> {
    let trimmed = line.trim();
    let inner = trimmed.strip_prefix('|').unwrap_or(trimmed);
    let inner = inner.strip_suffix('|').unwrap_or(inner);
    let mut cells = Vec::new();
    let mut current = String::new();
    let mut chars = inner.chars().peekable();
    let mut in_code = false;
    while let Some(c) = chars.next() {
        match c {
            '\\' if !in_code && chars.peek() == Some(&'|') => {
                chars.next();
                current.push('|');
            }
            '`' => {
                in_code = !in_code;
                current.push(c);
            }
            '|' if !in_code => {
                cells.push(current.trim().to_string());
                current.clear();
            }
            _ => current.push(c),
        }
    }
    cells.push(current.trim().to_string());
    cells
}

fn parse_table_separator(line: &str) -> Option<Vec<Align>> {
    if !line.contains('|') && !line.contains('-') {
        return None;
    }
    let cells = split_table_row(line);
    if cells.is_empty() {
        return None;
    }
    let mut alignments = Vec::with_capacity(cells.len());
    for cell in cells {
        let t = cell.trim();
        if t.is_empty() {
            return None;
        }
        let left = t.starts_with(':');
        let right = t.ends_with(':');
        let dashes = t.trim_start_matches(':').trim_end_matches(':');
        if dashes.is_empty() || !dashes.bytes().all(|b| b == b'-') {
            return None;
        }
        let align = match (left, right) {
            (true, true) => Align::Center,
            (false, true) => Align::Right,
            _ => Align::Left,
        };
        alignments.push(align);
    }
    Some(alignments)
}

fn fence_of(line: &str) -> Option<&'static str> {
    ["```", "~~~"].into_iter().find(|f| line.starts_with(f))
}

fn heading_level(line: &str) -> Option<u8> {
    let level = line.bytes().take_while(|b| *b == b'#').count();
    ((1..=6).contains(&level) && line[level..].starts_with(' ')).then_some(level as u8)
}

fn is_rule(line: &str) -> bool {
    let mut marker: Option<char> = None;
    let mut count = 0usize;
    for c in line.chars() {
        if c.is_whitespace() {
            continue;
        }
        match (marker, c) {
            (None, '-' | '*' | '_') => {
                marker = Some(c);
                count = 1;
            }
            (Some(m), ch) if ch == m => count += 1,
            _ => return false,
        }
    }
    count >= 3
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

/// Returns `url` trimmed if it uses an allowed external scheme (`http://`, `https://`, `mailto:`)
/// and contains no whitespace or control characters. Anything else is refused.
pub fn safe_url(url: &str) -> Option<&str> {
    let trimmed = url.trim();
    if trimmed.is_empty() || trimmed.chars().any(|c| c.is_control() || c.is_whitespace()) {
        return None;
    }
    let lower = trimmed.to_ascii_lowercase();
    if lower.starts_with("https://")
        || lower.starts_with("http://")
        || lower.starts_with("mailto:")
    {
        Some(trimmed)
    } else {
        None
    }
}

/// Inline spans of one block's text. Unclosed markers stay as written. Safe links (`http`,
/// `https`, `mailto`) become [`Span::Link`]; unsafe schemes stay plain text.
pub fn spans(text: &str) -> Vec<Span> {
    let mut out = Vec::new();
    let mut plain = String::new();
    let mut rest = text;
    while let Some(c) = rest.chars().next() {
        let taken = match c {
            '`' => delimited(rest, "`").map(|(inner, n)| (Span::Code(inner.into()), n)),
            '~' if rest[1..].starts_with('~') => {
                delimited(rest, "~~").map(|(inner, n)| (Span::Strike(inner.into()), n))
            }
            '*' | '_' if rest[1..].starts_with(c) => {
                let mark = &rest[..2];
                delimited(rest, mark).map(|(inner, n)| (Span::Strong(inner.into()), n))
            }
            '*' | '_' if word_start(&plain) => {
                delimited(rest, &rest[..1]).map(|(inner, n)| (Span::Emph(inner.into()), n))
            }
            '[' => link(rest),
            'h' if word_start(&plain)
                && (rest.starts_with("https://") || rest.starts_with("http://")) =>
            {
                bare_url(rest)
            }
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

/// `[text](address)` as a clickable [`Span::Link`] when `address` is a safe URL, or literal
/// `text (address)` otherwise.
fn link(s: &str) -> Option<(Span, usize)> {
    let close = s.find("](")?;
    let end = s[close..].find(')')? + close;
    let (text, address) = (&s[1..close], &s[close + 2..end]);
    if text.contains('[') {
        return None;
    }
    if let Some(url) = safe_url(address) {
        let label = if text.is_empty() { url } else { text };
        Some((
            Span::Link {
                text: label.to_string(),
                url: url.to_string(),
            },
            end + 1,
        ))
    } else {
        Some((Span::Text(format!("{text} ({address})")), end + 1))
    }
}

/// Bare `https://...` or `http://...` auto-link, trimming trailing sentence punctuation.
fn bare_url(s: &str) -> Option<(Span, usize)> {
    let raw_end = s
        .find(|c: char| c.is_whitespace() || matches!(c, '<' | '>' | '"' | '\''))
        .unwrap_or(s.len());
    let mut candidate = &s[..raw_end];
    while let Some(last) = candidate.chars().last() {
        if matches!(last, '.' | ',' | ';' | ':' | '!' | '?') {
            candidate = &candidate[..candidate.len() - last.len_utf8()];
        } else if last == ')'
            && candidate.bytes().filter(|&b| b == b')').count()
                > candidate.bytes().filter(|&b| b == b'(').count()
        {
            candidate = &candidate[..candidate.len() - 1];
        } else {
            break;
        }
    }
    let url = safe_url(candidate)?;
    // Must have something after the scheme.
    let after_scheme = url.split_once("://").map(|(_, rest)| rest)?;
    if after_scheme.is_empty() {
        return None;
    }
    Some((
        Span::Link {
            text: url.to_string(),
            url: url.to_string(),
        },
        url.len(),
    ))
}

#[cfg(test)]
#[path = "markdown_tests.rs"]
mod tests;
