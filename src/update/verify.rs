//! Minisign verification of update archives, in the encoding Tauri's tooling uses.
//!
//! The pinned public key is the base64 of the `.pub` file and each signature is the base64 of
//! the `.sig` file (what `tauri signer generate` and `tauri signer sign` produce), so release
//! tooling and this verifier agree without conversion. Only pre-hashed signatures (minisign's
//! default) are accepted, and the archive is hashed as a stream, never loaded whole.

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use minisign_verify::{PublicKey, Signature};
use std::io::Read;
use std::path::Path;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum VerifyError {
    /// The pinned public key could not be read.
    BadKey,
    /// The signature is not valid base64 minisign text.
    BadSignature,
    /// The archive does not match the signature (or it was made by another key).
    Mismatch,
    Io(String),
}

impl std::fmt::Display for VerifyError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            VerifyError::BadKey => f.write_str("the pinned update key is unreadable"),
            VerifyError::BadSignature => f.write_str("the update signature is malformed"),
            VerifyError::Mismatch => f.write_str("the update does not match its signature"),
            VerifyError::Io(e) => write!(f, "could not read the update: {e}"),
        }
    }
}

impl std::error::Error for VerifyError {}

pub struct Verifier {
    key: PublicKey,
}

impl Verifier {
    /// `encoded` is the base64 of the minisign `.pub` file.
    pub fn new(encoded: &str) -> Result<Verifier, VerifyError> {
        let text = decode_text(encoded).ok_or(VerifyError::BadKey)?;
        let key = PublicKey::decode(&text).map_err(|_| VerifyError::BadKey)?;
        Ok(Verifier { key })
    }

    /// Verifies everything `data` yields against `signature` (base64 of the `.sig` file).
    pub fn verify_reader(&self, mut data: impl Read, signature: &str) -> Result<(), VerifyError> {
        let text = decode_text(signature).ok_or(VerifyError::BadSignature)?;
        let signature = Signature::decode(&text).map_err(|_| VerifyError::BadSignature)?;
        let mut stream = self.key.verify_stream(&signature).map_err(|_| VerifyError::Mismatch)?;
        let mut buf = [0u8; 64 * 1024];
        loop {
            let n = data.read(&mut buf).map_err(|e| VerifyError::Io(e.to_string()))?;
            if n == 0 {
                break;
            }
            stream.update(&buf[..n]);
        }
        stream.finalize().map_err(|_| VerifyError::Mismatch)
    }

    pub fn verify_file(&self, path: &Path, signature: &str) -> Result<(), VerifyError> {
        let file = std::fs::File::open(path).map_err(|e| VerifyError::Io(e.to_string()))?;
        self.verify_reader(file, signature)
    }
}

fn decode_text(encoded: &str) -> Option<String> {
    let bytes = STANDARD.decode(encoded.trim()).ok()?;
    String::from_utf8(bytes).ok()
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    // Test vector of the minisign-verify crate: a pre-hashed signature over the bytes `test`.
    const KEY: &str = "RWQf6LRCGA9i53mlYecO4IzT51TGPpvWucNSCh1CBM0QTaLn73Y7GFO3";
    const SIG: &str = "RUQf6LRCGA9i559r3g7V1qNyJDApGip8MfqcadIgT9CuhV3EMhHoN1mGTkUidF/z7SrlQgXdy8ofjb7bNJJylDOocrCo8KLzZwo=";
    const TRUSTED: &str = "y/rUw2y8/hOUYjZU71eHp/Wo1KZ40fGy2VJEDl34XMJM+TX48Ss/17u3IvIfbVR1FkZZSNCisQbuQY+bHwhEBg==";

    pub(crate) fn pinned_key() -> String {
        STANDARD.encode(format!("untrusted comment: minisign public key E7620F1842B4E81F\n{KEY}\n"))
    }

    pub(crate) fn signature() -> String {
        STANDARD.encode(format!(
            "untrusted comment: signature from minisign secret key\n{SIG}\ntrusted comment: timestamp:1556193335\tfile:test\n{TRUSTED}\n"
        ))
    }

    #[test]
    fn accepts_the_signed_bytes_in_the_tauri_encoding() {
        let verifier = Verifier::new(&pinned_key()).unwrap();
        assert_eq!(verifier.verify_reader(&b"test"[..], &signature()), Ok(()));
    }

    #[test]
    fn rejects_other_bytes() {
        let verifier = Verifier::new(&pinned_key()).unwrap();
        assert_eq!(verifier.verify_reader(&b"Test"[..], &signature()), Err(VerifyError::Mismatch));
        assert_eq!(verifier.verify_reader(&b""[..], &signature()), Err(VerifyError::Mismatch));
    }

    #[test]
    fn rejects_a_tampered_trusted_comment() {
        let verifier = Verifier::new(&pinned_key()).unwrap();
        let forged = STANDARD.encode(format!(
            "untrusted comment: signature from minisign secret key\n{SIG}\ntrusted comment: timestamp:1\tfile:test\n{TRUSTED}\n"
        ));
        assert_eq!(verifier.verify_reader(&b"test"[..], &forged), Err(VerifyError::Mismatch));
    }

    #[test]
    fn rejects_a_signature_made_by_another_key() {
        let other = STANDARD.encode("untrusted comment: other\nRWQAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA\n");
        if let Ok(verifier) = Verifier::new(&other) {
            assert!(verifier.verify_reader(&b"test"[..], &signature()).is_err());
        }
    }

    #[test]
    fn rejects_malformed_key_and_signature() {
        assert!(matches!(Verifier::new(""), Err(VerifyError::BadKey)));
        assert!(matches!(Verifier::new("not base64!"), Err(VerifyError::BadKey)));
        assert!(matches!(Verifier::new(&STANDARD.encode("one line only")), Err(VerifyError::BadKey)));
        let verifier = Verifier::new(&pinned_key()).unwrap();
        let short = STANDARD.encode("untrusted comment: x\nshort\n");
        for bad in ["", "%%%", short.as_str()] {
            assert_eq!(verifier.verify_reader(&b"test"[..], bad), Err(VerifyError::BadSignature), "{bad:?}");
        }
    }

    #[test]
    fn verifies_a_file_in_chunks() {
        let dir = std::env::temp_dir().join(format!("foyer-verify-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("archive");
        std::fs::write(&path, b"test").unwrap();
        let verifier = Verifier::new(&pinned_key()).unwrap();
        assert_eq!(verifier.verify_file(&path, &signature()), Ok(()));
        std::fs::write(&path, b"tampered").unwrap();
        assert_eq!(verifier.verify_file(&path, &signature()), Err(VerifyError::Mismatch));
        assert!(matches!(verifier.verify_file(&dir.join("missing"), &signature()), Err(VerifyError::Io(_))));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
