use super::eject::Stubbed;
use super::*;
use crate::tools::home::Section;
use oryn_core::eject::plan;
use oryn_core::format::fmt_size;
use oryn_core::stats::{Volume, volume_label};
use oryn_core::tools::launch::Os;

const GIB: u64 = 1024 * 1024 * 1024;

fn nas(mount: &Path) -> Volume {
    Volume {
        name: "photos (\\\\nas)".into(),
        mount: mount.to_path_buf(),
        total: 4 * GIB,
        free: GIB,
        removable: false,
        network: true,
    }
}

#[gpui_kit::test]
fn a_network_drive_is_in_the_sidebar_and_on_home_by_its_share_name(cx: &mut TestAppContext) {
    let _serial = serial();
    let (tmp, a, b) = dirs();
    let mount = tmp.path().join("z");
    std::fs::create_dir_all(&mount).unwrap();
    let (window, ws) = open(cx, &a, &b);
    let volume = nas(&mount);
    cx.update(|cx| ws.update(cx, |w, cx| w.set_volumes_for_test(vec![volume.clone()], cx)));

    assert!(on_screen(cx, window, "drive-0"));
    run_command(cx, window, "Home");
    let tool = cx.update(|cx| ws.read(cx).home_tool()).unwrap();
    let listed = cx.update(|cx| tool.read(cx).listed(Section::Drives));
    let label = volume_label(&volume, Os::current());
    assert!(label.starts_with("photos (\\\\nas)"), "{label}");
    assert_eq!(
        listed,
        [(
            label,
            format!(
                "{} free of {}",
                fmt_size(Some(GIB)),
                fmt_size(Some(4 * GIB))
            )
        )]
    );
}

#[gpui_kit::test]
fn a_network_drive_ejects_with_its_eject_button(cx: &mut TestAppContext) {
    let _serial = serial();
    let stubbed = Stubbed::new(None);
    let (tmp, a, b) = dirs();
    let mount = tmp.path().join("z");
    std::fs::create_dir_all(&mount).unwrap();
    let (window, ws) = open(cx, &a, &b);
    let volume = nas(&mount);
    cx.update(|cx| ws.update(cx, |w, cx| w.set_volumes_for_test(vec![volume.clone()], cx)));

    assert!(on_screen(cx, window, "eject-0"));
    click(cx, window, "eject-0");
    cx.run_until_parked();

    assert_eq!(stubbed.ran(), plan(&volume, Os::current(), None, false));
}
