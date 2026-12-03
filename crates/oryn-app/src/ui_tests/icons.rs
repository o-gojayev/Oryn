use super::*;

fn drawn() -> Vec<String> {
    crate::icons::DRAWN
        .lock()
        .unwrap()
        .iter()
        .cloned()
        .collect()
}

#[gpui_kit::test]
fn the_sync_browsing_button_draws_its_icon(cx: &mut TestAppContext) {
    let _serial = serial();
    show_every_section_and_button();
    let (_tmp, a, b) = dirs();
    let (window, _ws) = open(cx, &a, &b);
    frame(cx, window);
    assert!(drawn().contains(&"oryn/sync-toggle".to_string()));
    assert!(bounds_of(cx, window, "btn-sync-toggle").size.width > px(0.0));
}

#[gpui_kit::test]
fn the_title_bar_toolbar_sidebar_more_menu_and_palette_draw_only_icons_that_have_an_image(
    cx: &mut TestAppContext,
) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    std::fs::write(a.join("notes.txt"), "x").unwrap();
    let (window, ws) = open(cx, &a, &b);
    frame(cx, window);
    click(cx, window, "tool-more");
    frame(cx, window);
    click(cx, window, "sidebar-toggle");
    frame(cx, window);
    send(cx, window, crate::actions::OpenPalette);
    frame(cx, window);
    assert_eq!(overlays(cx, &ws), ["palette"]);
    set_palette_query(cx, window, &ws, "open");
    frame(cx, window);
    let drawn = drawn();
    for name in [
        "oryn/more",
        "folder-tree",
        "folder-x",
        "app-window",
        "file-pen",
    ] {
        assert!(drawn.contains(&name.to_string()), "{name} in {drawn:?}");
    }
}

#[test]
fn every_palette_command_has_an_icon_with_an_image() {
    let _serial = serial();
    for (name, label, ..) in crate::workspace::palette::COMMANDS {
        let _ = crate::icons::icon(name, 16.0, gpui_kit::black());
        assert!(drawn().contains(&name.to_string()), "{label}");
    }
}

#[test]
#[should_panic(expected = "icons/no-such-icon.svg has no image")]
fn drawing_an_icon_without_an_image_fails_the_test() {
    let _ = crate::icons::icon("no-such-icon", 16.0, gpui_kit::black());
}
