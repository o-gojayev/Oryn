use super::*;
use crate::quick_view::{code_span_style, tok_color};
use crate::theme::{OrynTheme, black_alpha, contrast, hex, palette, white_alpha};
use gpui_kit::{Background, Hsla, Rgba, TestAppContext};
use oryn_core::preview::Tok;
use oryn_core::settings::ThemeChoice;
use std::io::Write;

fn go(cx: &mut TestAppContext, window: AnyWindowHandle, choice: ThemeChoice) {
    cx.update(|cx| {
        cx.global_mut::<OrynTheme>().choice = choice;
        cx.refresh_windows();
    });
    frame(cx, window);
}

fn u32_of(c: Hsla) -> u32 {
    let r: Rgba = c.into();
    let ch = |v: f32| (v * 255.0).round() as u32;
    (ch(r.r) << 16) | (ch(r.g) << 8) | ch(r.b)
}

fn drawn_on(
    cx: &mut TestAppContext,
    window: AnyWindowHandle,
    sel: &'static str,
) -> Vec<(Background, Hsla)> {
    let centre = bounds_of(cx, window, sel).center();
    cx.update_window(window, |_, w, cx| {
        w.render_frame(cx);
        let scale = w.scale_factor();
        let (x, y) = (centre.x.as_f32() * scale, centre.y.as_f32() * scale);
        w.painted_quads()
            .iter()
            .filter(|q| {
                let b = q.bounds;
                x >= b.origin.x.0
                    && x <= b.origin.x.0 + b.size.width.0
                    && y >= b.origin.y.0
                    && y <= b.origin.y.0 + b.size.height.0
            })
            .map(|q| (q.background, q.border_color))
            .collect()
    })
    .unwrap()
}

fn fill_on(cx: &mut TestAppContext, window: AnyWindowHandle, sel: &'static str, c: Hsla) -> bool {
    drawn_on(cx, window, sel)
        .iter()
        .any(|(bg, _)| *bg == Background::from(c))
}

fn border_on(cx: &mut TestAppContext, window: AnyWindowHandle, sel: &'static str, c: Hsla) -> bool {
    drawn_on(cx, window, sel)
        .iter()
        .any(|(_, border)| *border == c)
}

fn quick_file(
    cx: &mut TestAppContext,
    name: &str,
    body: &[u8],
) -> (
    tempfile::TempDir,
    AnyWindowHandle,
    Entity<Workspace>,
    Entity<crate::quick_view::QuickView>,
) {
    let tmp = tempfile::tempdir().unwrap();
    let a = tmp.path().join("a");
    std::fs::create_dir_all(&a).unwrap();
    std::fs::write(a.join(name), body).unwrap();
    let (window, ws) = open(cx, &a, tmp.path());
    cursor_to(cx, &ws, name);
    send(cx, window, crate::actions::QuickLook);
    let view = cx
        .update(|cx| ws.read(cx).quick_view())
        .expect("quick view");
    (tmp, window, ws, view)
}

fn current_palette(cx: &mut TestAppContext) -> crate::theme::Palette {
    cx.update(|cx| palette(cx))
}

fn shown(cx: &mut TestAppContext, window: AnyWindowHandle, sel: &'static str) -> bool {
    frame(cx, window);
    VisualTestContext::from_window(window, cx)
        .debug_bounds(sel)
        .is_some()
}

fn tall(cx: &mut TestAppContext, window: AnyWindowHandle) {
    VisualTestContext::from_window(window, cx).simulate_resize(size(px(1440.0), px(1800.0)));
}

#[gpui_kit::test]
fn light_code_colours_read_on_the_card_and_dark_code_keeps_its_colours(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, window, _ws, view) = quick_file(cx, "code.rs", b"fn main() {}\n");
    go(cx, window, ThemeChoice::Light);
    let p = current_palette(cx);
    assert!(cx.update(|cx| {
        view.read(cx)
            .text_lines()
            .unwrap()
            .iter()
            .any(|l| l.contains("fn main"))
    }));
    for tok in [
        Tok::Keyword,
        Tok::String,
        Tok::Number,
        Tok::Comment,
        Tok::Type,
        Tok::Punct,
    ] {
        let colour = tok_color(&p, tok).unwrap();
        for surface in [p.bg, p.card] {
            let ratio = contrast(u32_of(colour), u32_of(surface));
            assert!(ratio >= 4.5, "{tok:?} is {ratio:.2} on the light surface");
        }
    }
    go(cx, window, ThemeChoice::Dark);
    let dark = current_palette(cx);
    assert_eq!(tok_color(&dark, Tok::Keyword), Some(hex(0xff7ab2)));
    assert_eq!(tok_color(&dark, Tok::Punct), Some(hex(0xa9b1ba)));
}

