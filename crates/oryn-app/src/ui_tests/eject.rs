use super::*;
use oryn_core::eject::{Cmd, plan, set_runner};
use oryn_core::stats::Volume;
use oryn_core::tools::launch::Os;
use parking_lot::Mutex;

static RAN: Mutex<Vec<Cmd>> = Mutex::new(Vec::new());
static FAILURE: Mutex<Option<String>> = Mutex::new(None);

fn stub(cmd: &Cmd) -> Result<(), String> {
    RAN.lock().push(cmd.clone());
    match FAILURE.lock().clone() {
        Some(message) => Err(message),
        None => Ok(()),
    }
}

pub(crate) struct Stubbed;

impl Stubbed {
    pub(crate) fn new(failure: Option<&str>) -> Self {
        RAN.lock().clear();
        *FAILURE.lock() = failure.map(str::to_string);
        set_runner(Some(stub));
        Stubbed
    }

    pub(crate) fn ran(&self) -> Vec<Cmd> {
        RAN.lock().clone()
    }
}

impl Drop for Stubbed {
    fn drop(&mut self) {
        set_runner(None);
    }
}

fn label(mount: &Path) -> String {
    oryn_core::stats::volume_label(&usb(mount, true, false), Os::current())
}

fn usb(mount: &Path, removable: bool, network: bool) -> Volume {
    Volume {
        name: "USB".into(),
        mount: mount.to_path_buf(),
        total: 100,
        free: 40,
        removable,
        network,
    }
}

fn drive(tmp: &tempfile::TempDir) -> PathBuf {
    let mount = tmp.path().join("usb");
    std::fs::create_dir_all(mount.join("sub")).unwrap();
    std::fs::write(mount.join("sub").join("file.txt"), "bytes").unwrap();
    mount
}

fn inject(cx: &mut TestAppContext, ws: &Entity<Workspace>, volumes: Vec<Volume>) {
    cx.update(|cx| ws.update(cx, |w, cx| w.set_volumes_for_test(volumes, cx)));
}

fn volumes(cx: &mut TestAppContext, ws: &Entity<Workspace>) -> Vec<Volume> {
    cx.update(|cx| ws.read(cx).volumes_for_test())
}

fn status(cx: &mut TestAppContext, ws: &Entity<Workspace>) -> String {
    cx.update(|cx| ws.read(cx).status_text(cx))
}

fn right_click(cx: &mut TestAppContext, window: AnyWindowHandle, sel: &'static str) {
    let at = bounds_of(cx, window, sel).center();
    let mut v = VisualTestContext::from_window(window, cx);
    v.simulate_mouse_down(at, MouseButton::Right, Modifiers::none());
    v.simulate_mouse_up(at, MouseButton::Right, Modifiers::none());
    v.run_until_parked();
}

fn wait_for_home(cx: &mut TestAppContext, ws: &Entity<Workspace>, side: usize) {
    settle(cx, ws, side);
}

#[gpui_kit::test]
fn the_eject_button_runs_the_platform_plan_and_moves_panes_home(cx: &mut TestAppContext) {
    let _serial = serial();
    let stubbed = Stubbed::new(None);
    let (tmp, a, b) = dirs();
    let mount = drive(&tmp);
    let (window, ws) = open(cx, &a, &b);
    let volume = usb(&mount, true, false);
    inject(cx, &ws, vec![volume.clone()]);
    navigate_pane(cx, &ws, 0, mount.join("sub"));

    click(cx, window, "eject-0");
    wait_for_home(cx, &ws, 0);

    assert_eq!(stubbed.ran(), plan(&volume, Os::current(), None, false));
    assert_eq!(pane_path(cx, &ws, 0), crate::workspace::home_dir());
    assert_eq!(pane_path(cx, &ws, 1), b);
    assert!(volumes(cx, &ws).is_empty());
    assert!(!on_screen(cx, window, "drive-0"));
    assert!(!status(cx, &ws).starts_with("Can't eject"));
}

