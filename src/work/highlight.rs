//! Fast, zero-dependency, GPUI-independent syntax tokenizer for fenced code blocks.
//!
//! Designed for virtualized timeline rows: linear time in line length, UTF-8 safe, and bounded
//! so a huge generated line never stalls a frame. Every byte of the input is covered by exactly
//! one contiguous [`Token`] in order.

use std::ops::Range;

/// Maximum bytes tokenized per line; anything beyond stays [`TokenKind::Plain`].
const MAX_LINE_BYTES: usize = 4096;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TokenKind {
    Plain,
    Keyword,
    Type,
    String,
    Number,
    Comment,
    Function,
    Macro,
    Property,
    Operator,
    DiffAdd,
    DiffDel,
    DiffHunk,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Token {
    pub range: Range<usize>,
    pub kind: TokenKind,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Language {
    Rust,
    JsTs,
    Python,
    Shell,
    Json,
    Toml,
    Yaml,
    Sql,
    Go,
    CStyle,
    Markup,
    Css,
    Diff,
    Plain,
}

impl Language {
    pub fn from_fence(tag: &str) -> Self {
        let name = tag
            .split_whitespace()
            .next()
            .unwrap_or("")
            .trim()
            .to_ascii_lowercase();
        match name.as_str() {
            "rs" | "rust" => Self::Rust,
            "js" | "jsx" | "mjs" | "cjs" | "ts" | "tsx" | "javascript" | "typescript" => {
                Self::JsTs
            }
            "py" | "py3" | "python" => Self::Python,
            "sh" | "bash" | "zsh" | "shell" | "fish" | "console" => Self::Shell,
            "json" | "jsonc" | "jsonl" => Self::Json,
            "toml" => Self::Toml,
            "yaml" | "yml" => Self::Yaml,
            "sql" | "postgres" | "postgresql" | "sqlite" => Self::Sql,
            "go" | "golang" => Self::Go,
            "c" | "h" | "cc" | "cpp" | "cxx" | "hpp" | "java" | "kt" | "kotlin" | "swift"
            | "zig" | "cs" | "csharp" => Self::CStyle,
            "html" | "xml" | "svg" | "xhtml" => Self::Markup,
            "css" | "scss" | "less" => Self::Css,
            "diff" | "patch" => Self::Diff,
            _ => Self::Plain,
        }
    }

    pub fn display_label(tag: &str) -> String {
        let trimmed = tag.split_whitespace().next().unwrap_or("").trim();
        if trimmed.is_empty() {
            "code".to_string()
        } else {
            trimmed.to_string()
        }
    }
}

/// Tokenizes one line of `lang`, returning contiguous non-overlapping UTF-8 ranges covering
/// `0..line.len()`.
pub fn highlight_line(line: &str, lang: Language) -> Vec<Token> {
    if line.is_empty() {
        return Vec::new();
    }
    if lang == Language::Plain {
        return vec![Token {
            range: 0..line.len(),
            kind: TokenKind::Plain,
        }];
    }
    if lang == Language::Diff {
        let kind = if line.starts_with("@@") {
            TokenKind::DiffHunk
        } else if line.starts_with('+') && !line.starts_with("+++") {
            TokenKind::DiffAdd
        } else if line.starts_with('-') && !line.starts_with("---") {
            TokenKind::DiffDel
        } else if line.starts_with("+++") || line.starts_with("---") || line.starts_with("diff ") {
            TokenKind::Comment
        } else {
            TokenKind::Plain
        };
        return vec![Token {
            range: 0..line.len(),
            kind,
        }];
    }

    let limit = floor_char_boundary(line, line.len().min(MAX_LINE_BYTES));
    let src = &line[..limit];
    let mut out = Vec::new();

    match lang {
        Language::Markup => tokenize_markup(src, &mut out),
        Language::Json => tokenize_json(src, &mut out),
        Language::Toml => tokenize_toml(src, &mut out),
        Language::Yaml => tokenize_yaml(src, &mut out),
        _ => tokenize_code(src, lang, &mut out),
    }

    if limit < line.len() {
        push(&mut out, limit..line.len(), TokenKind::Plain);
    }
    out
}

fn push(out: &mut Vec<Token>, range: Range<usize>, kind: TokenKind) {
    if range.is_empty() {
        return;
    }
    if let Some(last) = out.last_mut()
        && last.kind == kind
        && last.range.end == range.start
    {
        last.range.end = range.end;
        return;
    }
    out.push(Token { range, kind });
}

fn tokenize_code(src: &str, lang: Language, out: &mut Vec<Token>) {
    let bytes = src.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        let b = bytes[i];

        // Line comments.
        if (b == b'/' && i + 1 < bytes.len() && bytes[i + 1] == b'/' && supports_slash_comment(lang))
            || (b == b'#' && supports_hash_comment(lang))
            || (b == b'-' && i + 1 < bytes.len() && bytes[i + 1] == b'-' && lang == Language::Sql)
        {
            push(out, i..src.len(), TokenKind::Comment);
            return;
        }
        // Inline block comment /* ... */.
        if b == b'/'
            && i + 1 < bytes.len()
            && bytes[i + 1] == b'*'
            && supports_slash_comment(lang)
        {
            let end = src[i + 2..]
                .find("*/")
                .map(|p| i + 2 + p + 2)
                .unwrap_or(src.len());
            push(out, i..end, TokenKind::Comment);
            i = end;
            continue;
        }

        // Rust attributes (#[...]) and C preprocessor (#include...).
        if b == b'#' && matches!(lang, Language::Rust | Language::CStyle) {
            if lang == Language::CStyle && src[..i].trim().is_empty() {
                let end = scan_ident_end(src, i + 1);
                push(out, i..end, TokenKind::Macro);
                i = end;
                continue;
            }
            if lang == Language::Rust && i + 1 < bytes.len() && (bytes[i + 1] == b'[' || bytes[i + 1] == b'!') {
                let end = src[i..].find(']').map(|p| i + p + 1).unwrap_or(src.len());
                push(out, i..end, TokenKind::Macro);
                i = end;
                continue;
            }
        }

        // Decorators (@foo) in Python / JS / TS.
        if b == b'@' && matches!(lang, Language::Python | Language::JsTs | Language::Css) {
            let end = scan_ident_end(src, i + 1);
            if end > i + 1 {
                push(out, i..end, TokenKind::Macro);
                i = end;
                continue;
            }
        }

        // Strings: "...", '...', `...` (template literals in JS/TS/Go/Shell).
        if b == b'"'
            || (b == b'\'' && !is_rust_lifetime(src, i, lang))
            || (b == b'`' && matches!(lang, Language::JsTs | Language::Go | Language::Shell))
        {
            let end = scan_quoted(src, i, b);
            push(out, i..end, TokenKind::String);
            i = end;
            continue;
        }

        // Shell variables ($VAR, ${VAR}).
        if b == b'$' && lang == Language::Shell {
            let end = if i + 1 < bytes.len() && bytes[i + 1] == b'{' {
                src[i + 2..].find('}').map(|p| i + 2 + p + 1).unwrap_or(src.len())
            } else {
                scan_ident_end(src, i + 1)
            };
            if end > i + 1 {
                push(out, i..end, TokenKind::Property);
                i = end;
                continue;
            }
        }

        // Numbers.
        if b.is_ascii_digit()
            && (i == 0 || !is_ident_continue(bytes[i - 1]))
        {
            let end = scan_number(src, i);
            push(out, i..end, TokenKind::Number);
            i = end;
            continue;
        }

        // Identifiers, keywords, types, macros, function calls.
        if is_ident_start(b) {
            let end = scan_ident_end(src, i);
            let word = &src[i..end];
            let next = bytes.get(end).copied();
            let kind = if lang == Language::Rust && next == Some(b'!') {
                // Include `!` in Rust macro invocation.
                push(out, i..end + 1, TokenKind::Macro);
                i = end + 1;
                continue;
            } else if is_keyword(word, lang) {
                TokenKind::Keyword
            } else if is_builtin_type(word, lang)
                || (matches!(lang, Language::Rust | Language::Go | Language::JsTs | Language::CStyle)
                    && word.as_bytes()[0].is_ascii_uppercase()
                    && word.bytes().any(|c| c.is_ascii_lowercase()))
            {
                TokenKind::Type
            } else if next == Some(b'(') {
                TokenKind::Function
            } else if lang == Language::Css && next == Some(b':') {
                TokenKind::Property
            } else {
                TokenKind::Plain
            };
            push(out, i..end, kind);
            i = end;
            continue;
        }

        // Operators.
        if matches!(b, b'=' | b'!' | b'<' | b'>' | b'+' | b'-' | b'*' | b'/' | b'&' | b'|' | b'^' | b'%') {
            push(out, i..i + 1, TokenKind::Operator);
            i += 1;
            continue;
        }

        let ch_len = src[i..].chars().next().map_or(1, char::len_utf8);
        push(out, i..i + ch_len, TokenKind::Plain);
        i += ch_len;
    }
}

fn tokenize_json(src: &str, out: &mut Vec<Token>) {
    let bytes = src.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        let b = bytes[i];
        if b == b'/' && i + 1 < bytes.len() && bytes[i + 1] == b'/' {
            push(out, i..src.len(), TokenKind::Comment);
            return;
        }
        if b == b'"' {
            let end = scan_quoted(src, i, b'"');
            let after = src[end..].trim_start();
            let kind = if after.starts_with(':') {
                TokenKind::Property
            } else {
                TokenKind::String
            };
            push(out, i..end, kind);
            i = end;
            continue;
        }
        if b.is_ascii_digit() || (b == b'-' && i + 1 < bytes.len() && bytes[i + 1].is_ascii_digit()) {
            let end = scan_number(src, if b == b'-' { i + 1 } else { i });
            push(out, i..end, TokenKind::Number);
            i = end;
            continue;
        }
        if is_ident_start(b) {
            let end = scan_ident_end(src, i);
            let word = &src[i..end];
            let kind = if matches!(word, "true" | "false" | "null") {
                TokenKind::Keyword
            } else {
                TokenKind::Plain
            };
            push(out, i..end, kind);
            i = end;
            continue;
        }
        let ch_len = src[i..].chars().next().map_or(1, char::len_utf8);
        push(out, i..i + ch_len, TokenKind::Plain);
        i += ch_len;
    }
}

