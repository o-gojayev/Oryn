use super::*;
use std::time::SystemTime;

use crate::tools::search::SearchTool;
use oryn_core::saved_searches::{SavedSearch, SavedSearches};

const DAY: Duration = Duration::from_secs(86_400);

fn age(path: &Path, days: u32) {
    std::fs::OpenOptions::new()
        .write(true)
        .open(path)
        .unwrap()
        .set_modified(SystemTime::now() - DAY * days)
        .unwrap();
}

fn folder() -> (tempfile::TempDir, PathBuf, PathBuf) {
    let (tmp, a, b) = dirs();
    std::fs::write(a.join("report.txt"), "x".repeat(30)).unwrap();
    std::fs::write(a.join("old.txt"), "x".repeat(30)).unwrap();
    std::fs::write(a.join("tiny.txt"), "x").unwrap();
    age(&a.join("old.txt"), 30);
    (tmp, a, b)
}

fn search(cx: &mut TestAppContext, ws: &Entity<Workspace>) -> Entity<SearchTool> {
    cx.update(|cx| ws.read(cx).search_tool())
        .expect("the search panel is open")
}

fn fill(
    cx: &mut TestAppContext,
    window: AnyWindowHandle,
    field: &Entity<gpui_kit::component::input::InputState>,
    text: &str,
) {
    cx.update_window(window, |_, w, cx| {
        field.update(cx, |s, cx| s.set_value(text.to_string(), w, cx))
    })
    .unwrap();
}

fn typed(cx: &mut TestAppContext, tool: &Entity<SearchTool>) -> [String; 3] {
    cx.update(|cx| {
        let tool = tool.read(cx);
        [tool.name_field(), tool.size_field(), tool.modified_field()]
            .map(|f| f.read(cx).value().to_string())
    })
}

