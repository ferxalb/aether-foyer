//! What the agents of a tree share (cut 005.4.2): messages, a task board, evidence and proposals.
//! It lives inside the tree's one mutex, so each operation is atomic and no lock order exists.
//! Everything here is data written by agents; none of it grants authority, and none of it is
//! stored: a stopped turn leaves nothing to restart.

pub mod disk;
pub mod evidence;
pub mod mailbox;
pub mod proposals;
pub mod tasks;

#[cfg(test)]
mod proposals_tests;

use crate::harness::agents::AgentId;

#[derive(Default)]
pub struct Shared {
    pub mailbox: mailbox::Mailbox,
    pub tasks: tasks::Board,
    pub evidence: evidence::Ledger,
    pub proposals: proposals::Book,
}

impl Shared {
    /// An agent ended: it reads nothing more, and what it still owned is open again.
    pub fn agent_ended(&mut self, id: AgentId) {
        self.mailbox.close(id);
        self.tasks.release(id);
    }
}

/// `t3` or `3` as a number (`prefix` is the id's letter).
pub fn parse_id(prefix: char, text: &str) -> Result<u32, String> {
    let t = text.trim();
    t.strip_prefix(prefix)
        .unwrap_or(t)
        .parse()
        .ok()
        .filter(|n| *n > 0)
        .ok_or_else(|| format!("`{text}` is not an id (use {prefix}1, {prefix}2, ...)."))
}

pub fn parse_ids(prefix: char, texts: &[String]) -> Result<Vec<u32>, String> {
    texts.iter().map(|t| parse_id(prefix, t)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_parse_with_or_without_their_letter() {
        assert_eq!(parse_id('t', "t3"), Ok(3));
        assert_eq!(parse_id('p', " 12 "), Ok(12));
        assert!(parse_id('t', "p3").is_err());
        assert!(parse_id('t', "t0").is_err());
        assert!(parse_ids('t', &["t1".into(), "x".into()]).is_err());
    }

    #[test]
    fn an_ended_agent_loses_its_inbox_and_its_tasks() {
        let mut s = Shared::default();
        s.tasks.add(0, "work", &[]).unwrap();
        s.tasks.claim(1, 1).unwrap();
        s.mailbox.send(0, 1, "hello").unwrap();
        s.agent_ended(1);
        assert_eq!(s.mailbox.unread(1), 0);
        assert!(s.tasks.claim(2, 1).is_ok());
    }
}