fn tokenize_toml(src: &str, out: &mut Vec<Token>) {
    let trimmed = src.trim_start();
    let lead = src.len() - trimmed.len();
    if trimmed.starts_with('#') {
        push(out, 0..src.len(), TokenKind::Comment);
        return;
    }
    if trimmed.starts_with('[') {
        let end = trimmed.find('#').unwrap_or(trimmed.len());
        push(out, 0..lead, TokenKind::Plain);
        push(out, lead..lead + end, TokenKind::Type);
        if lead + end < src.len() {
            push(out, lead + end..src.len(), TokenKind::Comment);
        }
        return;
    }
    if let Some(eq) = trimmed.find('=') {
        let key_end = lead + eq;
        push(out, 0..lead, TokenKind::Plain);
        push(out, lead..key_end, TokenKind::Property);
        push(out, key_end..key_end + 1, TokenKind::Operator);
        // Shift only the tokens emitted for the value slice; searching by `range.end` can
        // hit a value token whose unshifted end equals `key_end + 1`.
        let shift = key_end + 1;
        let tail_start = out.len();
        tokenize_code(&src[shift..], Language::Python, out);
        for tok in &mut out[tail_start..] {
            tok.range.start += shift;
            tok.range.end += shift;
        }
        return;
    }
    tokenize_code(src, Language::Python, out);
}

