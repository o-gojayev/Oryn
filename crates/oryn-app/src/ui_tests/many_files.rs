use super::*;
use oryn_core::ui::arrange::{SortField, natural_cmp};

fn sort(cx: &mut TestAppContext, ws: &Entity<Workspace>, field: SortField) {
    let pane = cx.update(|cx| ws.read(cx).pane_at(0));
    cx.update(|cx| pane.update(cx, |p, cx| p.sort_by(field, cx)));
    cx.run_until_parked();
}

fn names() -> Vec<String> {
    let mut names = Vec::new();
    for i in 0..400 {
        let stem = ["Photo", "photo", "\u{c4}rger", "\u{e4}pfel", "b", "B"][i % 6];
        let ext = ["JPG", "jpg", "txt", "Md", "tar.gz"][i % 5];
        names.push(format!("{stem}{} copy.{ext}", i / 3));
    }
    names
}

fn by_name(list: &mut [String]) {
    list.sort_by(|x, y| natural_cmp(x, y).then_with(|| x.cmp(y)));
}

#[gpui_kit::test]
fn many_files_sort_by_name_and_by_type_in_the_same_order_as_one_by_one(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    std::fs::remove_file(a.join("notes.txt")).unwrap();
    for name in &names() {
        std::fs::write(a.join(name), "x").unwrap();
    }
    let (_window, ws) = open(cx, &a, &b);
    let mut on_disk: Vec<String> = std::fs::read_dir(&a)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    by_name(&mut on_disk);
    assert!(on_disk.len() > 200);

    sort(cx, &ws, SortField::Ext);
    let ext = |n: &String| n.rsplit('.').next().unwrap().to_lowercase();
    let mut want = on_disk.clone();
    want.sort_by(|x, y| {
        ext(x)
            .cmp(&ext(y))
            .then_with(|| natural_cmp(x, y))
            .then_with(|| x.cmp(y))
    });
    assert_eq!(row_names(cx, &ws), want);

    sort(cx, &ws, SortField::Name);
    assert_eq!(row_names(cx, &ws), on_disk);
}

#[gpui_kit::test]
fn many_pictures_in_the_grid_each_get_a_thumbnail_in_the_cache(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    let pictures: Vec<PathBuf> = (0..24).map(|i| a.join(format!("p{i:02}.png"))).collect();
    for (i, path) in pictures.iter().enumerate() {
        solid_png(path, 300, 200, [i as u8 * 10, 0, 0]);
    }
    let cache = oryn_core::thumbs::Cache::new(
        oryn_core::thumbs::dir_under(data_dir()),
        oryn_core::thumbs::CAP_BYTES,
    );
    let (window, ws) = open(cx, &a, &b);
    send(cx, window, crate::actions::ViewGrid);
    for _ in 0..3 {
        frame(cx, window);
        cx.run_until_parked();
    }
    for (i, path) in pictures.iter().enumerate() {
        assert_eq!(thumb_pixel(cx, &ws, path), Some([i as u8 * 10, 0, 0, 255]));
        assert!(cache.path_of(&grid_thumb_key(cx, &ws, path)).exists());
    }
}
