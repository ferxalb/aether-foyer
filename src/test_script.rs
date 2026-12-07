//! Executable stand-in scripts for tests (`claude`, `codex`, shells), written without the
//! Linux `ETXTBSY` race.
//!
//! When the test process writes an executable itself, a child that another test thread forks
//! in the meantime inherits the open write descriptor until it calls `exec`. Executing the
//! script while any such descriptor is open fails with "Text file busy" (os error 26). This
//! made `usage::codex_rpc::tests::missing_binary_and_server_errors` fail intermittently in
//! Linux CI. Here the test process writes only a plain data file beside the script. A `cp`
//! child creates the executable, and the test waits for that child to exit, so no descriptor
//! writing to the executable exists in any process by the time it runs.

use std::path::Path;
use std::process::Command;

/// Writes `#!/bin/sh`, then `body`, to `path` as an executable script.
pub fn write(path: &Path, body: &str) {
    if cfg!(windows) {
        // No `ETXTBSY` and no mode bits on Windows: write the script as is. Tests
        // execute them directly; on Windows they run through the `.cmd` shim below.
        std::fs::write(path, format!("#!/bin/sh\n{body}\n")).unwrap();
        // A `.cmd` shim, so agent detection (which looks for `.exe`/`.cmd`/`.ps1`) finds it.
        let name = path.file_name().and_then(|n| n.to_str()).unwrap_or_default();
        std::fs::write(path.with_extension("cmd"), format!("@sh \"%~dp0{name}\" %*\r\n")).unwrap();
        return;
    }
    let source = path.with_extension("src");
    std::fs::write(&source, format!("#!/bin/sh\n{body}\n")).unwrap();
    let _ = std::fs::remove_file(path);
    let status = Command::new("/bin/sh")
        .args(["-c", "cp \"$1\" \"$2\" && chmod 755 \"$2\"", "sh"])
        .arg(&source)
        .arg(path)
        .status()
        .unwrap();
    assert!(status.success(), "could not write {}", path.display());
}