fn tokenize_yaml(src: &str, out: &mut Vec<Token>) {
    let trimmed = src.trim_start();
    let lead = src.len() - trimmed.len();
    if trimmed.starts_with('#') {
        push(out, 0..src.len(), TokenKind::Comment);
        return;
    }
    if let Some(colon) = trimmed.find(':') {
        let after = &trimmed[colon + 1..];
        if after.is_empty() || after.starts_with(' ') {
            let key_start = if let Some(rest) = trimmed.strip_prefix("- ") {
                let dash_end = lead + 2;
                push(out, 0..dash_end, TokenKind::Operator);
                let _ = rest;
                dash_end
            } else {
                push(out, 0..lead, TokenKind::Plain);
                lead
            };
            let key_end = lead + colon;
            if key_start < key_end {
                push(out, key_start..key_end, TokenKind::Property);
            }
            push(out, key_end..key_end + 1, TokenKind::Operator);
            let value_start = key_end + 1;
            let tail_start = out.len();
            tokenize_json(&src[value_start..], out);
            for tok in &mut out[tail_start..] {
                tok.range.start += value_start;
                tok.range.end += value_start;
            }
            return;
        }
    }
    tokenize_code(src, Language::Python, out);
}

fn tokenize_markup(src: &str, out: &mut Vec<Token>) {
    let bytes = src.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if src[i..].starts_with("<!--") {
            let end = src[i + 4..]
                .find("-->")
                .map(|p| i + 4 + p + 3)
                .unwrap_or(src.len());
            push(out, i..end, TokenKind::Comment);
            i = end;
            continue;
        }
        if bytes[i] == b'<' {
            let tag_end = src[i..].find('>').map(|p| i + p + 1).unwrap_or(src.len());
            let mut j = i + 1;
            if j < tag_end && matches!(bytes[j], b'/' | b'!' | b'?') {
                j += 1;
            }
            push(out, i..j, TokenKind::Operator);
            let name_end = scan_markup_ident(src, j, tag_end);
            push(out, j..name_end, TokenKind::Keyword);
            j = name_end;
            while j < tag_end {
                let b = bytes[j];
                if b == b'"' || b == b'\'' {
                    let end = scan_quoted(&src[..tag_end], j, b);
                    push(out, j..end, TokenKind::String);
                    j = end;
                } else if is_ident_start(b) {
                    let end = scan_markup_ident(src, j, tag_end);
                    push(out, j..end, TokenKind::Property);
                    j = end;
                } else if matches!(b, b'=' | b'/' | b'>') {
                    push(out, j..j + 1, TokenKind::Operator);
                    j += 1;
                } else {
                    let ch_len = src[j..].chars().next().map_or(1, char::len_utf8);
                    push(out, j..j + ch_len, TokenKind::Plain);
                    j += ch_len;
                }
            }
            i = tag_end;
            continue;
        }
        let ch_len = src[i..].chars().next().map_or(1, char::len_utf8);
        push(out, i..i + ch_len, TokenKind::Plain);
        i += ch_len;
    }
}