#[gpui_kit::test]
fn an_open_code_preview_takes_the_new_colours_when_the_theme_changes(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, window, _ws, view) = quick_file(cx, "code.rs", b"fn main() {}\n");
    let keyword = |cx: &mut TestAppContext| {
        let p = current_palette(cx);
        let styles = cx.update(|cx| view.read(cx).line_styles(0, &p));
        (styles[0].1.color, tok_color(&p, Tok::Keyword))
    };
    go(cx, window, ThemeChoice::Light);
    let (shown, want) = keyword(cx);
    assert_eq!(shown, want);
    go(cx, window, ThemeChoice::Dark);
    let (shown, want) = keyword(cx);
    assert_eq!(shown, want);
    assert_eq!(shown, Some(hex(0xff7ab2)));
}

#[gpui_kit::test]
fn a_long_text_file_shows_its_note_with_a_light_rule_in_the_light_theme(cx: &mut TestAppContext) {
    let _serial = serial();
    let body = b"a line of plain text\n".repeat(150_000);
    let (_tmp, window, _ws, _view) = quick_file(cx, "long.txt", &body);
    go(cx, window, ThemeChoice::Light);
    assert!(border_on(cx, window, "qv-truncated", black_alpha(0.06)));
    go(cx, window, ThemeChoice::Dark);
    assert!(border_on(cx, window, "qv-truncated", white_alpha(0.06)));
}

#[gpui_kit::test]
fn markdown_code_rules_and_code_spans_are_drawn_for_the_light_theme(cx: &mut TestAppContext) {
    let _serial = serial();
    let body = b"# Title\n\n```\nlet x = 1;\n```\n\n---\n\nSome `inline` text.\n";
    let (_tmp, window, _ws, _view) = quick_file(cx, "note.md", body);
    go(cx, window, ThemeChoice::Light);
    assert!(border_on(cx, window, "md-code", black_alpha(0.06)));
    assert!(fill_on(cx, window, "md-rule", black_alpha(0.1)));
    let p = current_palette(cx);
    let span = code_span_style(&p);
    assert_eq!(span.background_color, Some(black_alpha(0.08)));
    let ratio = contrast(u32_of(span.color.unwrap()), u32_of(p.card));
    assert!(ratio >= 4.5, "code span is {ratio:.2} on the card");
}

fn xlsx_bytes() -> Vec<u8> {
    let mut zip = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    let files: [(&str, &str); 5] = [
        (
            "[Content_Types].xml",
            r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/><Override PartName="/xl/workbook.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml"/><Override PartName="/xl/worksheets/sheet1.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml"/></Types>"#,
        ),
        (
            "_rels/.rels",
            r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="xl/workbook.xml"/></Relationships>"#,
        ),
        (
            "xl/workbook.xml",
            r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><sheets><sheet name="Data" sheetId="1" r:id="rId1"/></sheets></workbook>"#,
        ),
        (
            "xl/_rels/workbook.xml.rels",
            r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet1.xml"/></Relationships>"#,
        ),
        (
            "xl/worksheets/sheet1.xml",
            r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheetData><row r="1"><c r="A1" t="inlineStr"><is><t>Name</t></is></c><c r="B1" t="inlineStr"><is><t>Size</t></is></c></row><row r="2"><c r="A2" t="inlineStr"><is><t>notes</t></is></c><c r="B2"><v>5</v></c></row></sheetData></worksheet>"#,
        ),
    ];
    for (name, text) in files {
        zip.start_file(name, zip::write::SimpleFileOptions::default())
            .unwrap();
        zip.write_all(text.as_bytes()).unwrap();
    }
    zip.finish().unwrap().into_inner()
}

#[gpui_kit::test]
fn spreadsheet_rows_and_cells_are_drawn_in_light_ink(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, window, _ws, view) = quick_file(cx, "book.xlsx", &xlsx_bytes());
    assert!(cx.update(|cx| view.read(cx).office().is_some()));
    go(cx, window, ThemeChoice::Light);
    assert!(fill_on(cx, window, "sheet-row-0", black_alpha(0.05)));
    assert!(border_on(cx, window, "sheet-cell-1-0", black_alpha(0.06)));
    go(cx, window, ThemeChoice::Dark);
    assert!(border_on(cx, window, "sheet-cell-1-0", white_alpha(0.06)));
}

