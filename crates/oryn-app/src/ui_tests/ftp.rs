use super::*;

use super::sftp::{sftp_tool, shows, wait_for};
use crate::tools::sftp::SftpTool;
use oryn_core::services::remote::ftp::test_support::{self, FtpServer};
use oryn_core::services::remote::mount;
use oryn_core::services::remote::profile::{self, Protocol, RemoteProfile};

fn fill_ftp(
    cx: &mut TestAppContext,
    window: AnyWindowHandle,
    tool: &Entity<SftpTool>,
    server: &FtpServer,
    password: &str,
) {
    let port = server.profile.port;
    cx.update_window(window, |_, w, cx| {
        tool.update(cx, |t, cx| {
            t.fill_form(
                "FTP box",
                "127.0.0.1",
                port,
                test_support::USER,
                password,
                false,
                w,
                cx,
            )
        });
    })
    .unwrap();
}

fn wait_for_note(cx: &mut TestAppContext, tool: &Entity<SftpTool>, needle: &str) -> String {
    let mut note = String::new();
    let shown = (0..400).any(|_| {
        std::thread::sleep(Duration::from_millis(25));
        cx.run_until_parked();
        note = cx
            .update(|cx| tool.read(cx).note_text())
            .unwrap_or_default();
        note.contains(needle)
    });
    assert!(shown, "the tool never said {needle}: {note}");
    note
}

fn saved_on(port: u16) -> RemoteProfile {
    profile::load_profiles()
        .unwrap()
        .into_iter()
        .find(|p| p.port == port)
        .expect("the connection was saved")
}

fn served_fixture(server: &FtpServer) {
    std::fs::create_dir_all(server.served.join("docs")).unwrap();
    std::fs::write(server.served.join("hello.txt"), "hello ftp").unwrap();
    std::fs::write(server.served.join("docs/inner.txt"), "inner bytes").unwrap();
}