fn supports_slash_comment(lang: Language) -> bool {
    matches!(
        lang,
        Language::Rust | Language::JsTs | Language::Go | Language::CStyle | Language::Css
    )
}

fn supports_hash_comment(lang: Language) -> bool {
    matches!(lang, Language::Python | Language::Shell | Language::Toml | Language::Yaml)
}

fn is_rust_lifetime(src: &str, i: usize, lang: Language) -> bool {
    if lang != Language::Rust {
        return false;
    }
    let bytes = src.as_bytes();
    // `'a` or `'static` without a closing `'` after 1 char (unlike `'x'`).
    if i + 1 >= bytes.len() || !is_ident_start(bytes[i + 1]) {
        return false;
    }
    let after_one = i + 2;
    !(after_one < bytes.len() && bytes[after_one] == b'\'')
}

fn scan_quoted(src: &str, start: usize, quote: u8) -> usize {
    let bytes = src.as_bytes();
    let mut i = start + 1;
    while i < bytes.len() {
        if bytes[i] == b'\\' && i + 1 < bytes.len() {
            i += 2;
            continue;
        }
        if bytes[i] == quote {
            return i + 1;
        }
        i += 1;
    }
    src.len()
}

fn scan_number(src: &str, start: usize) -> usize {
    let bytes = src.as_bytes();
    let mut i = start;
    while i < bytes.len() {
        let b = bytes[i];
        if b.is_ascii_alphanumeric() || b == b'_' || (b == b'.' && i + 1 < bytes.len() && bytes[i + 1].is_ascii_digit()) {
            i += 1;
        } else {
            break;
        }
    }
    i
}

fn is_ident_start(b: u8) -> bool {
    b.is_ascii_alphabetic() || b == b'_'
}

