//! Workspace hooks for saved work history: stable project ids from the configuration, where
//! the history is stored, keeping the work surface's project list current, and what happens
//! to a removed project's work.

use super::*;
use crate::work::ids::ProjectUid;
use crate::work::store::StorePaths;
use work::KnownProject;

impl Workspace {
    /// Takes the project's saved uid when it is valid and not already used by another project
    /// (a duplicated line must not merge two projects' history); otherwise keeps the new one.
    pub(super) fn restore_project_uid(&mut self, id: usize, saved: Option<&Option<String>>) {
        let Some(uid) = saved.and_then(|u| u.as_deref()).and_then(ProjectUid::parse) else {
            return;
        };
        if self.projects.iter().any(|p| p.uid == uid) {
            return;
        }
        if let Some(project) = self.projects.iter_mut().find(|p| p.id == id) {
            project.uid = uid;
        }
    }

    /// History lives beside the configuration file; demo mode (no file) saves nothing.
    pub(super) fn attach_work_store(&mut self, config: &Config, cx: &mut Context<Self>) {
        let paths = self
            .config_path
            .as_deref()
            .and_then(StorePaths::beside_config);
        self.sync_work_projects(cx);
        crate::work::sandbox::set_enabled(config.work_sandbox);
        crate::work::sandbox::set_network(config.work_network);
        crate::harness::auto::set_enabled(config.work_auto);
        let save = config.save_work_history;
        self.work
            .update(cx, |work, cx| work.attach_store(paths, save, cx));
    }

    /// Hands the current projects to the work surface, skipping allocation when unchanged.
    pub(super) fn sync_work_projects(&mut self, cx: &mut Context<Self>) {
        let same = {
            let current = self.work.read(cx).projects();
            current.len() == self.projects.len()
                && current.iter().zip(&self.projects).all(|(a, b)| {
                    a.id == b.id && a.uid == b.uid && a.name == b.name && a.path == b.path
                })
        };
        if same {
            return;
        }
        let projects: Vec<KnownProject> = self
            .projects
            .iter()
            .map(|p| KnownProject {
                id: p.id,
                uid: p.uid.clone(),
                name: p.name.clone(),
                path: p.path.clone(),
            })
            .collect();
        self.work
            .update(cx, |work, cx| work.set_projects(projects, cx));
    }

    /// A removed project's running commands are cancelled; its saved history stays on disk.
    pub(super) fn release_work_of(&mut self, project: usize, cx: &mut Context<Self>) {
        self.work
            .update(cx, |work, cx| work.release_project(project, cx));
    }

    pub(super) fn set_save_work_history(&mut self, save: bool, cx: &mut Context<Self>) {
        self.save_work_history = save;
        self.work
            .update(cx, |work, cx| work.set_save_history(save, cx));
        cx.notify();
    }
}
