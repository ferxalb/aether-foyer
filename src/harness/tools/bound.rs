//! The size bound on every tool result the model reads.

/// Largest tool result sent to the model, in bytes.
pub const RESULT_LIMIT: usize = 24 * 1024;

/// Bounds `text` to [`RESULT_LIMIT`], keeping its head and tail with a marker between.
pub fn bounded(text: &str) -> String {
    if text.len() <= RESULT_LIMIT {
        return text.to_string();
    }
    let half = RESULT_LIMIT / 2;
    let mut head = half;
    while !text.is_char_boundary(head) {
        head -= 1;
    }
    let mut tail = text.len() - half;
    while !text.is_char_boundary(tail) {
        tail += 1;
    }
    let cut = tail - head;
    format!(
        "{}\n[… {cut} bytes not shown …]\n{}",
        &text[..head],
        &text[tail..]
    )
}
