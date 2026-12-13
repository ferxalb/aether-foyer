//! Per-launch settings for Claude Code: the optional hooks and the optional status line.
//! Both ride in one `--settings` file; neither touches the user's own settings, and an
//! existing status line is never replaced.

use super::*;
use crate::usage::{LaunchMode, StatusMode, claude_settings};
use std::path::Path;

impl Workspace {
    /// Sets up tracking for a Claude Code launch, returning `(data dir, settings file)` when
    /// anything needs to be injected. Failure never blocks the launch.
    pub(in crate::workspace::root) fn prepare_tracking(
        &mut self,
        kind: AgentKind,
        cwd: &Path,
        launch_id: &str,
    ) -> Option<(PathBuf, PathBuf)> {
        let hooks = self.track_claude;
        if kind != AgentKind::Claude || !(hooks || self.usage.claude) {
            return None;
        }
        let (status, bridge) = self.status_mode(cwd);
        let collects = matches!(status, StatusMode::Active | StatusMode::Bridged(_));
        if !hooks && !collects {
            return None;
        }
        let base = self.data_dir()?;
        match self.write_tracking(&base, cwd, launch_id, hooks, collects, bridge.as_ref()) {
            Ok(settings) => {
                self.usage
                    .store
                    .note_launch(launch_id, LaunchMode { hooks, status });
                Some((base, settings))
            }
            Err(error) => {
                self.agent_notice = Some(
                    format!("Tracking is unavailable ({error}). Claude Code started without it.")
                        .into(),
                );
                None
            }
        }
    }

    /// Off without the opt-in; otherwise active unless a status line already exists. An
    /// existing one is only ever forwarded to with the user's consent (the second value is
    /// the entry to forward to); managed policy is always left alone.
    fn status_mode(&mut self, cwd: &Path) -> (StatusMode, Option<serde_json::Value>) {
        if !self.usage.claude {
            return (StatusMode::Off, None);
        }
        let found = claude_settings::find_status_line(
            cwd,
            self.usage.user_dir.as_deref(),
            &self.usage.managed_dir,
        );
        let Some((origin, existing)) = found else {
            return (StatusMode::Active, None);
        };
        if self.usage.bridge && claude_settings::bridgeable(origin, &existing) {
            return (StatusMode::Bridged(origin), Some(existing));
        }
        let hint = if origin == claude_settings::Origin::Managed {
            ""
        } else {
            " Allow forwarding in Settings › Agents to collect usage through it."
        };
        self.agent_notice = Some(
            format!(
                "Your Claude Code status line in {} was kept, so Foyer reads no usage from this session.{hint}",
                origin.label()
            )
            .into(),
        );
        (StatusMode::Kept(origin), None)
    }

    fn write_tracking(
        &self,
        base: &Path,
        cwd: &Path,
        launch_id: &str,
        hooks: bool,
        status_line: bool,
        bridge: Option<&serde_json::Value>,
    ) -> std::io::Result<PathBuf> {
        let exe = std::env::current_exe()?;
        let settings = if status_line {
            claude_settings::write_settings(base, &exe, hooks, bridge.map(|v| (launch_id, v)))?
        } else {
            agent::write_hooks_settings(base, &exe)?
        };
        let launch = agent::Launch {
            id: launch_id.to_string(),
            kind: AgentKind::Claude,
            project: cwd.to_path_buf(),
            tracked: true,
            started_ms: agent::now_ms(),
        };
        agent::write_launch(base, &launch)?;
        Ok(settings)
    }
}
