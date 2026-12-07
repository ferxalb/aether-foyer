//! Application updater core (no GPUI), modeled on Tauri's updater.
//!
//! A release publishes one static `latest.json` (see [`manifest`]) naming, per platform, an
//! update archive and its minisign signature. The app holds the matching public key, so a
//! download is trusted only after [`verify`] accepts the signature over the exact bytes. The
//! signing key lives in CI alone; nobody types a password to publish or to update.
//!
//! Modules: [`version`] (ordering and the stable/RC policy), [`manifest`] (parse and select a
//! platform), [`verify`] (minisign), [`fetch`] (bounded HTTPS transport), [`extract`] (tar.gz) and
//! [`extract_zip`] (zip) safe unpacking, [`bundle`] and [`exe`] (what a staged macOS app or
//! Windows executable must satisfy), [`install`] (which of the two is running), [`swap`] and
//! [`apply`] (switch and rollback) and [`run`] (the whole flow without UI).

pub mod apply;
pub mod bundle;
pub mod exe;
pub mod extract;
pub mod extract_zip;
pub mod fetch;
pub mod install;
pub mod manifest;
mod preview;
pub mod run;
mod swap;
#[cfg(test)]
mod test_support;
pub mod verify;
pub mod version;

#[cfg(test)]
mod apply_exe_tests;
#[cfg(test)]
mod fixture_tests;

/// Where the `latest.json` of the newest stable release is published.
pub const ENDPOINT: &str =
    "https://github.com/ferxalb/aether-foyer/releases/latest/download/latest.json";

/// Release Minisign public key, encoded as base64 of the complete public key file.
pub const PUBLIC_KEY: &str = "dW50cnVzdGVkIGNvbW1lbnQ6IG1pbmlzaWduIHB1YmxpYyBrZXkgNjIyRTVBREQzNzJEMjcyOApSV1FvSnkwMzNWb3VZcCtSVTB4STFuWVVLbzhmVzVxVjcxeEluYWFmTGM2SXVHZU9EcmMyTzVJMgo=";

/// Everything that can stop an update before it changes anything.
#[derive(Debug, PartialEq)]
pub enum Error {
    /// No public key is pinned in this build.
    NoKey,
    Manifest(manifest::ManifestError),
    Verify(verify::VerifyError),
    Fetch(fetch::FetchError),
    Apply(apply::ApplyError),
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::NoKey => f.write_str("this build has no update key"),
            Error::Manifest(e) => e.fmt(f),
            Error::Verify(e) => e.fmt(f),
            Error::Fetch(e) => e.fmt(f),
            Error::Apply(e) => e.fmt(f),
        }
    }
}

impl std::error::Error for Error {}

impl From<manifest::ManifestError> for Error {
    fn from(e: manifest::ManifestError) -> Self {
        Error::Manifest(e)
    }
}
impl From<verify::VerifyError> for Error {
    fn from(e: verify::VerifyError) -> Self {
        Error::Verify(e)
    }
}
impl From<fetch::FetchError> for Error {
    fn from(e: fetch::FetchError) -> Self {
        Error::Fetch(e)
    }
}
impl From<apply::ApplyError> for Error {
    fn from(e: apply::ApplyError) -> Self {
        Error::Apply(e)
    }
}
