//! In-app updater state owned by the workspace. The flow itself lives in `crate::update`; this
//! only holds what the About page shows and the background task that drives it.

use super::*;
use crate::update::{self, apply, bundle, install::{self, Install}, manifest::Release, run, version::Version};
use std::sync::{Arc, atomic::AtomicBool};

#[derive(Clone, Debug, PartialEq)]
pub(super) enum Status {
    Idle,
    Checking,
    UpToDate,
    /// A newer release candidate exists but release candidates are off.
    Skipped(Version),
    Available(Release),
    Downloading { received: u64, total: Option<u64> },
    Installing,
    /// Installed on disk; takes effect at the next launch.
    Ready(Version),
    Failed(String),
    /// This build or installation cannot update itself; the reason is shown.
    Unsupported(String),
}

pub(super) struct UpdateUi {
    /// Check once at startup.
    pub auto: bool,
    /// Also offer release candidates.
    pub rc: bool,
    pub status: Status,
    /// The retained previous version, when one can be restored.
    pub previous: Option<Version>,
    pub current: Version,
    /// Where downloads and the retained bundle live; `None` (demo, tests) disables everything.
    pub data_dir: Option<PathBuf>,
    pub endpoint: String,
    pub cancel: Arc<AtomicBool>,
    pub task: Option<Task<()>>,
}

impl UpdateUi {
    pub fn new(config: &Config, data_dir: Option<PathBuf>) -> Self {
        let previous = data_dir
            .as_deref()
            .and_then(|d| apply::previous_version(&run::retain_dir(d)));
        Self {
            auto: config.update_check,
            rc: config.update_rc,
            status: Status::Idle,
            previous,
            current: Version::parse(env!("CARGO_PKG_VERSION")).expect("package version is X.Y.Z[-rc.N]"),
            data_dir,
            endpoint: update::ENDPOINT.to_string(),
            cancel: Arc::new(AtomicBool::new(false)),
            task: None,
        }
    }

    pub fn enabled(&self) -> bool {
        self.data_dir.is_some()
    }

    pub fn busy(&self) -> bool {
        matches!(self.status, Status::Checking | Status::Downloading { .. } | Status::Installing)
    }

    /// Whether this build and installation can update itself, else why not.
    pub fn can_update(&self) -> Result<Install, String> {
        run::verifier().map_err(|_| "This build has no update key, so it cannot install updates.".to_string())?;
        install::running_install().map_err(|e| match e {
            bundle::BundleError::NotABundle => "Updates apply to the installed Foyer app, not a development build.".to_string(),
            other => other.to_string(),
        })
    }

    /// Whether the sidebar should point at an update.
    pub fn pending(&self) -> Option<String> {
        match &self.status {
            Status::Available(r) => Some(format!("Update {} available", r.version)),
            Status::Downloading { .. } | Status::Installing => Some("Updating…".to_string()),
            Status::Ready(v) => Some(format!("Restart for {v}")),
            _ => None,
        }
    }
}