#[gpui_kit::test]
fn every_pane_and_tab_on_the_drive_moves_home(cx: &mut TestAppContext) {
    let _serial = serial();
    let _stubbed = Stubbed::new(None);
    let (tmp, a, b) = dirs();
    let mount = drive(&tmp);
    let (window, ws) = open(cx, &a, &mount);
    inject(cx, &ws, vec![usb(&mount, true, false)]);
    send(cx, window, crate::actions::NewTab);
    navigate_pane(cx, &ws, 0, mount.clone());

    click(cx, window, "eject-0");
    wait_for_home(cx, &ws, 0);
    wait_for_home(cx, &ws, 1);

    assert_eq!(pane_path(cx, &ws, 0), crate::workspace::home_dir());
    assert_eq!(pane_path(cx, &ws, 1), crate::workspace::home_dir());
    send(cx, window, crate::actions::PrevTab);
    assert_eq!(pane_path(cx, &ws, 0), a);
    assert_ne!(b, mount);
}

#[gpui_kit::test]
fn a_running_copy_to_the_drive_makes_eject_refuse(cx: &mut TestAppContext) {
    let _serial = serial();
    let stubbed = Stubbed::new(None);
    let (tmp, a, _b) = dirs();
    let mount = drive(&tmp);
    std::fs::write(a.join("second.txt"), "more").unwrap();
    let (window, ws) = open(cx, &a, &mount);
    inject(cx, &ws, vec![usb(&mount, true, false)]);
    let gate = crate::workspace::hold_next_job();
    start_copy(cx, window, &ws, "notes.txt");
    start_copy(cx, window, &ws, "second.txt");

    click(cx, window, "eject-0");

    let line = |name: &str| format!("Copying {name} to {}", mount.display());
    assert_eq!(
        status(cx, &ws),
        format!(
            "Can't eject {}: {}; {} is using it.",
            label(&mount),
            line("notes.txt"),
            line("second.txt")
        )
    );
    assert!(stubbed.ran().is_empty());
    assert_eq!(volumes(cx, &ws).len(), 1);
    assert_eq!(pane_path(cx, &ws, 1), mount);
    gate.send(()).unwrap();
    cx.run_until_parked();
}

#[gpui_kit::test]
fn a_copy_from_the_drive_makes_eject_refuse(cx: &mut TestAppContext) {
    let _serial = serial();
    let stubbed = Stubbed::new(None);
    let (tmp, _a, b) = dirs();
    let mount = drive(&tmp);
    std::fs::write(mount.join("big.txt"), "bytes").unwrap();
    let (window, ws) = open(cx, &mount, &b);
    inject(cx, &ws, vec![usb(&mount, true, false)]);
    let gate = crate::workspace::hold_next_job();
    start_copy(cx, window, &ws, "big.txt");

    click(cx, window, "eject-0");

    assert_eq!(
        status(cx, &ws),
        format!(
            "Can't eject {}: Copying big.txt to {} is using it.",
            label(&mount),
            b.display()
        )
    );
    assert!(stubbed.ran().is_empty());
    gate.send(()).unwrap();
    cx.run_until_parked();
}

#[gpui_kit::test]
fn an_os_failure_is_shown_and_the_drive_stays(cx: &mut TestAppContext) {
    let _serial = serial();
    let stubbed = Stubbed::new(Some("Resource busy: file.txt is open"));
    let (tmp, a, b) = dirs();
    let mount = drive(&tmp);
    let (window, ws) = open(cx, &a, &b);
    inject(cx, &ws, vec![usb(&mount, true, false)]);
    navigate_pane(cx, &ws, 0, mount.join("sub"));

    click(cx, window, "eject-0");
    cx.run_until_parked();

    assert_eq!(
        status(cx, &ws),
        format!(
            "Can't eject {}: Resource busy: file.txt is open",
            label(&mount)
        )
    );
    assert!(!stubbed.ran().is_empty());
    assert_eq!(volumes(cx, &ws).len(), 1);
    assert_eq!(pane_path(cx, &ws, 0), mount.join("sub"));
    assert!(on_screen(cx, window, "drive-0"));
}

