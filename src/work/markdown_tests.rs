use super::*;

fn text(t: &str) -> Span {
    Span::Text(t.into())
}

#[test]
fn blocks_of_a_typical_response() {
    let doc = Doc::parse(
        "# Plan\n\nFirst read the file,\nthen fix it.\n\n- one\n  - nested\n2. two\n> quoted\n\n---\n```rust\nfn main() {}\n```\nafter",
    );
    assert_eq!(
        doc.blocks,
        vec![
            Block::Heading { level: 1, text: "Plan".into() },
            Block::Paragraph("First read the file, then fix it.".into()),
            Block::Item { marker: Marker::Bullet, depth: 0, text: "one".into() },
            Block::Item { marker: Marker::Bullet, depth: 1, text: "nested".into() },
            Block::Item { marker: Marker::Number(2), depth: 0, text: "two".into() },
            Block::Quote("quoted".into()),
            Block::Rule,
            Block::Code { lang: "rust".into(), lines: vec!["fn main() {}".into()], closed: true },
            Block::Paragraph("after".into()),
        ]
    );
}

#[test]
fn inline_spans_links_and_safety() {
    assert_eq!(
        spans("use `cargo test` **now**, _maybe_ ~~old~~ [docs](https://x.test) a*b"),
        vec![
            text("use "),
            Span::Code("cargo test".into()),
            text(" "),
            Span::Strong("now".into()),
            text(", "),
            Span::Emph("maybe".into()),
            text(" "),
            Span::Strike("old".into()),
            text(" "),
            Span::Link {
                text: "docs".into(),
                url: "https://x.test".into(),
            },
            text(" a*b"),
        ]
    );
    // Unsafe schemes stay plain text and never become clickable links.
    assert_eq!(
        spans("[click](javascript:alert(1)) and [local](file:///etc/passwd)"),
        vec![text("click (javascript:alert(1)) and local (file:///etc/passwd)")]
    );
    // Bare https/http URLs auto-link without trailing punctuation.
    assert_eq!(
        spans("see https://example.com/docs?a=1, and (http://local.test/x)."),
        vec![
            text("see "),
            Span::Link {
                text: "https://example.com/docs?a=1".into(),
                url: "https://example.com/docs?a=1".into(),
            },
            text(", and ("),
            Span::Link {
                text: "http://local.test/x".into(),
                url: "http://local.test/x".into(),
            },
            text(")."),
        ]
    );
    // Unclosed markers stay as typed; `snake_case` is not emphasis.
    assert_eq!(
        spans("an `open and snake_case"),
        vec![text("an `open and snake_case")]
    );
}

#[test]
fn tables_parse_with_alignment_and_stream_incrementally() {
    let src = "\
Intro

| Name | Count | Status |
| :--- | :---: | ---: |
| `alpha` | 42 | **ok** |
| beta\\|gamma | 7 | done |

After";
    let doc = Doc::parse(src);
    assert_eq!(
        doc.blocks,
        vec![
            Block::Paragraph("Intro".into()),
            Block::Table {
                headers: vec!["Name".into(), "Count".into(), "Status".into()],
                alignments: vec![Align::Left, Align::Center, Align::Right],
                rows: vec![
                    vec!["`alpha`".into(), "42".into(), "**ok**".into()],
                    vec!["beta|gamma".into(), "7".into(), "done".into()],
                ],
            },
            Block::Paragraph("After".into()),
        ]
    );
    let mut streamed = Doc::default();
    for end in (1..=src.len()).filter(|e| src.is_char_boundary(*e)) {
        streamed.update(&src[..end]);
    }
    assert_eq!(streamed.blocks, doc.blocks);
}

#[test]
fn streaming_reparses_only_the_last_block() {
    let block = "# Title\n\nA paragraph that is long enough.\n\n```sh\necho one\necho two\n```\n\n";
    let full = format!("{}Done now.", block.repeat(30));
    let full = full.as_str();
    let mut doc = Doc::default();
    for end in (1..=full.len()).filter(|e| full.is_char_boundary(*e)) {
        doc.update(&full[..end]);
    }
    assert_eq!(doc.blocks, Doc::parse(full).blocks, "the streamed parse matches a full parse");
    // A full parse per character would be ~n²/2 bytes; growing from the last block is far less.
    let quadratic = full.len() * full.len() / 2;
    assert!(doc.parsed_bytes * 20 < quadratic, "{} vs {quadratic}", doc.parsed_bytes);
}

#[test]
fn an_open_fence_is_code_until_it_closes() {
    let doc = Doc::parse("```\nlet x = 1;\n");
    assert_eq!(
        doc.blocks,
        vec![Block::Code { lang: String::new(), lines: vec!["let x = 1;".into()], closed: false }]
    );
}

#[test]
fn work_is_bounded() {
    let long = "word ".repeat(5000);
    let doc = Doc::parse(&long);
    assert!(doc.blocks.len() >= 5, "a long paragraph is split");
    assert!(doc.blocks.iter().all(|b| matches!(b, Block::Paragraph(t) if t.len() <= MAX_PARAGRAPH)));
    let mut grown = Doc::default();
    grown.update(&long[..long.len() / 2]);
    grown.update(&long);
    assert_eq!(grown.blocks, doc.blocks, "split paragraphs regrow without duplicates");
    let many: String = (0..MAX_BLOCKS + 50).map(|i| format!("# h{i}\n")).collect();
    assert_eq!(Doc::parse(&many).blocks.len(), MAX_BLOCKS + 1);
    let deep = Doc::parse(&format!("{}- deep", " ".repeat(40)));
    assert!(matches!(deep.blocks[0], Block::Item { depth: MAX_DEPTH, .. }));
}
