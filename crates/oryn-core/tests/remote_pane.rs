use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::Arc;
use std::time::{Duration, Instant};

use oryn_core::services::remote::mount;
use oryn_core::services::remote::profile::{self, AuthMethod, RemoteProfile};
use oryn_core::services::remote::session::RemoteSession;
use oryn_core::vfs::{VfsRouter, VirtualFileSystem};
use parking_lot::Mutex;

struct Sshd {
    child: Child,
}

impl Drop for Sshd {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn free_port() -> u16 {
    TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port()
}

fn keygen(dir: &Path, name: &str) -> PathBuf {
    let key = dir.join(name);
    let status = Command::new("ssh-keygen")
        .args(["-q", "-t", "ed25519", "-N", "", "-f"])
        .arg(&key)
        .status()
        .unwrap();
    assert!(status.success());
    key
}

fn host_fingerprint(host_pub: &Path) -> String {
    let out = Command::new("ssh-keygen")
        .args(["-lf"])
        .arg(host_pub)
        .args(["-E", "sha256"])
        .output()
        .unwrap();
    String::from_utf8_lossy(&out.stdout)
        .split_whitespace()
        .find_map(|t| t.strip_prefix("SHA256:"))
        .unwrap()
        .to_string()
}

fn start_sshd(dir: &Path) -> Option<(Sshd, RemoteProfile)> {
    let sshd = Path::new("/usr/sbin/sshd");
    let have_keygen = Command::new("ssh-keygen").arg("-V").output().is_ok();
    if !sshd.exists() || !have_keygen {
        eprintln!("skipped: sshd or ssh-keygen is not available on this machine");
        return None;
    }
    let host = keygen(dir, "host");
    let user = keygen(dir, "user");
    std::fs::copy(dir.join("user.pub"), dir.join("auth")).unwrap();
    let port = free_port();
    let config = dir.join("sshd_config");
    std::fs::write(
        &config,
        format!(
            "Port {port}\nListenAddress 127.0.0.1\nHostKey {}\nPidFile {}\nAuthorizedKeysFile {}\nStrictModes no\nUsePAM no\nPasswordAuthentication no\nSubsystem sftp internal-sftp\n",
            host.display(),
            dir.join("pid").display(),
            dir.join("auth").display(),
        ),
    )
    .unwrap();
    let child = Command::new(sshd)
        .arg("-D")
        .arg("-f")
        .arg(&config)
        .arg("-E")
        .arg(dir.join("sshd.log"))
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let mut server = Sshd { child };
    let started = Instant::now();
    loop {
        if TcpStream::connect(("127.0.0.1", port)).is_ok() {
            break;
        }
        if started.elapsed() > Duration::from_secs(5)
            || server.child.try_wait().ok().flatten().is_some()
        {
            eprintln!("skipped: sshd did not start within 5 seconds");
            return None;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    let username = String::from_utf8_lossy(&Command::new("id").arg("-un").output().unwrap().stdout)
        .trim()
        .to_string();
    let profile = RemoteProfile {
        id: "itest-server".into(),
        name: "Test server".into(),
        host: "127.0.0.1".into(),
        port,
        username,
        auth_type: AuthMethod::Key,
        key_path: Some(user.to_string_lossy().into_owned()),
        expected_fingerprint: Some(format!(
            "SHA256:{}",
            host_fingerprint(&dir.join("host.pub"))
        )),
        ..RemoteProfile::default()
    };
    Some((server, profile))
}

fn fixture(served: &Path) {
    std::fs::create_dir_all(served.join("nested/deep")).unwrap();
    std::fs::write(served.join("hello.txt"), b"hello server").unwrap();
    std::fs::write(served.join("nested/deep/inside.txt"), b"deep bytes").unwrap();
}

#[test]
fn profiles_get_ids_and_a_mounted_server_folder_copies_out() {
    let root = tempfile::tempdir().unwrap();
    std::env::set_var("HOME", root.path().join("home"));
    std::env::set_var("ORYN_DATA_DIR", root.path().join("data"));
    profiles_get_ids_and_keep_them();
    mounted_server_folder_copies_out(root.path());
}

fn mounted_server_folder_copies_out(root: &Path) {
    let Some((_sshd, profile)) = start_sshd(root) else {
        return;
    };
    let served = root.join("served");
    fixture(&served);
    let session = RemoteSession::connect(&profile).unwrap();
    mount::mount(&profile.id, &profile.name, Arc::new(Mutex::new(session)));
    let router = VfsRouter::new();
    let folder = mount::remote_path(&profile.id, &served.to_string_lossy())
        .to_string_lossy()
        .into_owned();

    #[cfg(unix)]
    std::os::unix::fs::symlink("nested", served.join("dirlink")).unwrap();
    let listing = router.read_dir(&folder).unwrap();
    let names: Vec<String> = listing.iter().map(|item| item.base.clone()).collect();
    assert_eq!(
        names,
        vec![
            "dirlink".to_string(),
            "nested".to_string(),
            "hello.txt".to_string()
        ]
    );
    assert!(
        listing[0].is_dir,
        "a link to a folder is listed as a folder"
    );

    let out = root.join("out");
    std::fs::create_dir_all(&out).unwrap();
    router
        .extract_to(&format!("{folder}/hello.txt"), &out.join("hello.txt"))
        .unwrap();
    assert_eq!(
        std::fs::read(out.join("hello.txt")).unwrap(),
        b"hello server"
    );

    let copied = router
        .copy_dir_out(
            &format!("{folder}/nested"),
            &out.join("nested"),
            true,
            &|| false,
        )
        .unwrap();
    assert_eq!(copied, 1);
    assert_eq!(
        std::fs::read(out.join("nested/deep/inside.txt")).unwrap(),
        b"deep bytes"
    );

    #[cfg(unix)]
    {
        symlink_copy_checks(&router, &folder, root);
        streaming_cancel_checks(&router, &folder, root);
    }

    mount::unmount(&profile.id);
    let err = router.read_dir(&folder).unwrap_err();
    assert!(err
        .to_string()
        .contains("connection to this server was closed"));
}

#[cfg(unix)]
fn symlink_copy_checks(router: &VfsRouter, folder: &str, root: &Path) {
    use std::os::unix::fs::{symlink, PermissionsExt};
    let served = root.join("served");
    let links = served.join("links");
    std::fs::create_dir_all(links.join("data")).unwrap();
    std::fs::create_dir_all(links.join("other")).unwrap();
    std::fs::write(links.join("data/a.txt"), "a bytes").unwrap();
    std::fs::write(links.join("other/b.txt"), "b bytes").unwrap();
    symlink("../other", links.join("data/link")).unwrap();
    symlink("../other/b.txt", links.join("data/fl")).unwrap();
    symlink("nowhere", links.join("data/dead")).unwrap();
    symlink("../data", links.join("other/back")).unwrap();
    std::fs::write(links.join("data/locked.txt"), "secret").unwrap();
    std::fs::set_permissions(
        links.join("data/locked.txt"),
        std::fs::Permissions::from_mode(0o000),
    )
    .unwrap();

    let secret = links.join("secret");
    std::fs::create_dir_all(&secret).unwrap();
    std::fs::write(secret.join("x"), "x").unwrap();
    std::fs::create_dir_all(links.join("perm")).unwrap();
    symlink("../secret/x", links.join("perm/ln")).unwrap();
    symlink("nowhere", links.join("perm/dead")).unwrap();
    std::fs::set_permissions(&secret, std::fs::Permissions::from_mode(0o000)).unwrap();

    let out = root.join("linked-out");
    std::fs::create_dir_all(&out).unwrap();
    let err = router
        .copy_dir_out(
            &format!("{folder}/links/data"),
            &out.join("data"),
            true,
            &|| false,
        )
        .unwrap_err()
        .to_string();
    assert!(
        err.contains("locked.txt"),
        "error should name the item: {err}"
    );
    assert_eq!(std::fs::read(out.join("data/a.txt")).unwrap(), b"a bytes");
    assert_eq!(
        std::fs::read(out.join("data/link/b.txt")).unwrap(),
        b"b bytes"
    );
    assert_eq!(std::fs::read(out.join("data/fl")).unwrap(), b"b bytes");
    assert!(!out.join("data/dead").exists());
    assert!(!out.join("data/link/back").exists());

    let perm_out = root.join("perm-out");
    std::fs::create_dir_all(&perm_out).unwrap();
    let err = router
        .copy_dir_out(
            &format!("{folder}/links/perm"),
            &perm_out.join("perm"),
            true,
            &|| false,
        )
        .unwrap_err()
        .to_string();
    assert!(
        err.contains("ln:"),
        "a link that fails another way is named: {err}"
    );
    assert!(
        !err.contains("dead"),
        "a dangling link is skipped silently: {err}"
    );

    std::fs::set_permissions(&secret, std::fs::Permissions::from_mode(0o700)).unwrap();
    std::fs::set_permissions(
        links.join("data/locked.txt"),
        std::fs::Permissions::from_mode(0o600),
    )
    .unwrap();
}

#[cfg(unix)]
fn streaming_cancel_checks(router: &VfsRouter, folder: &str, root: &Path) {
    use std::sync::atomic::{AtomicUsize, Ordering};
    let big = root.join("served").join("big");
    std::fs::create_dir_all(&big).unwrap();
    let full = vec![7u8; 4 * 1024 * 1024];
    std::fs::write(big.join("big.bin"), &full).unwrap();

    let out = root.join("big-out");
    std::fs::create_dir_all(&out).unwrap();
    let calls = AtomicUsize::new(0);
    let cancel_soon = || calls.fetch_add(1, Ordering::SeqCst) >= 3;
    let _ = router.copy_dir_out(
        &format!("{folder}/big"),
        &out.join("big"),
        true,
        &cancel_soon,
    );
    let copied = std::fs::metadata(out.join("big/big.bin"))
        .map(|m| m.len())
        .unwrap_or(0);
    assert!(
        copied < full.len() as u64,
        "a cancelled folder copy stops mid-file, copied {copied}"
    );

    let whole = root.join("whole.bin");
    router
        .extract_to_with(&format!("{folder}/big/big.bin"), &whole, &|| false)
        .unwrap();
    assert_eq!(std::fs::read(&whole).unwrap(), full);

    let calls = AtomicUsize::new(0);
    let cancel_soon = || calls.fetch_add(1, Ordering::SeqCst) >= 3;
    let partial = root.join("partial.bin");
    assert!(router
        .extract_to_with(&format!("{folder}/big/big.bin"), &partial, &cancel_soon)
        .is_err());
    assert!(
        !partial.exists(),
        "a cancelled single-file copy leaves no partial file"
    );
}

fn profiles_get_ids_and_keep_them() {
    let fresh = RemoteProfile {
        name: "fresh".into(),
        host: "fresh.example".into(),
        ..RemoteProfile::default()
    };
    let saved = profile::save_profile(fresh).unwrap();
    let id = saved.last().unwrap().id.clone();
    assert!(!id.is_empty());
    assert!(!id.contains('/'));
    assert_eq!(profile::load_profiles().unwrap().last().unwrap().id, id);

    let path = profile::get_profiles_file_path().unwrap();
    let legacy = r#"[{"id":"","name":"legacy","host":"old.example","port":22,"username":"me","auth_type":"Password"}]"#;
    std::fs::write(&path, legacy).unwrap();
    let first = profile::load_profiles().unwrap()[0].id.clone();
    assert!(!first.is_empty());
    assert_eq!(profile::load_profiles().unwrap()[0].id, first);

    std::fs::write(&path, legacy).unwrap();
    set_mode(&path, 0o444);
    let read_only = profile::load_profiles().expect("loading must not fail when saving fails");
    assert!(!read_only[0].id.is_empty());
    set_mode(&path, 0o600);
}

#[cfg(unix)]
fn set_mode(path: &Path, mode: u32) {
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode)).unwrap();
}

#[cfg(not(unix))]
fn set_mode(_path: &Path, _mode: u32) {}
