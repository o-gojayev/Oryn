use std::path::{Path, PathBuf};
use std::sync::Arc;

use oryn_core::batch::Progress;
use oryn_core::services::fs_transfer::OverwritePolicy;
use oryn_core::services::remote::ftp::test_support::{self, FtpServer};
use oryn_core::services::remote::mount;
use oryn_core::services::remote::ops;
use oryn_core::services::remote::profile::{Protocol, RemoteProfile};
use oryn_core::services::remote::session::RemoteSession;
use oryn_core::services::remote::transfer;
use oryn_core::vfs::{VfsRouter, VirtualFileSystem};
use parking_lot::Mutex;

fn fixture(served: &Path) {
    std::fs::create_dir_all(served.join("nested/deep")).unwrap();
    std::fs::write(served.join("hello.txt"), b"hello ftp").unwrap();
    std::fs::write(served.join("nested/deep/inside.txt"), b"deep bytes").unwrap();
}

fn connect_err(profile: &RemoteProfile) -> String {
    match RemoteSession::connect(profile) {
        Ok(_) => panic!("connected to {}:{}", profile.host, profile.port),
        Err(e) => format!("{e:#}"),
    }
}

fn names(session: &RemoteSession, dir: &str) -> Vec<String> {
    ops::list_dir(session, dir)
        .unwrap()
        .items
        .into_iter()
        .map(|item| item.base)
        .collect()
}

fn browse_download_and_upload(server: &FtpServer, scratch: &Path) {
    fixture(&server.served);
    let session = RemoteSession::connect(&server.profile).unwrap();
    assert_eq!(names(&session, "/"), vec!["nested", "hello.txt"]);
    assert_eq!(names(&session, ""), vec!["nested", "hello.txt"]);
    let listing = ops::list_dir(&session, "/").unwrap();
    assert!(listing.items[0].is_dir);
    assert_eq!(listing.items[1].size, Some(9));
    assert!(!listing.items[1].mtime.is_empty());

    let local = scratch.join("down/hello.txt");
    assert_eq!(
        ops::download_file(&session, "/hello.txt", &local).unwrap(),
        9
    );
    assert_eq!(std::fs::read(&local).unwrap(), b"hello ftp");

    let up = scratch.join("up.bin");
    let bytes: Vec<u8> = (0..200_000u32).map(|i| (i % 251) as u8).collect();
    std::fs::write(&up, &bytes).unwrap();
    assert_eq!(
        ops::upload_file(&session, &up, "/nested/up.bin").unwrap(),
        200_000
    );
    assert_eq!(
        std::fs::read(server.served.join("nested/up.bin")).unwrap(),
        bytes,
        "binary bytes arrive unchanged"
    );

    ops::mkdir(&session, "/made").unwrap();
    assert!(server.served.join("made").is_dir());
    assert!(session.stat(Path::new("/")).unwrap().is_dir);
    assert!(session.lstat(Path::new("/made")).unwrap().is_dir);
    let missing = session.stat(Path::new("/nope.txt")).unwrap_err();
    assert!(format!("{missing}").contains("/nope.txt"), "{missing}");
    assert_eq!(
        session.realpath(Path::new("/made")).unwrap(),
        PathBuf::from("/made")
    );
    assert!(session.readlink(Path::new("/made")).is_err());

    let taken = session
        .rename(Path::new("/nested/up.bin"), Path::new("/hello.txt"), false)
        .unwrap_err();
    assert!(format!("{taken}").contains("already exists"), "{taken}");
    session
        .rename(Path::new("/nested/up.bin"), Path::new("/moved.bin"), false)
        .unwrap();
    assert!(server.served.join("moved.bin").is_file());

    ops::delete_file(&session, "/moved.bin").unwrap();
    assert!(!server.served.join("moved.bin").exists());
    std::fs::write(server.served.join("made/a.txt"), b"a").unwrap();
    std::fs::create_dir_all(server.served.join("made/sub")).unwrap();
    ops::delete_dir_recursive(&session, "/made").unwrap();
    assert!(!server.served.join("made").exists());
    let gone = ops::download_file(&session, "/gone.txt", &scratch.join("gone.txt")).unwrap_err();
    assert!(format!("{gone:#}").contains("550"), "{gone:#}");
    assert!(!scratch.join("gone.txt").exists());
}

