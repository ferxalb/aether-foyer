//! Portable helpers for the updater tests that must also run on Windows (the older
//! `extract::tests` helpers are Unix-only because they set file modes).

use std::io::Write;
use std::path::{Path, PathBuf};

pub fn temp(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("foyer-update-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// Writes a zip of `(name, content)` entries; names are stored exactly as given.
pub fn zip_of(path: &Path, files: &[(&str, &[u8])]) {
    let mut zip = zip::ZipWriter::new(std::fs::File::create(path).unwrap());
    let options = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
    for (name, content) in files {
        if name.ends_with('/') {
            zip.add_directory(*name, options).unwrap();
        } else {
            zip.start_file(*name, options).unwrap();
            zip.write_all(content).unwrap();
        }
    }
    zip.finish().unwrap();
}

/// A zip with one symbolic link entry (`link` pointing at `target`) beside a normal file.
pub fn zip_with_link(path: &Path) {
    let mut zip = zip::ZipWriter::new(std::fs::File::create(path).unwrap());
    let options = zip::write::SimpleFileOptions::default();
    zip.start_file("pkg/aether-foyer.exe", options).unwrap();
    zip.write_all(b"MZ").unwrap();
    zip.add_symlink("pkg/link", "C:/Windows/System32", options).unwrap();
    zip.finish().unwrap();
}

/// The release layout: `pkg/aether-foyer.exe` (a fake PE) and a README.
pub fn release_zip(path: &Path, exe: &[u8]) {
    zip_of(path, &[("pkg/", &b""[..]), ("pkg/aether-foyer.exe", exe), ("pkg/README.md", &b"readme"[..])]);
}
