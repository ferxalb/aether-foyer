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
        let status = self.status_mode(cwd);
        if !hooks && status != StatusMode::Active {
            return None;
        }
        let base = self.data_dir()?;
        match self.write_tracking(&base, cwd, launch_id, hooks, status == StatusMode::Active) {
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

    /// Off without the opt-in; otherwise active unless a status line already exists.
    fn status_mode(&mut self, cwd: &Path) -> StatusMode {
        if !self.usage.claude {
            return StatusMode::Off;
        }
        match claude_settings::existing_status_line(
            cwd,
            self.usage.user_dir.as_deref(),
            &self.usage.managed_dir,
        ) {
            Some(origin) => {
                self.agent_notice = Some(
                    format!(
                        "Your Claude Code status line in {} was kept, so Foyer reads no usage from this session.",
                        origin.label()
                    )
                    .into(),
                );
                StatusMode::Kept(origin)
            }
            None => StatusMode::Active,
        }
    }

    fn write_tracking(
        &self,
        base: &Path,
        cwd: &Path,
        launch_id: &str,
        hooks: bool,
        status_line: bool,
    ) -> std::io::Result<PathBuf> {
        let exe = std::env::current_exe()?;
        let settings = if status_line {
            claude_settings::write_settings(base, &exe, hooks)?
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
