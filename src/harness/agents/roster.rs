//! Who is in a tree, as a snapshot taken under the tree's lock: parentage and who still runs.
//! It decides who may message whom; it never touches an agent.

use super::{AgentId, ROOT, name};

pub struct Roster {
    parents: Vec<AgentId>,
    running: Vec<bool>,
}

impl Roster {
    pub fn new(parents: Vec<AgentId>, running: Vec<bool>) -> Self {
        Self { parents, running }
    }

    pub fn parent(&self, id: AgentId) -> Option<AgentId> {
        (id != ROOT).then(|| self.parents[id as usize])
    }

    pub fn running(&self, id: AgentId) -> bool {
        self.running.get(id as usize).copied().unwrap_or(false)
    }

    /// Whether `target` is a strict descendant of `ancestor`.
    pub fn within(&self, ancestor: AgentId, target: AgentId) -> bool {
        let mut at = target;
        while let Some(parent) = self.parent(at) {
            if parent == ancestor {
                return true;
            }
            at = parent;
        }
        false
    }

    /// `parent`, or an agent name (`a0` is the turn's own agent).
    pub fn target(&self, me: AgentId, text: &str) -> Result<AgentId, String> {
        let text = text.trim();
        if text == "parent" {
            return self
                .parent(me)
                .ok_or_else(|| "The turn's own agent has no parent.".to_string());
        }
        text.strip_prefix('a')
            .and_then(|n| n.parse::<AgentId>().ok())
            .filter(|n| (*n as usize) < self.parents.len())
            .ok_or_else(|| {
                format!("`{text}` is not an agent of this tree (use parent, a0, a1, ...).")
            })
    }

    /// Messages go to a running agent that is the sender's parent, one the sender started, or a
    /// sibling: nobody else.
    pub fn may_message(&self, me: AgentId, to: AgentId) -> Result<(), String> {
        if to == me {
            return Err("You cannot message yourself.".into());
        }
        if !self.running(to) {
            return Err(format!("{} has ended and reads nothing more.", name(to)));
        }
        let family = self.parent(me) == Some(to)
            || self.within(me, to)
            || (self.parent(me).is_some() && self.parent(me) == self.parent(to));
        if family {
            Ok(())
        } else {
            Err(format!(
                "{} is not your parent, an agent you started, or a sibling.",
                name(to)
            ))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // a0 -> a1 -> a2, a0 -> a3
    fn tree() -> Roster {
        Roster::new(vec![0, 0, 1, 0], vec![true, true, true, true])
    }

    #[test]
    fn messages_stay_in_the_family() {
        let r = tree();
        assert!(r.may_message(2, 1).is_ok(), "parent");
        assert!(r.may_message(1, 2).is_ok(), "child");
        assert!(r.may_message(1, 3).is_ok(), "sibling");
        assert!(r.may_message(0, 2).is_ok(), "any descendant");
        assert!(
            r.may_message(2, 0).is_err(),
            "a grandparent is not reachable"
        );
        assert!(r.may_message(2, 3).is_err(), "a cousin");
        assert!(r.may_message(1, 1).is_err());
    }

    #[test]
    fn targets_are_named_and_ended_agents_are_refused() {
        let mut r = tree();
        assert_eq!(r.target(2, "parent"), Ok(1));
        assert_eq!(r.target(1, "a3"), Ok(3));
        assert!(r.target(0, "parent").is_err());
        assert!(r.target(1, "a9").is_err());
        assert!(r.target(1, "bob").is_err());
        r.running[3] = false;
        assert!(r.may_message(1, 3).unwrap_err().contains("ended"));
    }
}
