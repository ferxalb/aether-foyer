use super::*;

fn policy(dir: &Path) -> Policy {
    Policy::for_project(dir, Some(Path::new("/nonexistent-home")), Some(Path::new("/nonexistent-cfg")))
}

#[test]
fn project_is_writable_but_home_and_root_are_not() {
    let dir = std::env::temp_dir().join("foyer-sbx-policy");
    std::fs::create_dir_all(&dir).unwrap();
    let canon = dir.canonicalize().unwrap();
    assert!(policy(&dir).writable.contains(&canon));
    let home = std::env::temp_dir().join("foyer-sbx-home");
    std::fs::create_dir_all(&home).unwrap();
    let p = Policy::for_project(&home, Some(&home), None);
    assert!(!p.writable.contains(&home.canonicalize().unwrap()));
    assert!(!Policy::for_project(Path::new("/"), None, None).writable.contains(&PathBuf::from("/")));
}

#[test]
fn credential_stores_and_foyer_config_are_hidden() {
    let p = Policy::for_project(Path::new("/tmp"), Some(Path::new("/h")), Some(Path::new("/cfg")));
    for want in ["/h/.ssh", "/h/.aws", "/h/.cargo/credentials.toml", "/h/.codex", "/cfg"] {
        assert!(p.hidden.contains(&PathBuf::from(want)), "{want}");
    }
}

#[test]
fn seatbelt_passes_paths_as_parameters_not_profile_text() {
    let dir = PathBuf::from("/tmp/a\") (allow file-read* (subpath \"/\"))");
    let (bin, args) = seatbelt(&policy(&dir), Path::new("/bin/sh"), &["-c".into(), "true".into()]);
    assert_eq!(bin, PathBuf::from("/usr/bin/sandbox-exec"));
    let text: Vec<String> = args.iter().map(|a| a.to_string_lossy().into_owned()).collect();
    let profile = &text[text.iter().position(|a| a == "-p").unwrap() + 1];
    assert!(!profile.contains("allow file-read*"), "{profile}");
    assert!(profile.contains("(deny file-write*)"));
    assert_eq!(&text[text.len() - 3..], ["/bin/sh", "-c", "true"]);
}

#[cfg(target_os = "macos")]
#[test]
fn confined_command_cannot_write_outside_or_read_hidden() {
    let base = std::env::temp_dir().join("foyer-sbx-real");
    let (work, secret) = (base.join("work"), base.join("secret"));
    std::fs::create_dir_all(&work).unwrap();
    std::fs::create_dir_all(&secret).unwrap();
    std::fs::write(secret.join("key"), "TOP").unwrap();
    let home = std::env::var_os("HOME").map(PathBuf::from).unwrap();
    let mut p = Policy::for_project(&work, Some(&home), None);
    let (base_c, work_c) = (base.canonicalize().unwrap(), work.canonicalize().unwrap());
    p.writable.retain(|w| !base_c.starts_with(w) || *w == work_c);
    p.hidden.push(secret.canonicalize().unwrap());
    let run = |script: String| {
        let (bin, args) = wrap(&p, Path::new("/bin/sh"), &["-c".into(), script.into()]).unwrap();
        std::process::Command::new(bin).args(args).current_dir(&work).status().unwrap().success()
    };
    assert!(run("echo ok > inside.txt".into()));
    assert!(!run(format!("echo no > {}/outside.txt", base.display())));
    assert!(!run(format!("cat {}/key", secret.display())));
}

#[test]
fn network_off_adds_the_rules() {
    let mut p = policy(Path::new("/tmp"));
    p.network = false;
    let (_, args) = seatbelt(&p, Path::new("/bin/sh"), &[]);
    let text: Vec<String> = args.iter().map(|a| a.to_string_lossy().into_owned()).collect();
    assert!(text.iter().any(|a| a.contains("(deny network-outbound (remote ip))")));
    let (_, open) = seatbelt(&policy(Path::new("/tmp")), Path::new("/bin/sh"), &[]);
    assert!(!open.iter().any(|a| a.to_string_lossy().contains("network")));
}

#[cfg(target_os = "macos")]
#[test]
fn network_off_blocks_connections_and_on_allows_them() {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    std::thread::spawn(move || {
        while let Ok((mut s, _)) = listener.accept() {
            use std::io::{Read as _, Write as _};
            let _ = s.read(&mut [0u8; 1024]);
            let _ = s.write_all(b"HTTP/1.0 200 OK\r\n\r\nok");
        }
    });
    let dir = std::env::temp_dir().join("foyer-sbx-net");
    std::fs::create_dir_all(&dir).unwrap();
    let fetch = |network: bool| {
        let mut p = policy(&dir);
        p.network = network;
        let script = format!("/usr/bin/curl -s --max-time 5 http://127.0.0.1:{port}/");
        let (bin, args) = wrap(&p, Path::new("/bin/sh"), &["-c".into(), script.into()]).unwrap();
        std::process::Command::new(bin).args(args).status().unwrap().success()
    };
    assert!(fetch(true));
    assert!(!fetch(false));
}
