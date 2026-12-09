use super::*;

use std::net::TcpListener;
use std::sync::Arc;

use crate::tools::sftp::SftpTool;
use oryn_core::services::remote::mount;
use oryn_core::services::remote::profile::{self, RemoteProfile};
use oryn_core::services::remote::session::RemoteSession;

pub(super) fn sftp_tool(cx: &mut TestAppContext, ws: &Entity<Workspace>) -> Entity<SftpTool> {
    cx.update(|cx| ws.read(cx).tool_view::<SftpTool>())
        .expect("the SFTP tool is open")
}

fn fill(
    cx: &mut TestAppContext,
    window: AnyWindowHandle,
    tool: &Entity<SftpTool>,
    fields: [&str; 4],
    port: u16,
    use_key: bool,
) {
    let [name, host, user, secret] = fields;
    cx.update_window(window, |_, w, cx| {
        tool.update(cx, |t, cx| {
            t.fill_form(name, host, port, user, secret, use_key, w, cx)
        });
    })
    .unwrap();
}

pub(super) fn shows(cx: &mut TestAppContext, window: AnyWindowHandle, sel: &'static str) -> bool {
    frame(cx, window);
    let mut v = VisualTestContext::from_window(window, cx);
    v.debug_bounds(sel).is_some()
}

pub(super) fn wait_for(cx: &mut TestAppContext, window: AnyWindowHandle, sel: &'static str) {
    let found = (0..200).any(|_| {
        std::thread::sleep(Duration::from_millis(25));
        shows(cx, window, sel)
    });
    assert!(found, "nothing on screen called {sel}");
}

fn with_server(dir: &Path, body: impl FnOnce(TestServer)) {
    test_server(dir).map(body);
}

fn saved_profile_on(port: u16) -> RemoteProfile {
    profile::load_profiles()
        .unwrap()
        .into_iter()
        .rev()
        .find(|p| p.port == port)
        .expect("the connection was saved")
}

fn connect_and_trust(
    cx: &mut TestAppContext,
    window: AnyWindowHandle,
    ws: &Entity<Workspace>,
    server: &TestServer,
    dir: &Path,
) -> RemoteProfile {
    send(cx, window, crate::actions::ShowSftp);
    let tool = sftp_tool(cx, ws);
    let key = server.profile.key_path.clone().unwrap();
    fill(
        cx,
        window,
        &tool,
        ["Test server", "127.0.0.1", &server.profile.username, &key],
        server.profile.port,
        true,
    );
    click(cx, window, "sftp-connect");
    wait_for(cx, window, "sftp-trust");
    click(cx, window, "sftp-trust");
    wait_for(cx, window, "sftp-open-pane");
    let saved = saved_profile_on(server.profile.port);
    assert_eq!(
        saved.expected_fingerprint.as_deref(),
        Some(format!("SHA256:{}", host_fingerprint(&dir.join("host.pub"))).as_str())
    );
    saved
}

#[gpui_kit::test]
fn a_new_connection_is_saved_with_an_id_before_it_connects(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    let (window, ws) = open(cx, &a, &b);
    send(cx, window, crate::actions::ShowSftp);
    let tool = sftp_tool(cx, &ws);
    let closed = TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    fill(
        cx,
        window,
        &tool,
        ["Lab box", "127.0.0.1", "tester", ""],
        closed,
        false,
    );
    click(cx, window, "sftp-connect");
    let saved = saved_profile_on(closed);
    assert!(!saved.id.is_empty());
    assert_eq!(saved.name, "Lab box");
    assert_eq!(saved.username, "tester");
    assert!(shows(cx, window, "sftp-connect"));
    assert!(!shows(cx, window, "sftp-open-pane"));
}

#[gpui_kit::test]
fn open_in_pane_mounts_the_server_and_closes_the_tool(cx: &mut TestAppContext) {
    let _serial = serial();
    let _home = HomeGuard::new();
    let (_tmp, a, b) = dirs();
    with_server(_tmp.path(), |server| {
        let (window, ws) = open(cx, &a, &b);
        let saved = connect_and_trust(cx, window, &ws, &server, _tmp.path());
        let id = saved.id.clone();
        assert!(mount::session(&id).is_none());

        click(cx, window, "sftp-open-pane");

        assert!(mount::session(&id).is_some());
        assert_eq!(cx.update(|cx| ws.read(cx).tool_kind()), None);
        assert_eq!(pane_path(cx, &ws, 0), mount::remote_path(&id, "/"));
        let title = cx.update(|cx| ws.read(cx).pane_at(0).read(cx).title().to_string());
        assert_eq!(title, "Test server");
        mount::unmount(&id);
    });
}

#[gpui_kit::test]
fn disconnect_removes_the_browser_and_unmounts_the_server(cx: &mut TestAppContext) {
    let _serial = serial();
    let _home = HomeGuard::new();
    let (_tmp, a, b) = dirs();
    with_server(_tmp.path(), |server| {
        let (window, ws) = open(cx, &a, &b);
        let saved = connect_and_trust(cx, window, &ws, &server, _tmp.path());
        let id = saved.id.clone();
        let session = RemoteSession::connect(&server.profile).unwrap();
        mount::mount(&id, &saved.name, Arc::new(parking_lot::Mutex::new(session)));
        assert!(shows(cx, window, "sftp-open-pane"));
        assert!(mount::session(&id).is_some());

        click(cx, window, "sftp-disconnect");

        assert!(mount::session(&id).is_none());
        assert!(!shows(cx, window, "sftp-open-pane"));
        assert!(shows(cx, window, "sftp-connect"));
    });
}
