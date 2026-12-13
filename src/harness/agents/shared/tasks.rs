//! The tree's shared task board: tasks with at most one owner, claimed atomically (every call
//! runs under the tree's lock), and dependencies that can never form a cycle. A task whose
//! owner ends without completing it reopens, so work is never stranded by a stopped agent.

use crate::harness::agents::{AgentId, name};
use crate::harness::tools::coord::{MAX_DEPS, MAX_TASKS, MAX_TITLE};

#[derive(Clone, Debug, PartialEq)]
pub enum State {
    Open,
    Claimed(AgentId),
    /// The owner says it is done. Nothing Foyer observed backs that up.
    Reported {
        by: AgentId,
        result: String,
    },
    /// The turn's own agent confirmed it against a proposal that was applied and succeeded.
    Verified {
        by: AgentId,
        result: String,
        proof: u32,
    },
}

pub struct Task {
    pub title: String,
    pub creator: AgentId,
    pub deps: Vec<u32>,
    pub state: State,
}

/// Task `tN` is `tasks[N - 1]`.
#[derive(Default)]
pub struct Board {
    tasks: Vec<Task>,
}

impl State {
    /// Reported or verified: what dependents wait for.
    pub fn finished(&self) -> bool {
        matches!(self, Self::Reported { .. } | Self::Verified { .. })
    }
}

impl Board {
    fn get(&self, id: u32) -> Result<&Task, String> {
        (id as usize)
            .checked_sub(1)
            .and_then(|i| self.tasks.get(i))
            .ok_or_else(|| format!("There is no task t{id}."))
    }

    fn get_mut(&mut self, id: u32) -> Result<&mut Task, String> {
        (id as usize)
            .checked_sub(1)
            .and_then(|i| self.tasks.get_mut(i))
            .ok_or_else(|| format!("There is no task t{id}."))
    }

    /// Creates a task that waits for `after` (tasks that already exist, so no cycle is possible).
    pub fn add(&mut self, creator: AgentId, title: &str, after: &[u32]) -> Result<u32, String> {
        if self.tasks.len() >= MAX_TASKS {
            return Err(format!("the board holds at most {MAX_TASKS} tasks"));
        }
        if title.len() > MAX_TITLE || after.len() > MAX_DEPS {
            return Err("the title or the dependency list is too long".into());
        }
        let mut deps = Vec::new();
        for id in after {
            self.get(*id)?;
            if !deps.contains(id) {
                deps.push(*id);
            }
        }
        self.tasks.push(Task {
            title: title.into(),
            creator,
            deps,
            state: State::Open,
        });
        Ok(self.tasks.len() as u32)
    }

    /// Whether `target` is reachable from `from` by following dependencies (or is `from`).
    fn reaches(&self, from: u32, target: u32) -> bool {
        let mut seen = vec![false; self.tasks.len() + 1];
        let mut stack = vec![from];
        while let Some(t) = stack.pop() {
            if t == target {
                return true;
            }
            if std::mem::replace(&mut seen[t as usize], true) {
                continue;
            }
            stack.extend(self.tasks[t as usize - 1].deps.iter().copied());
        }
        false
    }

    /// Makes `task` wait for `on`. Only the task's creator, only while it is open, and never in
    /// a way that makes a task wait, directly or not, for itself.
    pub fn depend(&mut self, me: AgentId, task: u32, on: u32) -> Result<(), String> {
        let t = self.get(task)?;
        self.get(on)?;
        if t.creator != me {
            return Err(format!(
                "only {}, which created t{task}, can add dependencies to it",
                name(t.creator)
            ));
        }
        if t.state != State::Open {
            return Err(format!("t{task} is no longer open"));
        }
        if t.deps.contains(&on) {
            return Ok(());
        }
        if t.deps.len() >= MAX_DEPS {
            return Err(format!("a task waits for at most {MAX_DEPS} others"));
        }
        if on == task || self.reaches(on, task) {
            return Err(format!(
                "t{task} cannot wait for t{on}: that would make a dependency cycle"
            ));
        }
        self.get_mut(task)?.deps.push(on);
        Ok(())
    }

    pub fn claim(&mut self, me: AgentId, id: u32) -> Result<(), String> {
        let t = self.get(id)?;
        match &t.state {
            State::Open => {}
            State::Claimed(by) => return Err(format!("t{id} is already claimed by {}", name(*by))),
            State::Reported { .. } | State::Verified { .. } => {
                return Err(format!("t{id} is already done"));
            }
        }
        if let Some(wait) = t
            .deps
            .iter()
            .find(|d| !self.tasks[**d as usize - 1].state.finished())
        {
            return Err(format!("t{id} waits for t{wait}, which is not done"));
        }
        self.get_mut(id)?.state = State::Claimed(me);
        Ok(())
    }

    pub fn complete(&mut self, me: AgentId, id: u32, result: &str) -> Result<(), String> {
        let t = self.get_mut(id)?;
        if t.state != State::Claimed(me) {
            return Err(format!(
                "t{id} is not claimed by {}; claim it first",
                name(me)
            ));
        }
        t.state = State::Reported {
            by: me,
            result: result.into(),
        };
        Ok(())
    }