#[gpui_kit::test]
fn ftp_connects_from_the_tool_and_copies_both_ways_in_the_pane(cx: &mut TestAppContext) {
    let _serial = serial();
    let _home = HomeGuard::new();
    show_every_section_and_button();
    profile::save_profiles(&[]).unwrap();
    let (_tmp, a, b) = dirs();
    let server = test_support::start(&_tmp.path().join("ftp"), false);
    served_fixture(&server);
    std::fs::write(a.join("up.txt"), "up bytes").unwrap();
    let (window, ws) = open(cx, &a, &b);
    send(cx, window, crate::actions::ShowSftp);
    let tool = sftp_tool(cx, &ws);
    let port = |cx: &mut TestAppContext| cx.update(|cx| tool.read(cx).port_text(cx));

    assert!(!shows(cx, window, "sftp-plain-warning"));
    click(cx, window, "sftp-protocol-FTP");
    assert_eq!(port(cx), "21");
    assert!(shows(cx, window, "sftp-plain-warning"));
    click(cx, window, "sftp-protocol-SFTP");
    assert_eq!(port(cx), "22");
    click(cx, window, "sftp-protocol-FTPS");
    assert_eq!(port(cx), "21");
    assert!(!shows(cx, window, "sftp-plain-warning"));
    click(cx, window, "sftp-protocol-FTP");
    assert_eq!(cx.update(|cx| tool.read(cx).protocol()), Protocol::Ftp);
    click(cx, window, "sftp-protocol-SFTP");
    click(cx, window, "sftp-auth-key");
    cx.update_window(window, |_, w, cx| {
        tool.update(cx, |t, cx| {
            t.fill_form(
                "Box",
                "127.0.0.1",
                22,
                "me",
                "/home/me/.ssh/id_ed25519",
                true,
                w,
                cx,
            )
        });
    })
    .unwrap();
    click(cx, window, "sftp-protocol-FTPS");
    assert_eq!(
        cx.update(|cx| tool.read(cx).secret_text(cx)),
        "",
        "a key path is never sent as an FTP password"
    );
    assert!(
        !shows(cx, window, "sftp-auth-key"),
        "FTP logs in with a password"
    );
    click(cx, window, "sftp-protocol-SFTP");
    click(cx, window, "sftp-auth-pass");
    fill_ftp(cx, window, &tool, &server, test_support::password());
    click(cx, window, "sftp-protocol-FTP");
    assert_eq!(
        port(cx),
        server.profile.port.to_string(),
        "a typed port stays"
    );

    fill_ftp(cx, window, &tool, &server, test_support::password());
    click(cx, window, "sftp-connect");
    wait_for(cx, window, "sftp-open-pane");
    assert!(shows(cx, window, "sftp-plain-warning"));
    let saved = saved_on(server.profile.port);
    assert_eq!(saved.protocol, Protocol::Ftp);
    assert_eq!(saved.password, None, "the password is never saved");
    let id = saved.id.clone();

    click(cx, window, "sftp-open-pane");
    let root = mount::remote_path(&id, "/");
    assert_eq!(pane_path(cx, &ws, 0), root);
    assert_eq!(row_names(cx, &ws), vec!["docs", "hello.txt"]);

    navigate_pane(cx, &ws, 1, b.clone());
    cursor_to(cx, &ws, "hello.txt");
    send(cx, window, crate::actions::CopyToOther);
    send(cx, window, crate::actions::ConfirmPrompt);
    assert_eq!(
        std::fs::read_to_string(b.join("hello.txt")).unwrap(),
        "hello ftp"
    );
    cursor_to(cx, &ws, "docs");
    send(cx, window, crate::actions::CopyToOther);
    send(cx, window, crate::actions::ConfirmPrompt);
    assert_eq!(
        std::fs::read_to_string(b.join("docs/inner.txt")).unwrap(),
        "inner bytes"
    );

    navigate_pane(cx, &ws, 0, a.clone());
    navigate_pane(cx, &ws, 1, root.clone());
    cursor_to(cx, &ws, "up.txt");
    send(cx, window, crate::actions::CopyToOther);
    send(cx, window, crate::actions::ConfirmPrompt);
    assert_eq!(
        std::fs::read_to_string(server.served.join("up.txt")).unwrap(),
        "up bytes"
    );

    send(cx, window, crate::actions::SwitchPane);
    cursor_in(cx, &ws, 1, "hello.txt");
    send(cx, window, crate::actions::MoveToOther);
    send(cx, window, crate::actions::ConfirmPrompt);
    assert_eq!(
        std::fs::read_to_string(a.join("hello.txt")).unwrap(),
        "hello ftp"
    );
    assert!(!server.served.join("hello.txt").exists());
    mount::unmount(&id);

    click(cx, window, "server-0");
    let tool = sftp_tool(cx, &ws);
    frame(cx, window);
    assert_eq!(cx.update(|cx| tool.read(cx).protocol()), Protocol::Ftp);
    assert_eq!(
        cx.update(|cx| tool.read(cx).port_text(cx)),
        server.profile.port.to_string()
    );
    assert!(shows(cx, window, "sftp-plain-warning"));
    fill_ftp(cx, window, &tool, &server, test_support::password());
    click(cx, window, "sftp-connect");
    wait_for(cx, window, "sftp-open-pane");
    assert!(
        shows(cx, window, "sftp-plain-warning"),
        "a saved FTP server warns after it connects too"
    );
    click(cx, window, "sftp-disconnect");
}

#[gpui_kit::test]
fn a_wrong_ftp_password_keeps_the_form_and_says_why(cx: &mut TestAppContext) {
    let _serial = serial();
    let _home = HomeGuard::new();
    let (_tmp, a, b) = dirs();
    let server = test_support::start(&_tmp.path().join("ftp"), false);
    let (window, ws) = open(cx, &a, &b);
    send(cx, window, crate::actions::ShowSftp);
    let tool = sftp_tool(cx, &ws);
    click(cx, window, "sftp-protocol-FTP");
    let wrong = test_support::wrong_password();
    fill_ftp(cx, window, &tool, &server, &wrong);
    click(cx, window, "sftp-connect");
    let note = wait_for_note(cx, &tool, "FTP login failed");
    assert!(!note.contains(&wrong), "{note}");
    assert!(!shows(cx, window, "sftp-open-pane"));
    assert!(shows(cx, window, "sftp-connect"));
}

