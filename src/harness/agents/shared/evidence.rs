//! Shared evidence with provenance. Each item says who posted it, which lines of which file it
//! cites, whether its quote was found there, and a fingerprint of exactly those lines when it was
//! posted. A reader compares that with the file now, so a claim about code that has since
//! changed is shown as stale instead of being trusted. A claim is still only its author's word.

use std::collections::HashMap;

use crate::harness::agents::{AgentId, name};
use crate::harness::tools::coord::MAX_EVIDENCE;

#[derive(Clone)]
pub struct Item {
    pub author: AgentId,
    pub path: String,
    pub start: u32,
    pub end: u32,
    pub claim: String,
    /// The quote was found in the cited lines when this was posted.
    pub quoted: bool,
    /// Fingerprint of the cited lines when this was posted.
    pub lines: String,
}

/// Evidence `eN` is `items[N - 1]`.
#[derive(Default)]
pub struct Ledger {
    items: Vec<Item>,
}

impl Ledger {
    pub fn post(&mut self, item: Item) -> Result<u32, String> {
        if self.items.len() >= MAX_EVIDENCE {
            return Err(format!(
                "the tree holds at most {MAX_EVIDENCE} pieces of evidence"
            ));
        }
        let same = |o: &Item| {
            (o.path.as_str(), o.start, o.end, o.claim.as_str())
                == (
                    item.path.as_str(),
                    item.start,
                    item.end,
                    item.claim.as_str(),
                )
        };
        if let Some(i) = self.items.iter().position(same) {
            return Err(format!("this is already posted as e{}", i + 1));
        }
        self.items.push(item);
        Ok(self.items.len() as u32)
    }

    pub fn items(&self) -> Vec<Item> {
        self.items.clone()
    }
}

/// Lines `start..=end` (1-based) of `text`, or why they are not there.
pub fn excerpt(text: &str, start: u32, end: u32) -> Result<String, String> {
    let lines: Vec<&str> = text.lines().collect();
    if start == 0 || end < start || end as usize > lines.len() {
        return Err(format!(
            "the file has {} lines; lines {start}-{end} are not all there",
            lines.len()
        ));
    }
    Ok(lines[start as usize - 1..end as usize].join("\n"))
}

/// What the cited lines are now: their fingerprint, or why there is none.
pub type Now = Result<String, String>;

/// One line per item, with whether its lines still match. `now` holds the current fingerprint of
/// each `path:start-end` (see [`key`]).
pub fn render(items: &[Item], now: &HashMap<String, Now>) -> String {
    if items.is_empty() {
        return "No evidence has been posted.".into();
    }
    let mut lines = Vec::new();
    for (i, item) in items.iter().enumerate() {
        let state = match now.get(&key(item)) {
            Some(Ok(current)) if *current == item.lines => "current".to_string(),
            Some(Ok(_)) => "STALE: the cited lines changed after this was posted".to_string(),
            Some(Err(why)) => format!("STALE: {why}"),
            None => "unchecked".to_string(),
        };
        let quote = if item.quoted {
            "quote verified"
        } else {
            "no quote"
        };
        let claim = serde_json::to_string(&item.claim).unwrap_or_default();
        lines.push(format!(
            "e{} · by {} · {}:{}-{} · {quote} · {state}\n    claim: {claim}",
            i + 1,
            name(item.author),
            item.path,
            item.start,
            item.end
        ));
    }
    lines.join("\n")
}

pub fn key(item: &Item) -> String {
    format!("{}:{}-{}", item.path, item.start, item.end)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(claim: &str, lines: &str) -> Item {
        Item {
            author: 2,
            path: "lib/math.sh".into(),
            start: 1,
            end: 2,
            claim: claim.into(),
            quoted: true,
            lines: lines.into(),
        }
    }

    #[test]
    fn excerpts_must_be_inside_the_file() {
        assert_eq!(excerpt("a\nb\nc\n", 2, 3).unwrap(), "b\nc");
        assert!(excerpt("a\nb\n", 2, 3).is_err());
        assert!(excerpt("a\nb\n", 0, 1).is_err());
    }

    #[test]
    fn evidence_names_its_author_and_goes_stale_when_its_lines_change() {
        let mut l = Ledger::default();
        assert_eq!(l.post(item("add subtracts", "f1")).unwrap(), 1);
        assert!(
            l.post(item("add subtracts", "f1"))
                .unwrap_err()
                .contains("e1")
        );
        let items = l.items();
        let mut now = HashMap::new();
        now.insert(key(&items[0]), Ok("f1".to_string()));
        let text = render(&items, &now);
        assert!(text.contains("e1 · by a2 · lib/math.sh:1-2 · quote verified · current"));
        now.insert(key(&items[0]), Ok("f2".to_string()));
        assert!(render(&items, &now).contains("STALE: the cited lines changed"));
        now.insert(key(&items[0]), Err("lib/math.sh does not exist".into()));
        assert!(render(&items, &now).contains("STALE: lib/math.sh does not exist"));
    }

    #[test]
    fn the_ledger_is_bounded() {
        let mut l = Ledger::default();
        for i in 0..MAX_EVIDENCE {
            l.post(item(&format!("claim {i}"), "f")).unwrap();
        }
        assert!(l.post(item("more", "f")).is_err());
    }
}
