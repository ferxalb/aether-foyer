//! The executable (Windows) install path of `apply`, with fake files. Portable on purpose: the
//! same tests run on Windows, macOS and Linux runners, plus one Windows-only test that swaps a
//! really running program.

use super::apply::{ApplyError, Plan, apply, previous_version, restore_previous};
use super::bundle::BundleError;
use super::exe::EXE_NAME;
use super::extract::ExtractError;
use super::install::Install;
use super::test_support::{release_zip, temp, zip_of, zip_with_link};
use super::version::Version;
use std::path::Path;

fn v(s: &str) -> Version {
    Version::parse(s).unwrap()
}

/// `<dir>/Foyer/aether-foyer.exe` holding `content`.
fn installed(dir: &Path, content: &str) -> Install {
    let exe = dir.join("Foyer").join(EXE_NAME);
    std::fs::create_dir_all(exe.parent().unwrap()).unwrap();
    std::fs::write(&exe, content).unwrap();
    Install::Exe(exe)
}

fn run(zip: &Path, install: &Install, retain: &Path) -> Result<(), ApplyError> {
    let (new, old) = (v("0.0.3"), v("0.0.2"));
    apply(&Plan { archive: zip, version: &new, current: &old, install, retain, check_signature: false })
}

fn read(p: &Path) -> String {
    std::fs::read_to_string(p).unwrap()
}

/// Nothing but the installed executable may remain beside it (no stage folder).
fn assert_clean(install: &Install) {
    let names: Vec<_> = std::fs::read_dir(install.path().parent().unwrap())
        .unwrap()
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect();
    assert_eq!(names, [EXE_NAME], "stage folder left behind");
}

#[test]
fn replaces_the_exe_and_keeps_the_previous_one() {
    let dir = temp("exe-apply-ok");
    let (zip, retain) = (dir.join("u.zip"), dir.join("retain"));
    release_zip(&zip, b"MZ-new");
    let install = installed(&dir, "MZ-old");
    run(&zip, &install, &retain).unwrap();
    assert_eq!(read(install.path()), "MZ-new");
    assert_eq!(read(&retain.join("previous").join(EXE_NAME)), "MZ-old");
    assert_eq!(previous_version(&retain), Some(v("0.0.2")));
    assert_clean(&install);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn bad_archives_change_nothing() {
    let dir = temp("exe-apply-bad");
    let retain = dir.join("retain");
    let install = installed(&dir, "MZ-old");
    let zip = dir.join("u.zip");

    zip_of(&zip, &[("pkg/README.md", &b"no program here"[..])]);
    assert_eq!(run(&zip, &install, &retain), Err(ApplyError::NoApp));

    zip_of(&zip, &[("pkg/aether-foyer.exe", &b"#!/bin/sh"[..])]);
    assert_eq!(run(&zip, &install, &retain), Err(ApplyError::Bundle(BundleError::NotExecutable)));

    zip_with_link(&zip);
    assert!(matches!(run(&zip, &install, &retain), Err(ApplyError::Extract(ExtractError::Unsupported(_)))));

    zip_of(&zip, &[("../aether-foyer.exe", &b"MZ-evil"[..])]);
    assert!(matches!(run(&zip, &install, &retain), Err(ApplyError::Extract(ExtractError::UnsafePath(_)))));

    release_zip(&zip, &[b'M'; 8192]);
    let bytes = std::fs::read(&zip).unwrap();
    std::fs::write(&zip, &bytes[..bytes.len() * 2 / 3]).unwrap();
    assert!(matches!(run(&zip, &install, &retain), Err(ApplyError::Extract(ExtractError::Io(_)))));

    assert_eq!(read(install.path()), "MZ-old");
    assert_eq!(previous_version(&retain), None);
    assert!(!retain.join("previous").join(EXE_NAME).exists());
    assert_clean(&install);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn restores_the_previous_exe_once() {
    let dir = temp("exe-apply-restore");
    let (zip, retain) = (dir.join("u.zip"), dir.join("retain"));
    release_zip(&zip, b"MZ-new");
    let install = installed(&dir, "MZ-old");
    assert_eq!(restore_previous(&install, &retain), Err(ApplyError::NoPrevious));
    run(&zip, &install, &retain).unwrap();
    restore_previous(&install, &retain).unwrap();
    assert_eq!(read(install.path()), "MZ-old");
    assert_eq!(previous_version(&retain), None);
    assert_eq!(read(&retain.join("discarded").join(EXE_NAME)), "MZ-new");
    assert_eq!(restore_previous(&install, &retain), Err(ApplyError::NoPrevious));
    let _ = std::fs::remove_dir_all(dir);
}

/// Windows lets a running image be renamed but not overwritten: swap one that is really running.
#[cfg(windows)]
#[test]
fn swaps_a_running_executable() {
    let dir = temp("exe-apply-running");
    let (zip, retain) = (dir.join("u.zip"), dir.join("retain"));
    release_zip(&zip, b"MZ-new");
    let install = installed(&dir, "");
    let system = std::env::var_os("SystemRoot").map(std::path::PathBuf::from).unwrap_or_else(|| r"C:\Windows".into());
    std::fs::copy(system.join("System32").join("cmd.exe"), install.path()).unwrap();
    let mut child = std::process::Command::new(install.path())
        .args(["/c", "ping", "-n", "20", "127.0.0.1"])
        .stdout(std::process::Stdio::null())
        .spawn()
        .expect("start the copied program");
    std::thread::sleep(std::time::Duration::from_millis(500));
    assert!(child.try_wait().unwrap().is_none(), "the program must still be running");
    let result = run(&zip, &install, &retain);
    let _ = child.kill();
    let _ = child.wait();
    result.unwrap();
    assert_eq!(read(install.path()), "MZ-new");
    assert!(retain.join("previous").join(EXE_NAME).is_file());
    let _ = std::fs::remove_dir_all(dir);
}
