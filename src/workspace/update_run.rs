//! Driving the updater from the workspace: check, download + verify + install, restore. Network
//! and file work run on the background executor; results come back through `this.update`.

use super::update_state::Status;
use super::*;
use crate::update::{self, apply, fetch::Fetcher, install, run, run::Check};
use std::sync::atomic::Ordering;

/// Messages from the download thread to the UI task.
enum Step {
    Progress(u64, Option<u64>),
    Installing,
}

impl Workspace {
    /// Asks the update endpoint whether a newer version exists. `manual` reports every outcome;
    /// the startup check stays silent unless an update is found.
    pub(in crate::workspace::root) fn start_update_check(&mut self, manual: bool, cx: &mut Context<Self>) {
        let u = &mut self.updates;
        if !u.enabled() || u.busy() || (!manual && !u.auto) {
            return;
        }
        if let Err(reason) = u.can_update() {
            if manual {
                u.status = Status::Unsupported(reason);
                cx.notify();
            }
            return;
        }
        u.status = Status::Checking;
        let (endpoint, current, rc) = (u.endpoint.clone(), u.current, u.rc);
        cx.notify();
        u.task = Some(cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { run::check(&Fetcher::new(), &endpoint, &current, rc) })
                .await;
            this.update(cx, |t, cx| {
                t.updates.status = match result {
                    Ok(Check::Available(release)) => Status::Available(release),
                    Ok(Check::PrereleaseSkipped(v)) if manual => Status::Skipped(v),
                    Ok(Check::UpToDate | Check::PrereleaseSkipped(_)) if manual => Status::UpToDate,
                    Err(e) if manual => Status::Failed(e.to_string()),
                    _ => Status::Idle,
                };
                t.updates.task = None;
                cx.notify();
            })
            .ok();
        }));
    }

    /// Downloads the announced release, verifies it against the pinned key and swaps the
    /// bundle. Running sessions are untouched; the new version starts at the next launch.
    pub(in crate::workspace::root) fn start_update_install(&mut self, cx: &mut Context<Self>) {
        let u = &mut self.updates;
        let (Status::Available(release), Some(data)) = (u.status.clone(), u.data_dir.clone()) else {
            return;
        };
        let verifier = match run::verifier() {
            Ok(v) => v,
            Err(e) => {
                u.status = Status::Failed(e.to_string());
                return cx.notify();
            }
        };
        let target = match u.can_update() {
            Ok(t) => t,
            Err(reason) => {
                u.status = Status::Failed(reason);
                return cx.notify();
            }
        };
        u.cancel.store(false, Ordering::Relaxed);
        u.status = Status::Downloading { received: 0, total: None };
        let (cancel, current, version) = (u.cancel.clone(), u.current, release.version);
        cx.notify();
        let (tx, rx) = async_channel::unbounded();
        let work = cx.background_executor().spawn(async move {
            let mut last = 0u64;
            let mut report = |received: u64, total: Option<u64>| {
                if received - last >= 256 * 1024 || Some(received) == total {
                    last = received;
                    let _ = tx.send_blocking(Step::Progress(received, total));
                }
            };
            let archive = run::download(&Fetcher::new(), &verifier, &release, &run::download_dir(&data), &cancel, &mut report)?;
            let _ = tx.send_blocking(Step::Installing);
            run::install(&archive, &release, &current, &target, &run::retain_dir(&data))
        });
        u.task = Some(cx.spawn(async move |this, cx| {
            while let Ok(step) = rx.recv().await {
                this.update(cx, |t, cx| {
                    t.updates.status = match step {
                        Step::Progress(received, total) => Status::Downloading { received, total },
                        Step::Installing => Status::Installing,
                    };
                    cx.notify();
                })
                .ok();
            }
            let result = work.await;
            this.update(cx, |t, cx| t.finish_install(version, result, cx)).ok();
        }));
    }

    fn finish_install(&mut self, version: update::version::Version, result: Result<(), update::Error>, cx: &mut Context<Self>) {
        self.updates.status = match result {
            Ok(()) => {
                self.updates.previous = self.retained_previous();
                Status::Ready(version)
            }
            Err(update::Error::Fetch(update::fetch::FetchError::Cancelled)) => Status::Idle,
            Err(e) => Status::Failed(e.to_string()),
        };
        self.updates.task = None;
        cx.notify();
    }

    /// Asks the download to stop; it ends the task with the archive deleted.
    pub(in crate::workspace::root) fn cancel_update(&mut self, cx: &mut Context<Self>) {
        self.updates.cancel.store(true, Ordering::Relaxed);
        cx.notify();
    }

    /// Switches the installed app back to the retained previous version (two renames).
    pub(in crate::workspace::root) fn restore_previous_version(&mut self, cx: &mut Context<Self>) {
        let (Some(data), Some(previous)) = (self.updates.data_dir.clone(), self.updates.previous) else {
            return;
        };
        self.updates.status = match install::running_install() {
            Ok(path) => match apply::restore_previous(&path, &run::retain_dir(&data)) {
                Ok(()) => Status::Ready(previous),
                Err(e) => Status::Failed(e.to_string()),
            },
            Err(e) => Status::Failed(e.to_string()),
        };
        self.updates.previous = self.retained_previous();
        cx.notify();
    }

    fn retained_previous(&self) -> Option<update::version::Version> {
        let data = self.updates.data_dir.as_deref()?;
        apply::previous_version(&run::retain_dir(data))
    }
}