    /// Reopens what `agent` still owned; returns how many tasks.
    /// Marks a reported task verified by proposal `proof`, which the caller has confirmed was
    /// applied and succeeded. Dependents already treat a reported task as finished; this only
    /// records that Foyer saw evidence.
    pub fn verify(&mut self, id: u32, proof: u32) -> Result<(), String> {
        let t = self.get_mut(id)?;
        let State::Reported { by, result } = t.state.clone() else {
            return Err(format!(
                "t{id} has not been reported done, or is already verified"
            ));
        };
        t.state = State::Verified { by, result, proof };
        Ok(())
    }

    pub fn release(&mut self, agent: AgentId) -> usize {
        let mut n = 0;
        for t in &mut self.tasks {
            if t.state == State::Claimed(agent) {
                t.state = State::Open;
                n += 1;
            }
        }
        n
    }

    pub fn render(&self) -> String {
        if self.tasks.is_empty() {
            return "The board is empty.".into();
        }
        let done = |d: &u32| self.tasks[*d as usize - 1].state.finished();
        let mut lines = Vec::new();
        for (i, t) in self.tasks.iter().enumerate() {
            let state = match &t.state {
                State::Open if t.deps.iter().all(done) => "ready".to_string(),
                State::Open => "waiting".to_string(),
                State::Claimed(by) => format!("claimed by {}", name(*by)),
                State::Reported { by, .. } => {
                    format!("reported done by {}, unverified", name(*by))
                }
                State::Verified { by, proof, .. } => {
                    format!("done by {}, verified by p{proof}", name(*by))
                }
            };
            let after = if t.deps.is_empty() {
                String::new()
            } else {
                let ids: Vec<String> = t.deps.iter().map(|d| format!("t{d}")).collect();
                format!(" · after {}", ids.join(", "))
            };
            let title = serde_json::to_string(&t.title).unwrap_or_default();
            lines.push(format!("t{} · {state}{after} · {title}", i + 1));
            if let State::Reported { result, .. } | State::Verified { result, .. } = &t.state {
                let result = serde_json::to_string(result).unwrap_or_default();
                lines.push(format!("    reported result: {result}"));
            }
        }
        lines.join("\n")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn board() -> Board {
        let mut b = Board::default();
        b.add(0, "first", &[]).unwrap();
        b.add(0, "second", &[1]).unwrap();
        b
    }

    #[test]
    fn a_task_has_one_owner_and_waits_for_its_dependencies() {
        let mut b = board();
        assert!(b.claim(1, 2).unwrap_err().contains("waits for t1"));
        b.claim(1, 1).unwrap();
        assert!(b.claim(2, 1).unwrap_err().contains("claimed by a1"));
        assert!(b.complete(2, 1, "x").is_err(), "only the owner completes");
        b.complete(1, 1, "found it").unwrap();
        b.claim(2, 2).unwrap();
        assert!(b.render().contains("t1 · reported done by a1, unverified"));
        assert!(b.render().contains("t2 · claimed by a2 · after t1"));
    }

    #[test]
    fn dependencies_can_never_form_a_cycle() {
        let mut b = board();
        b.add(0, "third", &[2]).unwrap();
        assert!(b.add(0, "bad", &[9]).is_err(), "unknown dependency");
        assert!(b.depend(0, 1, 1).unwrap_err().contains("cycle"));
        assert!(b.depend(0, 1, 2).unwrap_err().contains("cycle"));
        assert!(b.depend(0, 1, 3).unwrap_err().contains("cycle"), "indirect");
        b.depend(0, 3, 1).unwrap();
        assert!(
            b.depend(0, 3, 1).is_ok(),
            "an existing edge is not an error"
        );
        assert!(b.depend(1, 2, 3).is_err(), "only the creator adds edges");
        b.claim(1, 1).unwrap();
        assert!(b.depend(0, 1, 3).unwrap_err().contains("no longer open"));
    }

    #[test]
    fn a_task_reopens_when_its_owner_ends_without_completing_it() {
        let mut b = board();
        b.claim(1, 1).unwrap();
        assert_eq!(b.release(1), 1);
        b.claim(2, 1).unwrap();
        b.complete(2, 1, "ok").unwrap();
        assert_eq!(b.release(2), 0, "finished work stays finished");
    }

    #[test]
    fn reported_completion_is_not_verified_completion() {
        let mut b = board();
        assert!(b.verify(1, 1).is_err(), "nothing was reported yet");
        b.claim(1, 1).unwrap();
        assert!(b.verify(1, 1).is_err(), "claimed is not reported");
        b.complete(1, 1, "fixed").unwrap();
        assert!(b.render().contains("reported done by a1, unverified"));
        b.claim(2, 2).unwrap();
        b.verify(1, 7).unwrap();
        assert!(b.render().contains("t1 · done by a1, verified by p7"));
        assert!(b.verify(1, 8).is_err(), "verified once");
    }

    #[test]
    fn the_board_is_bounded() {
        let mut b = Board::default();
        for _ in 0..MAX_TASKS {
            b.add(0, "t", &[]).unwrap();
        }
        assert!(b.add(0, "one more", &[]).is_err());
        assert!(Board::default().get(0).is_err());
    }
}