#[gpui_kit::test]
fn ftps_refuses_an_untrusted_certificate_and_connects_once_it_is_trusted(cx: &mut TestAppContext) {
    let _serial = serial();
    let _home = HomeGuard::new();
    let (_tmp, a, b) = dirs();
    let server = test_support::start(&_tmp.path().join("ftps"), true);
    let (window, ws) = open(cx, &a, &b);
    send(cx, window, crate::actions::ShowSftp);
    let tool = sftp_tool(cx, &ws);
    click(cx, window, "sftp-protocol-FTPS");
    fill_ftp(cx, window, &tool, &server, test_support::password());
    click(cx, window, "sftp-connect");
    let note = wait_for_note(cx, &tool, "Could not open a secure connection");
    assert!(note.contains("certificate"), "{note}");
    assert!(!shows(cx, window, "sftp-open-pane"));

    test_support::trust(server.cert.as_deref().unwrap());
    fill_ftp(cx, window, &tool, &server, test_support::password());
    click(cx, window, "sftp-connect");
    wait_for(cx, window, "sftp-open-pane");
    assert!(!shows(cx, window, "sftp-plain-warning"));
    assert_eq!(saved_on(server.profile.port).protocol, Protocol::Ftps);
}

#[gpui_kit::test]
fn a_broken_ftp_download_keeps_the_local_file_it_would_replace(cx: &mut TestAppContext) {
    let _serial = serial();
    let _home = HomeGuard::new();
    let (_tmp, a, b) = dirs();
    let server = test_support::start_cutting_downloads(&_tmp.path().join("ftp"), 4);
    std::fs::write(server.served.join("hello.txt"), "hello ftp").unwrap();
    std::fs::write(a.join("hello.txt"), "old copy").unwrap();
    let (window, ws) = open(cx, &a, &b);
    send(cx, window, crate::actions::ShowSftp);
    let tool = sftp_tool(cx, &ws);
    click(cx, window, "sftp-protocol-FTP");
    let password = server.profile.password.clone().unwrap();
    fill_ftp(cx, window, &tool, &server, &password);
    click(cx, window, "sftp-connect");
    wait_for(cx, window, "sftp-item-0");

    double_click(cx, window, "sftp-item-0");
    wait_for_note(cx, &tool, "Failed to download /hello.txt");
    assert_eq!(
        std::fs::read_to_string(a.join("hello.txt")).unwrap(),
        "old copy"
    );
    let mut left: Vec<_> = std::fs::read_dir(&a)
        .unwrap()
        .map(|e| e.unwrap().file_name())
        .collect();
    left.sort();
    assert_eq!(left, ["hello.txt", "notes.txt"], "no partial file is left");
    click(cx, window, "sftp-disconnect");
}

#[cfg(unix)]
#[gpui_kit::test]
fn a_linked_server_folder_opens_and_moves_out_while_its_target_stays(cx: &mut TestAppContext) {
    let _serial = serial();
    let _home = HomeGuard::new();
    let (_tmp, a, b) = dirs();
    let server = test_support::start(&_tmp.path().join("ftp"), false);
    let served = &server.served;
    std::fs::create_dir_all(served.join("public_html")).unwrap();
    std::fs::write(served.join("public_html/index.html"), "<p>hi</p>").unwrap();
    std::os::unix::fs::symlink("public_html", served.join("www")).unwrap();
    let session =
        oryn_core::services::remote::session::RemoteSession::connect(&server.profile).unwrap();
    let id = server.profile.id.clone();
    mount::mount(
        &id,
        &server.profile.name,
        std::sync::Arc::new(parking_lot::Mutex::new(session)),
    );
    let root = mount::remote_path(&id, "/");
    let (window, ws) = open(cx, &a, &b);
    navigate_pane(cx, &ws, 0, root.clone());
    assert_eq!(row_names(cx, &ws), vec!["public_html", "www"]);

    cursor_to(cx, &ws, "www");
    send(cx, window, crate::actions::OpenEntry);
    assert_eq!(pane_path(cx, &ws, 0), mount::remote_path(&id, "/www"));
    assert_eq!(row_names(cx, &ws), vec!["index.html"]);
    send(cx, window, crate::actions::GoParent);
    assert_eq!(pane_path(cx, &ws, 0), root);

    cursor_to(cx, &ws, "www");
    send(cx, window, crate::actions::MoveToOther);
    send(cx, window, crate::actions::ConfirmPrompt);
    assert_eq!(
        std::fs::read_to_string(b.join("www/index.html")).unwrap(),
        "<p>hi</p>"
    );
    assert!(std::fs::symlink_metadata(served.join("www")).is_err());
    assert_eq!(
        std::fs::read_to_string(served.join("public_html/index.html")).unwrap(),
        "<p>hi</p>",
        "moving a link out never touches its target"
    );
    mount::unmount(&id);
}
