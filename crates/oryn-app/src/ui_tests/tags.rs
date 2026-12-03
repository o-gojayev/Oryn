use super::*;
use crate::tools::tags::TagsTool;

fn tags_tool(cx: &mut TestAppContext, ws: &Entity<Workspace>) -> Entity<TagsTool> {
    cx.update(|cx| ws.read(cx).tool_view::<TagsTool>())
        .expect("the tags tool is open")
}

fn filter_name(cx: &mut TestAppContext, ws: &Entity<Workspace>) -> String {
    let tool = tags_tool(cx, ws);
    cx.update(|cx| tool.read(cx).filter_name().to_string())
}

fn tagged_count(cx: &mut TestAppContext, ws: &Entity<Workspace>) -> usize {
    let tool = tags_tool(cx, ws);
    cx.update(|cx| tool.read(cx).tagged_count())
}

fn confirm_question(cx: &mut TestAppContext, ws: &Entity<Workspace>) -> Option<String> {
    let tool = tags_tool(cx, ws);
    cx.update(|cx| tool.read(cx).confirm_question())
}

fn is_on_screen(cx: &mut TestAppContext, window: AnyWindowHandle, sel: &'static str) -> bool {
    frame(cx, window);
    VisualTestContext::from_window(window, cx)
        .debug_bounds(sel)
        .is_some()
}

fn backspace_name(cx: &mut TestAppContext, window: AnyWindowHandle) {
    VisualTestContext::from_window(window, cx).simulate_keystrokes("backspace backspace backspace");
}

#[gpui_kit::test]
fn enter_in_the_name_field_adds_the_tag(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    let (window, ws) = open(cx, &a, &b);
    tags_tool_on(cx, window, &ws, "notes.txt");

    type_tag_name(cx, window, "Teal");
    VisualTestContext::from_window(window, cx).simulate_keystrokes("enter");
    cx.run_until_parked();
    let defs = oryn_core::tools::tag_defs::TagDefs::load();
    assert_eq!(defs.list.last().unwrap().name, "Teal");
    assert_eq!(defs.list.len(), 8);
}

#[gpui_kit::test]
fn clicking_a_swatch_toggles_the_tag_on_the_selected_file(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    let file = a.join("notes.txt");
    let (window, ws) = open(cx, &a, &b);
    tags_tool_on(cx, window, &ws, "notes.txt");

    click(cx, window, "tag-set-4");
    assert_eq!(oryn_core::tools::tags::Tags::load().of(&file), ["Blue"]);
    click(cx, window, "tag-set-4");
    assert!(oryn_core::tools::tags::Tags::load().of(&file).is_empty());
}

#[gpui_kit::test]
fn a_damaged_tags_file_is_kept_as_bad_when_a_tag_changes(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    let file = a.join("notes.txt");
    std::fs::write(data_dir().join("tags.json"), "{ not json").unwrap();
    let (window, ws) = open(cx, &a, &b);
    tags_tool_on(cx, window, &ws, "notes.txt");

    click(cx, window, "tag-set-4");
    assert_eq!(
        std::fs::read_to_string(data_dir().join("tags.json.bad")).unwrap(),
        "{ not json"
    );
    assert_eq!(oryn_core::tools::tags::Tags::load().of(&file), ["Blue"]);
}

#[gpui_kit::test]
fn clicking_a_filter_chip_shows_that_tags_files(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    let file = a.join("notes.txt");
    let mut tags = oryn_core::tools::tags::Tags::load();
    tags.toggle(std::slice::from_ref(&file), "Green");
    tags.save();
    let (window, ws) = open(cx, &a, &b);
    tags_tool_on(cx, window, &ws, "notes.txt");
    assert_eq!(filter_name(cx, &ws), "Red");
    assert_eq!(tagged_count(cx, &ws), 0);

    click(cx, window, "tag-filter-3");
    assert_eq!(filter_name(cx, &ws), "Green");
    assert_eq!(tagged_count(cx, &ws), 1);
}

