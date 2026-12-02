use super::*;

fn names_in(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().to_string())
        .collect();
    names.sort();
    names
}

fn contents_of(dir: &Path) -> Vec<String> {
    let mut texts: Vec<String> = std::fs::read_dir(dir)
        .unwrap()
        .map(|e| std::fs::read_to_string(e.unwrap().path()).unwrap())
        .collect();
    texts.sort();
    texts
}

#[cfg(unix)]
#[gpui_kit::test]
fn a_file_copied_onto_itself_through_a_link_is_refused_and_kept(cx: &mut TestAppContext) {
    let _serial = serial();
    let (tmp, a, _b) = dirs();
    let alias = tmp.path().join("alias");
    std::os::unix::fs::symlink(&a, &alias).unwrap();
    let (window, ws) = open(cx, &a, &alias);
    cursor_to(cx, &ws, "notes.txt");
    send(cx, window, crate::actions::CopyToOther);
    dispatch_now(cx, window, crate::actions::ConfirmPrompt);
    cx.run_until_parked();
    click(cx, window, "dialog-Replace");
    cx.run_until_parked();

    assert_eq!(names_in(&a), ["notes.txt"]);
    assert_eq!(contents_of(&a), ["hello"]);
}
