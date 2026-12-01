use super::*;
use serde_json::{Value, json};

impl Workspace {
    pub(in crate::workspace::root) fn workspace_snapshot(&self, project: usize) -> Value {
        let tabs: Vec<_> = self.project_sessions(project).collect();
        if tabs.is_empty() {
            let mut saved = self
                .saved_workspaces
                .get(&project)
                .cloned()
                .unwrap_or(Value::Null);
            if !self.remember_commands {
                if let Some(tabs) = saved.get_mut("tabs").and_then(Value::as_array_mut) {
                    for tab in tabs {
                        if let Some(object) = tab.as_object_mut() {
                            object.remove("command");
                        }
                    }
                }
            }
            return saved;
        }
        let ids: Vec<_> = tabs.iter().map(|t| t.id).collect();
        json!({
            "tabs": tabs.iter().map(|t| json!({
                "kind": t.kind.key(), "name": t.name.as_ref().map(|n| n.to_string()),
                "command": if self.remember_commands { Some(t.command.to_string()) } else { None },
            })).collect::<Vec<_>>(),
            "active": self.active.get(&project).and_then(|id| ids.iter().position(|i| i == id)),
            "layout": self.layouts.get(&project).map(|p| p.snapshot(&ids)),
        })
    }

    pub(in crate::workspace::root) fn restore_workspace(
        &mut self,
        project: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(saved) = self.saved_workspaces.remove(&project) else {
            return;
        };
        let Some(tabs) = saved["tabs"].as_array() else {
            return;
        };
        let mut ids = Vec::new();
        for tab in tabs {
            let before = self.next_session;
            let kind = tab["kind"].as_str().and_then(AgentKind::from_key);
            match kind {
                Some(AgentKind::Custom) => {
                    if let Some(command) = tab["command"].as_str() {
                        self.launch_command(command, project, window, cx);
                    }
                }
                Some(kind) => self.launch_agent(kind, project, window, cx),
                None => {}
            }
            let id = self
                .terminals
                .last()
                .filter(|t| t.id == before)
                .map(|t| t.id);
            if let Some(id) = id {
                self.rename_session(id, tab["name"].as_str().unwrap_or(""), cx);
            }
            ids.push(id);
        }
        if let Some(layout) = crate::panes::Panes::restore(&saved["layout"], &ids) {
            self.active.insert(project, layout.focused_session());
            self.layouts.insert(project, layout);
        } else if let Some(id) = saved["active"]
            .as_u64()
            .and_then(|n| ids.get(n as usize))
            .copied()
            .flatten()
        {
            self.select_session(project, id, cx);
        }
        if ids.iter().any(Option::is_none) {
            // Keep the original recipe if nothing could be started, so retry remains possible.
            if ids.iter().all(Option::is_none) {
                self.saved_workspaces.insert(project, saved);
            }
            self.agent_notice = Some("Some sessions could not be restored. Check the installed agents and project folder.".into());
        }
        cx.notify();
    }
}