fn is_ident_continue(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

fn scan_ident_end(src: &str, start: usize) -> usize {
    let bytes = src.as_bytes();
    let mut i = start;
    while i < bytes.len() && is_ident_continue(bytes[i]) {
        i += 1;
    }
    i
}

fn scan_markup_ident(src: &str, start: usize, limit: usize) -> usize {
    let bytes = src.as_bytes();
    let mut i = start;
    while i < limit && (is_ident_continue(bytes[i]) || bytes[i] == b'-' || bytes[i] == b':') {
        i += 1;
    }
    i
}

fn floor_char_boundary(s: &str, mut index: usize) -> usize {
    while index > 0 && !s.is_char_boundary(index) {
        index -= 1;
    }
    index
}

fn matches_sql_keyword(word: &str) -> bool {
    const KEYWORDS: &[&str] = &[
        "SELECT", "FROM", "WHERE", "JOIN", "LEFT", "RIGHT", "INNER", "OUTER", "ON", "AS", "AND",
        "OR", "NOT", "IN", "IS", "NULL", "ORDER", "BY", "GROUP", "HAVING", "LIMIT", "OFFSET",
        "INSERT", "INTO", "VALUES", "UPDATE", "SET", "DELETE", "CREATE", "TABLE", "INDEX", "DROP",
        "ALTER", "PRIMARY", "KEY", "FOREIGN", "REFERENCES", "DISTINCT", "UNION", "ALL", "CASE",
        "WHEN", "THEN", "ELSE", "END", "WITH", "RETURNING", "TRUE", "FALSE", "DESC", "ASC",
    ];
    KEYWORDS.iter().any(|kw| word.eq_ignore_ascii_case(kw))
}

fn is_keyword(word: &str, lang: Language) -> bool {
    match lang {
        Language::Rust => matches!(
            word,
            "as" | "async" | "await" | "break" | "const" | "continue" | "crate" | "dyn" | "else"
                | "enum" | "extern" | "false" | "fn" | "for" | "if" | "impl" | "in" | "let"
                | "loop" | "match" | "mod" | "move" | "mut" | "pub" | "ref" | "return" | "self"
                | "Self" | "static" | "struct" | "super" | "trait" | "true" | "type" | "unsafe"
                | "use" | "where" | "while"
        ),
        Language::JsTs => matches!(
            word,
            "as" | "async" | "await" | "break" | "case" | "catch" | "class" | "const" | "continue"
                | "default" | "delete" | "do" | "else" | "enum" | "export" | "extends" | "false"
                | "finally" | "for" | "from" | "function" | "if" | "implements" | "import" | "in"
                | "instanceof" | "interface" | "let" | "new" | "null" | "of" | "private"
                | "protected" | "public" | "readonly" | "return" | "static" | "super" | "switch"
                | "this" | "throw" | "true" | "try" | "type" | "typeof" | "undefined" | "var"
                | "void" | "while" | "yield"
        ),
        Language::Python => matches!(
            word,
            "and" | "as" | "assert" | "async" | "await" | "break" | "class" | "continue" | "def"
                | "del" | "elif" | "else" | "except" | "False" | "finally" | "for" | "from"
                | "global" | "if" | "import" | "in" | "is" | "lambda" | "None" | "nonlocal"
                | "not" | "or" | "pass" | "raise" | "return" | "True" | "try" | "while" | "with"
                | "yield" | "match" | "case"
        ),
        Language::Shell => matches!(
            word,
            "if" | "then" | "else" | "elif" | "fi" | "for" | "in" | "do" | "done" | "while"
                | "until" | "case" | "esac" | "function" | "return" | "local" | "export"
                | "unset" | "readonly" | "shift" | "exit" | "set" | "true" | "false"
        ),
        Language::Go => matches!(
            word,
            "break" | "case" | "chan" | "const" | "continue" | "default" | "defer" | "else"
                | "fallthrough" | "false" | "for" | "func" | "go" | "goto" | "if" | "import"
                | "interface" | "map" | "nil" | "package" | "range" | "return" | "select"
                | "struct" | "switch" | "true" | "type" | "var"
        ),
        Language::Sql => matches_sql_keyword(word),
        Language::CStyle => matches!(
            word,
            "auto" | "break" | "case" | "catch" | "class" | "const" | "continue" | "default"
                | "do" | "else" | "enum" | "extern" | "false" | "final" | "for" | "func" | "if"
                | "import" | "inline" | "interface" | "let" | "namespace" | "new" | "nil"
                | "null" | "nullptr" | "override" | "package" | "private" | "protected" | "pub"
                | "public" | "return" | "sizeof" | "static" | "struct" | "switch" | "template"
                | "this" | "throw" | "true" | "try" | "typedef" | "typename" | "union" | "using"
                | "var" | "virtual" | "void" | "volatile" | "while"
        ),
        Language::Css => matches!(
            word,
            "important" | "from" | "to" | "and" | "not" | "only" | "media" | "keyframes"
        ),
        _ => false,
    }
}

fn is_builtin_type(word: &str, lang: Language) -> bool {
    match lang {
        Language::Rust => matches!(
            word,
            "bool" | "char" | "str" | "u8" | "u16" | "u32" | "u64" | "u128" | "usize" | "i8"
                | "i16" | "i32" | "i64" | "i128" | "isize" | "f32" | "f64" | "String" | "Vec"
                | "Option" | "Result" | "Box" | "Arc" | "Rc" | "HashMap" | "HashSet"
        ),
        Language::JsTs => matches!(
            word,
            "string" | "number" | "boolean" | "any" | "unknown" | "never" | "object" | "symbol"
                | "bigint" | "Promise" | "Array" | "Record" | "Map" | "Set"
        ),
        Language::Python => matches!(
            word,
            "int" | "float" | "str" | "bool" | "bytes" | "list" | "dict" | "set" | "tuple"
                | "object" | "type"
        ),
        Language::Go => matches!(
            word,
            "bool" | "byte" | "error" | "float32" | "float64" | "int" | "int8" | "int16"
                | "int32" | "int64" | "rune" | "string" | "uint" | "uint8" | "uint16" | "uint32"
                | "uint64" | "uintptr" | "any"
        ),
        Language::CStyle => matches!(
            word,
            "bool" | "char" | "double" | "float" | "int" | "long" | "short" | "signed"
                | "unsigned" | "size_t" | "uint8_t" | "uint32_t" | "uint64_t" | "int32_t"
                | "int64_t" | "String"
        ),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn assert_full_coverage(line: &str, lang: Language) -> Vec<Token> {
        let tokens = highlight_line(line, lang);
        let mut cursor = 0;
        for tok in &tokens {
            assert_eq!(tok.range.start, cursor, "gap or overlap in {line:?}");
            assert!(tok.range.start < tok.range.end);
            assert!(line.is_char_boundary(tok.range.start));
            assert!(line.is_char_boundary(tok.range.end));
            cursor = tok.range.end;
        }
        assert_eq!(cursor, line.len(), "tokens must cover full line");
        tokens
    }

    #[test]
    fn rust_keywords_types_macros_strings_and_comments() {
        let line = "pub fn run(n: usize) -> Option<String> { println!(\"hi\", 42); // ok";
        let tokens = assert_full_coverage(line, Language::Rust);
        let has = |slice: &str, kind: TokenKind| {
            tokens
                .iter()
                .any(|t| &line[t.range.clone()] == slice && t.kind == kind)
        };
        assert!(has("pub", TokenKind::Keyword));
        assert!(has("fn", TokenKind::Keyword));
        assert!(has("run", TokenKind::Function));
        assert!(has("usize", TokenKind::Type));
        assert!(has("Option", TokenKind::Type));
        assert!(has("println!", TokenKind::Macro));
        assert!(has("\"hi\"", TokenKind::String));
        assert!(has("42", TokenKind::Number));
        assert!(has("// ok", TokenKind::Comment));
    }

    #[test]
    fn json_and_diff_and_multibyte_utf8_are_safe() {
        let json = "  \"name\": \"café\", \"count\": 3, \"ok\": true";
        let tokens = assert_full_coverage(json, Language::Json);
        assert!(tokens.iter().any(|t| &json[t.range.clone()] == "\"name\"" && t.kind == TokenKind::Property));
        assert!(tokens.iter().any(|t| &json[t.range.clone()] == "\"café\"" && t.kind == TokenKind::String));
        assert!(tokens.iter().any(|t| &json[t.range.clone()] == "true" && t.kind == TokenKind::Keyword));

        assert_eq!(highlight_line("+added", Language::Diff)[0].kind, TokenKind::DiffAdd);
        assert_eq!(highlight_line("-removed", Language::Diff)[0].kind, TokenKind::DiffDel);
        assert_eq!(highlight_line("@@ -1,2 +1,2 @@", Language::Diff)[0].kind, TokenKind::DiffHunk);
    }

    #[test]
    fn long_lines_are_bounded() {
        let huge = "let x = 1; ".repeat(1000);
        let tokens = assert_full_coverage(&huge, Language::Rust);
        assert!(!tokens.is_empty());
    }

    #[test]
    fn toml_and_yaml_and_sql_tokens_stay_contiguous() {
        // Previously TOML searched for `range.end == key_end + 1` and broke when a value token
        // happened to end at the same unshifted offset (`foo = "ba"` -> key_end+1 = 5).
        let toml = "foo = \"ba\"";
        let tokens = assert_full_coverage(toml, Language::Toml);
        assert!(tokens.iter().any(|t| &toml[t.range.clone()] == "\"ba\"" && t.kind == TokenKind::String));

        let yaml = "name: \"value\"";
        let tokens = assert_full_coverage(yaml, Language::Yaml);
        assert!(tokens.iter().any(|t| &yaml[t.range.clone()] == "\"value\"" && t.kind == TokenKind::String));

        let sql = "select id from users where name = 'ana'";
        let tokens = assert_full_coverage(sql, Language::Sql);
        assert!(tokens.iter().any(|t| &sql[t.range.clone()] == "select" && t.kind == TokenKind::Keyword));
        assert!(tokens.iter().any(|t| &sql[t.range.clone()] == "from" && t.kind == TokenKind::Keyword));
    }
}
