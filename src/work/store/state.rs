//! `state.json`: which session each project shows and which sessions are archived.
//! Replaced atomically, independently of the session logs.

use std::collections::{BTreeMap, BTreeSet};

use serde_json::{Value, json};

use crate::work::ids::{ProjectUid, SessionId};

#[derive(Clone, Debug, Default, PartialEq)]
pub struct State {
    pub selected: BTreeMap<ProjectUid, SessionId>,
    pub archived: BTreeSet<SessionId>,
}

impl State {
    pub fn encode(&self) -> String {
        let selected: serde_json::Map<String, Value> = self
            .selected
            .iter()
            .map(|(project, session)| (project.to_string(), session.hex().into()))
            .collect();
        let archived: Vec<_> = self.archived.iter().map(|id| id.hex()).collect();
        json!({ "v": 1, "selected": selected, "archived": archived }).to_string()
    }

    /// Unreadable or newer state is treated as empty; it carries no history.
    pub fn decode(text: &str) -> Self {
        let Ok(value) = serde_json::from_str::<Value>(text) else {
            return Self::default();
        };
        if value["v"] != 1 {
            return Self::default();
        }
        let selected = value["selected"]
            .as_object()
            .into_iter()
            .flatten()
            .filter_map(|(project, session)| {
                Some((
                    ProjectUid::parse(project)?,
                    SessionId::parse(session.as_str()?)?,
                ))
            })
            .collect();
        let archived = value["archived"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|id| SessionId::parse(id.as_str()?))
            .collect();
        Self { selected, archived }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_and_ignores_garbage() {
        let mut state = State::default();
        state
            .selected
            .insert(ProjectUid::parse("abc").unwrap(), SessionId(7));
        state.archived.insert(SessionId(8));
        assert_eq!(State::decode(&state.encode()), state);
        assert_eq!(State::decode("{"), State::default());
        assert_eq!(State::decode(r#"{"v":9,"selected":{}}"#), State::default());
        let partial =
            r#"{"v":1,"selected":{"ok":"0000000000000007","bad id":"0000000000000001","x":3}}"#;
        let partial = State::decode(partial);
        assert_eq!(partial.selected.len(), 1);
        assert!(partial.archived.is_empty());
    }
}