fn mounted_pane_copies_both_ways(server: &FtpServer, scratch: &Path) {
    let session = RemoteSession::connect(&server.profile).unwrap();
    let id = server.profile.id.clone();
    mount::mount(&id, &server.profile.name, Arc::new(Mutex::new(session)));
    let router = VfsRouter::new();
    let folder = mount::remote_path(&id, "/")
        .to_string_lossy()
        .trim_end_matches('/')
        .to_string();

    let listing = router.read_dir(&folder).unwrap();
    let listed: Vec<&str> = listing.iter().map(|i| i.base.as_str()).collect();
    assert_eq!(listed, vec!["nested", "hello.txt"]);

    let out = scratch.join("out");
    std::fs::create_dir_all(&out).unwrap();
    router
        .extract_to(&format!("{folder}/hello.txt"), &out.join("hello.txt"))
        .unwrap();
    assert_eq!(std::fs::read(out.join("hello.txt")).unwrap(), b"hello ftp");
    assert!(router
        .extract_to(&format!("{folder}/gone.txt"), &out.join("gone.txt"))
        .is_err());
    assert!(!out.join("gone.txt").exists());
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

    let src = scratch.join("src");
    std::fs::create_dir_all(src.join("tree/inner")).unwrap();
    std::fs::write(src.join("hello.txt"), b"replaced").unwrap();
    std::fs::write(src.join("tree/inner/leaf.txt"), b"leaf").unwrap();
    let sources = vec![src.join("hello.txt"), src.join("tree")];
    let names: Vec<String> = vec!["hello.txt".into(), "tree".into()];
    assert_eq!(
        transfer::conflicts(&id, "/", &names).unwrap(),
        vec!["hello.txt".to_string()]
    );
    assert_eq!(transfer::clashes(&id, "/", &sources).unwrap().len(), 1);

    let sent = transfer::upload(
        &id,
        &sources,
        "/",
        OverwritePolicy::Overwrite,
        &[],
        &Progress::default(),
    );
    assert_eq!(sent.report.done, 2, "{:?}", sent.report.failed);
    assert_eq!(
        std::fs::read(server.served.join("hello.txt")).unwrap(),
        b"replaced"
    );
    assert_eq!(
        std::fs::read(server.served.join("tree/inner/leaf.txt")).unwrap(),
        b"leaf"
    );

    let both = transfer::upload(
        &id,
        &sources[..1],
        "/",
        OverwritePolicy::KeepBoth,
        &[],
        &Progress::default(),
    );
    assert_eq!(both.report.done, 1, "{:?}", both.report.failed);
    assert!(server.served.join("hello (2).txt").is_file());

    let skipped = transfer::upload(
        &id,
        &sources[..1],
        "/",
        OverwritePolicy::Skip,
        &[],
        &Progress::default(),
    );
    assert_eq!(skipped.report.skipped, 1);

    let leftovers: Vec<String> = std::fs::read_dir(&server.served)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .filter(|n| n.contains("oryn-part"))
        .collect();
    assert!(leftovers.is_empty(), "{leftovers:?}");

    let failed = transfer::remove(&id, &["/tree".into(), "/hello (2).txt".into()]);
    assert!(failed.is_empty(), "{failed:?}");
    assert!(!server.served.join("tree").exists());
    assert!(!server.served.join("hello (2).txt").exists());
    mount::unmount(&id);
}

#[test]
fn plain_ftp_browses_downloads_and_uploads() {
    let root = tempfile::tempdir().unwrap();
    let server = test_support::start(root.path(), false);
    browse_download_and_upload(&server, &root.path().join("scratch"));
    mounted_pane_copies_both_ways(&server, &root.path().join("pane"));
}

#[test]
fn a_wrong_password_is_refused() {
    let root = tempfile::tempdir().unwrap();
    let server = test_support::start(root.path(), false);
    let wrong = RemoteProfile {
        password: Some("not-the-password".into()),
        ..server.profile.clone()
    };
    let err = connect_err(&wrong);
    assert!(err.contains("FTP login failed"), "{err}");
    assert!(!err.contains("not-the-password"), "{err}");
}

#[test]
fn ftps_refuses_an_untrusted_certificate() {
    let root = tempfile::tempdir().unwrap();
    let server = test_support::start(root.path(), true);
    let err = connect_err(&server.profile);
    assert!(
        err.contains("Could not open a secure connection to 127.0.0.1"),
        "{err}"
    );
    assert!(err.contains("certificate"), "{err}");
    assert!(!err.contains(test_support::PASSWORD), "{err}");
}

#[test]
fn ftps_works_with_a_trusted_certificate() {
    let root = tempfile::tempdir().unwrap();
    let server = test_support::start(root.path(), true);
    test_support::trust(server.cert.as_deref().unwrap());
    browse_download_and_upload(&server, &root.path().join("scratch"));
}

#[test]
fn ftps_to_a_server_without_tls_fails_plainly() {
    let root = tempfile::tempdir().unwrap();
    let server = test_support::start(root.path(), false);
    let secure = RemoteProfile {
        protocol: Protocol::Ftps,
        ..server.profile.clone()
    };
    let err = connect_err(&secure);
    assert!(err.contains("does not offer FTPS"), "{err}");
}

#[test]
fn an_unreachable_ftp_server_reports_where() {
    let closed = std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let refused = RemoteProfile {
        protocol: Protocol::Ftp,
        host: "127.0.0.1".into(),
        port: closed,
        ..RemoteProfile::default()
    };
    assert!(connect_err(&refused).contains(&format!("Failed to connect to 127.0.0.1:{closed}")));
    let unknown = RemoteProfile {
        host: "no-such-host.invalid".into(),
        ..refused
    };
    assert!(connect_err(&unknown).contains("Failed to resolve address no-such-host.invalid"));
}