#[gpui_kit::test]
fn only_removable_and_network_drives_can_be_ejected(cx: &mut TestAppContext) {
    let _serial = serial();
    let stubbed = Stubbed::new(None);
    let (tmp, a, b) = dirs();
    let internal = tmp.path().join("internal");
    let nas = tmp.path().join("nas");
    std::fs::create_dir_all(&internal).unwrap();
    std::fs::create_dir_all(&nas).unwrap();
    let (window, ws) = open(cx, &a, &b);
    let share = usb(&nas, false, true);
    inject(cx, &ws, vec![usb(&internal, false, false), share.clone()]);

    assert!(on_screen(cx, window, "drive-0"));
    assert!(!on_screen(cx, window, "eject-0"));
    right_click(cx, window, "drive-0");
    assert!(!on_screen(cx, window, "menu-Eject"));

    click(cx, window, "eject-1");
    cx.run_until_parked();

    assert_eq!(stubbed.ran(), plan(&share, Os::current(), None, false));
    assert_eq!(volumes(cx, &ws).len(), 1);
}

#[gpui_kit::test]
fn the_context_menu_ejects_like_the_button(cx: &mut TestAppContext) {
    let _serial = serial();
    let stubbed = Stubbed::new(None);
    let (tmp, a, b) = dirs();
    let mount = drive(&tmp);
    let (window, ws) = open(cx, &a, &b);
    let volume = usb(&mount, true, false);
    inject(cx, &ws, vec![volume.clone()]);
    navigate_pane(cx, &ws, 0, mount.clone());

    right_click(cx, window, "drive-0");
    assert!(on_screen(cx, window, "menu-Eject"));
    click(cx, window, "menu-Eject");
    wait_for_home(cx, &ws, 0);

    assert_eq!(stubbed.ran(), plan(&volume, Os::current(), None, false));
    assert_eq!(pane_path(cx, &ws, 0), crate::workspace::home_dir());
    assert!(volumes(cx, &ws).is_empty());
}

#[gpui_kit::test]
fn ejecting_a_drive_that_already_left_does_nothing(cx: &mut TestAppContext) {
    let _serial = serial();
    let stubbed = Stubbed::new(None);
    let (tmp, a, b) = dirs();
    let mount = drive(&tmp);
    let (window, ws) = open(cx, &a, &b);
    inject(cx, &ws, vec![usb(&mount, true, false)]);

    right_click(cx, window, "drive-0");
    inject(cx, &ws, Vec::new());
    click(cx, window, "menu-Eject");
    cx.run_until_parked();

    assert!(stubbed.ran().is_empty());
    assert_eq!(pane_path(cx, &ws, 0), a);
}

#[gpui_kit::test]
fn the_palette_ejects_the_drive_of_the_current_folder(cx: &mut TestAppContext) {
    let _serial = serial();
    let stubbed = Stubbed::new(None);
    let (tmp, a, b) = dirs();
    let mount = drive(&tmp);
    let (window, ws) = open(cx, &a, &b);
    let volume = usb(&mount, true, false);
    inject(cx, &ws, vec![volume.clone()]);

    run_command(cx, window, "Eject Drive");
    assert_eq!(
        status(cx, &ws),
        "The current folder is not on a removable or network drive."
    );
    assert!(stubbed.ran().is_empty());

    navigate_pane(cx, &ws, 0, mount.join("sub"));
    run_command(cx, window, "Eject Drive");
    wait_for_home(cx, &ws, 0);

    assert_eq!(stubbed.ran(), plan(&volume, Os::current(), None, false));
    assert_eq!(pane_path(cx, &ws, 0), crate::workspace::home_dir());
}