fn hits(cx: &mut TestAppContext, tool: &Entity<SearchTool>) -> Vec<String> {
    let mut names: Vec<String> = cx
        .update(|cx| tool.read(cx).hit_paths())
        .iter()
        .map(|p| p.file_name().unwrap().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

fn recent_texts(cx: &mut TestAppContext, window: AnyWindowHandle, ws: &Entity<Workspace>) {
    send(cx, window, crate::actions::ShowSearch);
    let tool = search(cx, ws);
    let (name, size, modified) = cx.update(|cx| {
        let t = tool.read(cx);
        (t.name_field(), t.size_field(), t.modified_field())
    });
    fill(cx, window, &name, "txt");
    fill(cx, window, &size, ">10 B");
    fill(cx, window, &modified, "7d");
    click(cx, window, "search-go");
    assert_eq!(hits(cx, &tool), ["report.txt"]);
    click(cx, window, "save-search");
    assert_eq!(dialog_kind_of(cx, ws), Some("save-search"));
    assert_eq!(dialog_text(cx, ws), "txt");
    cx.update_window(window, |_, w, cx| {
        ws.update(cx, |ws, cx| ws.set_dialog_value("Recent texts", w, cx))
    })
    .unwrap();
    click(cx, window, "dialog-Save");
    assert_eq!(dialog_kind_of(cx, ws), None);
}

fn saved(cx: &mut TestAppContext, ws: &Entity<Workspace>) -> Vec<SavedSearch> {
    cx.update(|cx| ws.read(cx).saved_search_list())
}

fn on_disk() -> Vec<SavedSearch> {
    SavedSearches::load_from(&data_dir().join("saved_searches.json")).list
}

fn right_click(cx: &mut TestAppContext, window: AnyWindowHandle, sel: &'static str) {
    let at = bounds_of(cx, window, sel).center();
    let mut v = VisualTestContext::from_window(window, cx);
    v.simulate_mouse_down(at, MouseButton::Right, Modifiers::none());
    v.simulate_mouse_up(at, MouseButton::Right, Modifiers::none());
    v.run_until_parked();
}

#[gpui_kit::test]
fn a_saved_search_comes_back_after_a_restart_and_shows_live_results(cx: &mut TestAppContext) {
    let _serial = serial();
    show_every_section_and_button();
    let (_tmp, a, b) = folder();
    let (window, ws) = open(cx, &a, &b);
    recent_texts(cx, window, &ws);

    let stored = saved(cx, &ws);
    assert_eq!(stored.len(), 1);
    assert_eq!(stored[0].name, "Recent texts");
    assert_eq!(stored[0].root, a);
    assert_eq!(stored[0].name_query, "txt");
    assert_eq!(stored[0].size, ">10 B");
    assert_eq!(stored[0].modified, "7d");
    assert_eq!(on_disk(), stored);
    send(cx, window, crate::actions::CancelPrompt);

    let (window, ws) = open(cx, &b, &b);
    assert_eq!(saved(cx, &ws), stored);
    click(cx, window, "saved-search-0");
    assert_eq!(
        cx.update(|cx| ws.read(cx).tool_kind()),
        Some(ToolKind::Search)
    );
    let tool = search(cx, &ws);
    assert_eq!(typed(cx, &tool), ["txt", ">10 B", "7d"]);
    assert_eq!(cx.update(|cx| tool.read(cx).root().to_path_buf()), a);
    assert_eq!(hits(cx, &tool), ["report.txt"]);

    send(cx, window, crate::actions::CancelPrompt);
    std::fs::write(a.join("fresh.txt"), "y".repeat(40)).unwrap();
    click(cx, window, "saved-search-0");
    let tool = search(cx, &ws);
    assert_eq!(hits(cx, &tool), ["fresh.txt", "report.txt"]);
}

#[gpui_kit::test]
fn a_relative_date_filter_follows_the_clock_each_time_it_runs(cx: &mut TestAppContext) {
    let _serial = serial();
    show_every_section_and_button();
    let (_tmp, a, b) = folder();
    let (window, ws) = open(cx, &a, &b);
    recent_texts(cx, window, &ws);
    send(cx, window, crate::actions::CancelPrompt);

    age(&a.join("report.txt"), 10);
    click(cx, window, "saved-search-0");
    let tool = search(cx, &ws);
    assert!(hits(cx, &tool).is_empty());
    assert_eq!(saved(cx, &ws)[0].modified, "7d");
}

#[gpui_kit::test]
fn a_saved_search_is_renamed_from_its_menu(cx: &mut TestAppContext) {
    let _serial = serial();
    show_every_section_and_button();
    let (_tmp, a, b) = folder();
    let (window, ws) = open(cx, &a, &b);
    recent_texts(cx, window, &ws);
    send(cx, window, crate::actions::CancelPrompt);

    right_click(cx, window, "saved-search-0");
    click(cx, window, "menu-Rename\u{2026}");
    assert_eq!(dialog_kind_of(cx, &ws), Some("rename-search"));
    assert_eq!(dialog_text(cx, &ws), "Recent texts");
    cx.update_window(window, |_, w, cx| {
        ws.update(cx, |ws, cx| ws.set_dialog_value("Fresh", w, cx))
    })
    .unwrap();
    click(cx, window, "dialog-Rename");
    assert_eq!(dialog_kind_of(cx, &ws), None);
    assert_eq!(saved(cx, &ws)[0].name, "Fresh");
    assert_eq!(on_disk()[0].name, "Fresh");
}

#[gpui_kit::test]
fn a_name_in_use_is_refused_and_a_missing_row_does_nothing(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = folder();
    let (window, ws) = open(cx, &a, &b);
    recent_texts(cx, window, &ws);
    click(cx, window, "save-search");
    cx.update_window(window, |_, w, cx| {
        ws.update(cx, |ws, cx| ws.set_dialog_value("recent TEXTS", w, cx))
    })
    .unwrap();
    click(cx, window, "dialog-Save");
    assert_eq!(dialog_kind_of(cx, &ws), Some("save-search"));
    assert_eq!(
        dialog_error(cx, &ws).as_deref(),
        Some("A saved search named \u{201c}recent TEXTS\u{201d} already exists.")
    );
    send(cx, window, crate::actions::CancelPrompt);
    assert_eq!(saved(cx, &ws).len(), 1);
    send(cx, window, crate::actions::CancelPrompt);

    for entry in ["menu-Remove", "menu-Rename\u{2026}", "menu-Edit\u{2026}"] {
        cx.update_window(window, |_, w, cx| {
            ws.update(cx, |ws, cx| {
                ws.open_search_menu(5, Default::default(), w, cx)
            })
        })
        .unwrap();
        click(cx, window, entry);
        assert_eq!(dialog_kind_of(cx, &ws), None);
        assert_eq!(cx.update(|cx| ws.read(cx).tool_kind()), None);
        assert_eq!(saved(cx, &ws).len(), 1);
    }
}

#[gpui_kit::test]
fn a_saved_search_is_removed_from_its_menu(cx: &mut TestAppContext) {
    let _serial = serial();
    show_every_section_and_button();
    let (_tmp, a, b) = folder();
    let (window, ws) = open(cx, &a, &b);
    recent_texts(cx, window, &ws);
    send(cx, window, crate::actions::CancelPrompt);

    right_click(cx, window, "saved-search-0");
    click(cx, window, "menu-Remove");
    assert!(saved(cx, &ws).is_empty());
    assert!(on_disk().is_empty());
}

#[gpui_kit::test]
fn edit_opens_the_panel_filled_in_without_running_it(cx: &mut TestAppContext) {
    let _serial = serial();
    show_every_section_and_button();
    let (_tmp, a, b) = folder();
    let (window, ws) = open(cx, &a, &b);
    recent_texts(cx, window, &ws);
    send(cx, window, crate::actions::CancelPrompt);

    right_click(cx, window, "saved-search-0");
    click(cx, window, "menu-Edit\u{2026}");
    let tool = search(cx, &ws);
    assert_eq!(typed(cx, &tool), ["txt", ">10 B", "7d"]);
    assert!(hits(cx, &tool).is_empty());
    assert_eq!(
        cx.update(|cx| tool.read(cx).status_text().map(str::to_owned)),
        None
    );
}

#[gpui_kit::test]
fn the_flags_and_the_content_text_are_kept(cx: &mut TestAppContext) {
    let _serial = serial();
    show_every_section_and_button();
    let (_tmp, a, b) = folder();
    std::fs::write(a.join("todo.txt"), "TODO later").unwrap();
    let (window, ws) = open(cx, &a, &b);
    send(cx, window, crate::actions::ShowSearch);
    let tool = search(cx, &ws);
    let content = cx.update(|cx| tool.read(cx).content_field());
    fill(cx, window, &content, "TODO");
    click(cx, window, "s-case");
    click(cx, window, "s-regex");
    click(cx, window, "s-hidden");
    click(cx, window, "save-search");
    click(cx, window, "dialog-Save");
    assert_eq!(saved(cx, &ws)[0].name, "TODO");
    assert!(saved(cx, &ws)[0].case && saved(cx, &ws)[0].regex && saved(cx, &ws)[0].hidden);
    send(cx, window, crate::actions::CancelPrompt);

    click(cx, window, "saved-search-0");
    let tool = search(cx, &ws);
    assert_eq!(cx.update(|cx| tool.read(cx).flags()), (true, true, true));
    assert_eq!(hits(cx, &tool), ["todo.txt"]);
}

#[gpui_kit::test]
fn an_empty_or_bad_search_is_not_saved(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = folder();
    let (window, ws) = open(cx, &a, &b);
    send(cx, window, crate::actions::ShowSearch);
    let tool = search(cx, &ws);
    click(cx, window, "save-search");
    assert_eq!(dialog_kind_of(cx, &ws), None);
    assert_eq!(
        cx.update(|cx| tool.read(cx).status_text().map(str::to_owned))
            .as_deref(),
        Some("Type a name, some text, a size or a date to search for.")
    );
    let size = cx.update(|cx| tool.read(cx).size_field());
    fill(cx, window, &size, ">10 XB");
    click(cx, window, "save-search");
    assert_eq!(dialog_kind_of(cx, &ws), None);
    assert!(saved(cx, &ws).is_empty());
}

#[gpui_kit::test]
fn the_searches_section_plus_opens_the_search_panel(cx: &mut TestAppContext) {
    let _serial = serial();
    show_every_section_and_button();
    let (_tmp, a, b) = folder();
    let (window, ws) = open(cx, &a, &b);
    click(cx, window, "searches-add");
    assert_eq!(
        cx.update(|cx| ws.read(cx).tool_kind()),
        Some(ToolKind::Search)
    );
}

#[gpui_kit::test]
fn a_rename_to_a_name_in_use_keeps_the_prompt_and_the_old_name(cx: &mut TestAppContext) {
    let _serial = serial();
    show_every_section_and_button();
    let (_tmp, a, b) = folder();
    let (window, ws) = open(cx, &a, &b);
    recent_texts(cx, window, &ws);
    click(cx, window, "save-search");
    click(cx, window, "dialog-Save");
    assert_eq!(saved(cx, &ws).len(), 2);
    send(cx, window, crate::actions::CancelPrompt);

    right_click(cx, window, "saved-search-1");
    click(cx, window, "menu-Rename\u{2026}");
    cx.update_window(window, |_, w, cx| {
        ws.update(cx, |ws, cx| ws.set_dialog_value("RECENT texts", w, cx))
    })
    .unwrap();
    click(cx, window, "dialog-Rename");
    assert_eq!(dialog_kind_of(cx, &ws), Some("rename-search"));
    assert_eq!(
        dialog_error(cx, &ws).as_deref(),
        Some("A saved search named \u{201c}RECENT texts\u{201d} already exists.")
    );
    assert_eq!(saved(cx, &ws)[1].name, "txt");
}
