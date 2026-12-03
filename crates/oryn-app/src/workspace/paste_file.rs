use std::collections::HashSet;
use std::io::Cursor;
use std::path::PathBuf;

use gpui_kit::*;
use oryn_core::batch::BatchKind;
use oryn_core::file_clipboard::{self, Effect};
use oryn_core::paste_file::{Pasted, write};
use oryn_core::undo::Change;

use super::Workspace;
use super::dialog::Dialog;
use crate::actions::*;

const NOTHING_TO_PASTE: &str = "Cut or copy something first.";
const ALREADY_MOVING: &str = "These files are already being moved.";
const NOTHING_TO_PASTE_AS_FILE: &str = "Copy some text or an image first.";
const UNREADABLE_IMAGE: &str = "Can't read the image on the clipboard.";

pub(super) fn paths_text(paths: &[PathBuf]) -> String {
    paths
        .iter()
        .map(|p| p.to_string_lossy().into_owned())
        .collect::<Vec<_>>()
        .join("\n")
}

fn files_of(item: &ClipboardItem) -> Option<Vec<PathBuf>> {
    item.entries().iter().find_map(|entry| match entry {
        ClipboardEntry::ExternalPaths(paths) => Some(paths.paths().to_vec()),
        _ => None,
    })
}

fn png_of(bytes: &[u8]) -> Option<Vec<u8>> {
    let decoded = image::load_from_memory(bytes).ok()?;
    let mut png = Vec::new();
    decoded
        .write_to(&mut Cursor::new(&mut png), image::ImageFormat::Png)
        .ok()?;
    Some(png)
}

fn content_of(item: &ClipboardItem) -> Option<Result<Pasted, &'static str>> {
    let text = item.entries().iter().find_map(|entry| match entry {
        ClipboardEntry::String(s) if !s.text().is_empty() => Some(s.text().clone()),
        _ => None,
    });
    if let Some(text) = text {
        return Some(Ok(Pasted::Text(text)));
    }
    item.entries().iter().find_map(|entry| match entry {
        ClipboardEntry::Image(image) => Some(
            png_of(&image.bytes)
                .map(|png| Pasted::Image { png })
                .ok_or(UNREADABLE_IMAGE),
        ),
        _ => None,
    })
}

pub(super) fn cut_holding(
    item: Option<&ClipboardItem>,
    sources: &[PathBuf],
) -> Option<Vec<PathBuf>> {
    let files = item.and_then(files_of)?;
    (file_clipboard::cut().as_ref() == Some(&files) && sources.iter().all(|s| files.contains(s)))
        .then_some(files)
}

fn left_of_cut(now: &[PathBuf], cut: &[PathBuf], moved: &HashSet<PathBuf>) -> Option<Vec<PathBuf>> {
    if !now.iter().all(|p| cut.contains(p)) {
        return None;
    }
    let mut rest = now.to_vec();
    rest.retain(|p| !moved.contains(p));
    if file_clipboard::all_gone(&rest) {
        rest.clear();
    }
    (rest != now).then_some(rest)
}

pub(super) fn has_content(item: Option<&ClipboardItem>) -> bool {
    item.is_some_and(|i| files_of(i).is_some() || content_of(i).is_some())
}

impl Workspace {
    pub(super) fn cut_list_holding(
        &self,
        sources: &[PathBuf],
        cx: &mut Context<Self>,
    ) -> Option<Vec<PathBuf>> {
        if let Some((BatchKind::Move, cut)) = &self.clipboard
            && sources.iter().all(|s| cut.contains(s))
        {
            return Some(cut.clone());
        }
        cut_holding(cx.read_from_clipboard().as_ref(), sources)
    }

    pub(super) fn forget_cut(
        &mut self,
        cut: &[PathBuf],
        moved: &HashSet<PathBuf>,
        cx: &mut Context<Self>,
    ) {
        let item = cx.read_from_clipboard();
        let shown = file_clipboard::cut()
            .filter(|files| item.as_ref().and_then(files_of).as_ref() == Some(files));
        if let Some((BatchKind::Move, own)) = &self.clipboard
            && let Some(rest) = left_of_cut(own, cut, moved)
        {
            let text = item.and_then(|i| i.text());
            if !rest.is_empty() && text == Some(paths_text(own)) {
                cx.write_to_clipboard(ClipboardItem::new_string(paths_text(&rest)));
            }
            self.clipboard = (!rest.is_empty()).then_some((BatchKind::Move, rest));
        }
        if let Some(rest) = shown.and_then(|files| left_of_cut(&files, cut, moved)) {
            if rest.is_empty() {
                file_clipboard::clear();
            }
            let _ = file_clipboard::publish(&rest, Effect::Move, &paths_text(&rest));
        }
    }

    pub(super) fn paste_items(
        &mut self,
        _: &PasteItems,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.archive_refused(cx) {
            return;
        }
        let item = cx.read_from_clipboard();
        let own = self.clipboard.clone().filter(|(_, sources)| {
            item.as_ref()
                .is_none_or(|i| i.text().as_deref() == Some(paths_text(sources).as_str()))
        });
        if let Some((kind, sources)) = own {
            return self.paste_present(kind, sources, window, cx);
        }
        if let Some(sources) = item.as_ref().and_then(files_of) {
            let kind = if file_clipboard::cut().as_ref() == Some(&sources) {
                BatchKind::Move
            } else {
                BatchKind::Copy
            };
            return self.paste_present(kind, sources, window, cx);
        }
        let content = item.as_ref().and_then(content_of);
        self.paste_content(content, NOTHING_TO_PASTE, window, cx);
    }

    fn paste_present(
        &mut self,
        kind: BatchKind,
        sources: Vec<PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if kind == BatchKind::Move && self.cut_moving(&sources) {
            return self.report(ALREADY_MOVING.into(), cx);
        }
        if kind == BatchKind::Move && file_clipboard::all_gone(&sources) {
            self.clipboard = None;
            return self.report(NOTHING_TO_PASTE.into(), cx);
        }
        self.paste_files(kind, sources, window, cx)
    }

    pub(super) fn paste_as_file(
        &mut self,
        _: &PasteAsFile,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let content = cx.read_from_clipboard().as_ref().and_then(content_of);
        self.paste_content(content, NOTHING_TO_PASTE_AS_FILE, window, cx);
    }

    fn paste_content(
        &mut self,
        content: Option<Result<Pasted, &'static str>>,
        empty: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.read_only(cx) {
            return;
        }
        let pasted = match content {
            Some(Ok(pasted)) => pasted,
            Some(Err(message)) => return self.report(message.into(), cx),
            None => return self.report(empty.into(), cx),
        };
        let dir = self.active_pane().read(cx).op_dir();
        match write(&dir, &pasted) {
            Ok(path) => {
                let name = path
                    .file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .into_owned();
                self.record(format!("Paste \"{name}\""), Change::created(&path, false));
                self.refresh_all(Some(&name), cx);
                self.open_dialog(
                    Dialog::Rename {
                        dir,
                        old: name.clone(),
                    },
                    &name,
                    window,
                    cx,
                );
                self.select_stem(&name, cx);
            }
            Err(e) => self.report(format!("Could not paste: {e}"), cx),
        }
    }
}
