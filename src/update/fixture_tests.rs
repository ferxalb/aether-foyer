//! The Windows update path against real minisign output: a zip signed with a temporary key by
//! `scripts/tests/update_zip_fixture.sh`. CI sets `FOYER_UPDATE_FIXTURE` to that folder; without
//! it these tests do nothing, so `cargo test` stays self-contained.

use super::apply::{Plan, apply, previous_version};
use super::exe::EXE_NAME;
use super::install::Install;
use super::test_support::temp;
use super::verify::{Verifier, VerifyError};
use super::version::Version;
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use std::path::PathBuf;

fn fixture() -> Option<PathBuf> {
    std::env::var_os("FOYER_UPDATE_FIXTURE").map(PathBuf::from)
}

fn b64(dir: &std::path::Path, name: &str) -> String {
    STANDARD.encode(std::fs::read(dir.join(name)).unwrap())
}

#[test]
fn a_signed_zip_verifies_and_installs_and_bad_ones_never_get_that_far() {
    let Some(dir) = fixture() else { return };
    let (key, other) = (Verifier::new(&b64(&dir, "key.pub")).unwrap(), Verifier::new(&b64(&dir, "other.pub")).unwrap());
    let sig = b64(&dir, "good.zip.minisig");
    let zip = dir.join("good.zip");
    assert_eq!(key.verify_file(&zip, &sig), Ok(()));
    assert_eq!(other.verify_file(&zip, &sig), Err(VerifyError::Mismatch), "a signature from another key");

    let work = temp("fixture-zip");
    let bytes = std::fs::read(&zip).unwrap();
    let mut flipped = bytes.clone();
    *flipped.last_mut().unwrap() ^= 1;
    for (name, damaged) in [("tampered", flipped), ("truncated", bytes[..bytes.len() / 2].to_vec()), ("empty", Vec::new())] {
        let path = work.join(format!("{name}.zip"));
        std::fs::write(&path, damaged).unwrap();
        assert_eq!(key.verify_file(&path, &sig), Err(VerifyError::Mismatch), "{name} archive was accepted");
    }

    let exe = work.join("Foyer").join(EXE_NAME);
    std::fs::create_dir_all(exe.parent().unwrap()).unwrap();
    std::fs::write(&exe, "MZ old").unwrap();
    let (new, old) = (Version::parse("0.0.3").unwrap(), Version::parse("0.0.2").unwrap());
    let install = Install::Exe(exe.clone());
    let retain = work.join("retain");
    apply(&Plan { archive: &zip, version: &new, current: &old, install: &install, retain: &retain, check_signature: false }).unwrap();
    assert_eq!(std::fs::read_to_string(&exe).unwrap(), "MZ fake executable\n");
    assert_eq!(previous_version(&retain), Some(old));
    let _ = std::fs::remove_dir_all(work);
}