#[gpui_kit::test]
fn renaming_the_filter_tag_keeps_the_filter_on_it(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    let file = a.join("notes.txt");
    let mut tags = oryn_core::tools::tags::Tags::load();
    tags.toggle(std::slice::from_ref(&file), "Red");
    tags.save();
    let (window, ws) = open(cx, &a, &b);
    tags_tool_on(cx, window, &ws, "notes.txt");

    click(cx, window, "tag-rename-0");
    backspace_name(cx, window);
    VisualTestContext::from_window(window, cx).simulate_input("Crimson");
    cx.run_until_parked();
    click(cx, window, "tag-rename-save-0");

    assert_eq!(filter_name(cx, &ws), "Crimson");
    assert_eq!(
        oryn_core::tools::tag_defs::TagDefs::load().list[0].name,
        "Crimson"
    );
    assert_eq!(oryn_core::tools::tags::Tags::load().of(&file), ["Crimson"]);
}

#[gpui_kit::test]
fn renaming_to_an_existing_name_shows_an_error(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    let (window, ws) = open(cx, &a, &b);
    tags_tool_on(cx, window, &ws, "notes.txt");

    click(cx, window, "tag-rename-0");
    backspace_name(cx, window);
    VisualTestContext::from_window(window, cx).simulate_input("blue");
    cx.run_until_parked();
    click(cx, window, "tag-rename-save-0");

    bounds_of(cx, window, "tag-error");
    assert_eq!(
        oryn_core::tools::tag_defs::TagDefs::load().list[0].name,
        "Red"
    );
}

#[gpui_kit::test]
fn cancelling_a_rename_keeps_the_old_name(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    let (window, ws) = open(cx, &a, &b);
    tags_tool_on(cx, window, &ws, "notes.txt");

    click(cx, window, "tag-rename-0");
    backspace_name(cx, window);
    VisualTestContext::from_window(window, cx).simulate_input("Scarlet");
    cx.run_until_parked();
    click(cx, window, "tag-rename-cancel-0");

    assert!(!is_on_screen(cx, window, "tag-rename-save-0"));
    bounds_of(cx, window, "tag-rename-0");
    assert_eq!(
        oryn_core::tools::tag_defs::TagDefs::load().list[0].name,
        "Red"
    );
}

#[gpui_kit::test]
fn clicking_a_colour_dot_twice_closes_the_swatches(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    let (window, ws) = open(cx, &a, &b);
    tags_tool_on(cx, window, &ws, "notes.txt");

    click(cx, window, "tag-dot-0");
    bounds_of(cx, window, "tag-color-0-0");
    click(cx, window, "tag-dot-0");
    assert!(!is_on_screen(cx, window, "tag-color-0-0"));
}

#[gpui_kit::test]
fn delete_asks_how_many_files_the_tag_is_on(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    std::fs::write(a.join("fresh.txt"), "new").unwrap();
    let mut tags = oryn_core::tools::tags::Tags::load();
    tags.toggle(&[a.join("notes.txt"), a.join("fresh.txt")], "Red");
    tags.save();
    let (window, ws) = open(cx, &a, &b);
    tags_tool_on(cx, window, &ws, "notes.txt");

    click(cx, window, "tag-delete-0");
    assert_eq!(
        confirm_question(cx, &ws).as_deref(),
        Some("Remove \u{201c}Red\u{201d} from 2 items?")
    );
    click(cx, window, "tag-delete-no");
    click(cx, window, "tag-delete-1");
    assert_eq!(
        confirm_question(cx, &ws).as_deref(),
        Some("Remove \u{201c}Orange\u{201d}?")
    );
}

#[gpui_kit::test]
fn deleting_the_filter_tag_moves_the_filter_to_the_first_tag(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    let (window, ws) = open(cx, &a, &b);
    tags_tool_on(cx, window, &ws, "notes.txt");
    assert_eq!(filter_name(cx, &ws), "Red");

    click(cx, window, "tag-delete-0");
    click(cx, window, "tag-delete-yes");

    let defs = oryn_core::tools::tag_defs::TagDefs::load();
    assert!(defs.color("Red").is_none());
    assert_eq!(filter_name(cx, &ws), "Orange");
}

#[gpui_kit::test]
fn cancelling_a_delete_keeps_the_tag(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    let (window, ws) = open(cx, &a, &b);
    tags_tool_on(cx, window, &ws, "notes.txt");

    click(cx, window, "tag-delete-0");
    click(cx, window, "tag-delete-no");

    assert!(!is_on_screen(cx, window, "tag-delete-yes"));
    assert_eq!(oryn_core::tools::tag_defs::TagDefs::load().list.len(), 7);
}