#[gpui_kit::test]
fn a_hovered_compare_row_is_tinted_in_light_ink(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    let (window, _ws) = open(cx, &a, &b);
    tall(cx, window);
    send(cx, window, crate::actions::ShowCompare);
    cx.run_until_parked();
    go(cx, window, ThemeChoice::Light);
    let at = bounds_of(cx, window, "cmp-0").center();
    assert!(!fill_on(cx, window, "cmp-0", black_alpha(0.04)));
    VisualTestContext::from_window(window, cx).simulate_mouse_move(at, None, Modifiers::none());
    frame(cx, window);
    assert!(fill_on(cx, window, "cmp-0", black_alpha(0.04)));
}

#[gpui_kit::test]
fn a_duplicate_is_boxed_and_hovered_in_light_ink(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    let big = vec![b'x'; 2_000_000];
    std::fs::write(a.join("copy.txt"), &big).unwrap();
    std::fs::write(a.join("notes.txt"), &big).unwrap();
    let (window, _ws) = open(cx, &a, &b);
    tall(cx, window);
    send(cx, window, crate::actions::ShowDuplicates);
    cx.run_until_parked();
    click(cx, window, "dup-scan");
    bounds_of(cx, window, "dup-1");
    go(cx, window, ThemeChoice::Light);
    assert!(border_on(cx, window, "dup-box-1", black_alpha(0.3)));
    let at = bounds_of(cx, window, "dup-1").center();
    VisualTestContext::from_window(window, cx).simulate_mouse_move(at, None, Modifiers::none());
    frame(cx, window);
    assert!(fill_on(cx, window, "dup-1", black_alpha(0.04)));
}

#[gpui_kit::test]
fn a_duplicate_marked_for_deletion_has_a_danger_box(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    let big = vec![b'x'; 2_000_000];
    std::fs::write(a.join("copy.txt"), &big).unwrap();
    std::fs::write(a.join("notes.txt"), &big).unwrap();
    let (window, _ws) = open(cx, &a, &b);
    tall(cx, window);
    send(cx, window, crate::actions::ShowDuplicates);
    cx.run_until_parked();
    click(cx, window, "dup-scan");
    click(cx, window, "dup-1");
    assert!(fill_on(cx, window, "dup-box-1", hex(crate::theme::DANGER)));
    click(cx, window, "dup-1");
    assert!(!fill_on(cx, window, "dup-box-1", hex(crate::theme::DANGER)));
}

#[gpui_kit::test]
fn a_git_log_row_has_a_light_rule_and_its_hash_reads(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    repo_with_first_commit(&a);
    let (window, _ws) = open(cx, &a, &b);
    send(cx, window, crate::actions::ShowGit);
    cx.run_until_parked();
    click(cx, window, "git-history");
    bounds_of(cx, window, "git-log-0");
    go(cx, window, ThemeChoice::Light);
    assert!(border_on(cx, window, "git-log-0", black_alpha(0.05)));
    let p = current_palette(cx);
    let ratio = contrast(u32_of(p.accent_text), u32_of(p.bg));
    assert!(ratio >= 4.5, "hash is {ratio:.2} on the background");
}

#[gpui_kit::test]
fn a_matching_checksum_shows_its_verdict_in_the_light_theme(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    let (window, ws) = open(cx, &a, &b);
    cursor_to(cx, &ws, "notes.txt");
    send(cx, window, crate::actions::ShowChecksums);
    cx.run_until_parked();
    let tool = cx
        .update(|cx| {
            ws.read(cx)
                .tool_view::<crate::tools::checksum::ChecksumTool>()
        })
        .unwrap();
    frame(cx, window);
    let sum = cx
        .update(|cx| tool.read(cx).outcomes())
        .into_iter()
        .find_map(|(_, s)| s.and_then(Result::ok))
        .expect("checksum finished");
    go(cx, window, ThemeChoice::Light);
    assert!(!shown(cx, window, "checksum-verdict"));
    click(cx, window, "checksum-field");
    VisualTestContext::from_window(window, cx).simulate_input(&sum);
    frame(cx, window);
    assert!(shown(cx, window, "checksum-verdict"));
    let p = current_palette(cx);
    let ratio = contrast(u32_of(p.tone(0x34c759)), u32_of(p.card));
    assert!(ratio >= 4.5, "verdict is {ratio:.2} on the card");
}

#[gpui_kit::test]
fn a_jump_row_in_the_palette_is_tinted_in_light_ink(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    let (window, ws) = open(cx, &a, &b);
    send(cx, window, crate::actions::OpenPalette);
    frame(cx, window);
    go(cx, window, ThemeChoice::Light);
    set_palette_query(cx, window, &ws, &a.display().to_string());
    frame(cx, window);
    assert!(fill_on(cx, window, "palette-jump", black_alpha(0.08)));
}
