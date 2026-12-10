use std::path::{Path, PathBuf};

use gpui_kit::*;
use oryn_core::batch::BatchKind;
use oryn_core::file_clipboard::{self, Effect};
use oryn_core::format::{fmt_size, row_date_text};
use oryn_core::plain_error::plain_error;
use oryn_core::services::remote::mount;
use oryn_core::shown::{SidebarSection, ToolbarButton, Visibility};
use oryn_core::tools::launch::{Os, editor_command};
use oryn_core::ui::arrange::SortField;

use super::Workspace;
use super::dialog::{Choice, Dialog};
use super::paste_file::paths_text;
use crate::actions::*;
use crate::tools::ToolKind;

pub(super) const SERVER_FOLDER_NO_CHANGES: &str =
    "This is a server folder. You can copy and move to and from it, but not change it here yet.";

const SAVE_FIRST: &str = "Copy the file to your computer first to open it in another app.";

impl Workspace {
    pub(super) fn shows_section(&self, section: SidebarSection) -> bool {
        self.settings.sidebar_sections.shows(section)
    }

    pub(super) fn shows_button(&self, button: ToolbarButton, active: bool) -> bool {
        active || self.settings.toolbar_buttons.shows(button)
    }

    pub(super) fn is_collapsed(&self, key: &str) -> bool {
        self.settings.collapsed.iter().any(|k| k == key)
    }

    pub(super) fn toggle_section(&mut self, key: &str, cx: &mut Context<Self>) {
        if self.is_collapsed(key) {
            self.settings.collapsed.retain(|k| k != key);
        } else {
            self.settings.collapsed.push(key.to_string());
        }
        self.settings.save();
        cx.notify();
    }

    pub(super) fn report(&mut self, text: String, cx: &mut Context<Self>) {
        self.active_pane()
            .clone()
            .update(cx, |p, cx| p.report(text, cx));
    }

    pub(super) fn read_only(&mut self, cx: &mut Context<Self>) -> bool {
        let (remote, archive) = {
            let pane = self.active_pane().read(cx);
            (pane.in_remote(), pane.in_archive())
        };
        let message = if remote {
            SERVER_FOLDER_NO_CHANGES
        } else if archive {
            "This is inside an archive, so it can't be changed. Extract it first."
        } else {
            return false;
        };
        self.report(message.into(), cx);
        true
    }

    pub(super) fn archive_refused(&mut self, cx: &mut Context<Self>) -> bool {
        let archive_only = {
            let pane = self.active_pane().read(cx);
            pane.in_archive() && !pane.in_remote()
        };
        if archive_only {
            self.report(
                "This is inside an archive, so it can't be changed. Extract it first.".into(),
                cx,
            );
        }
        archive_only
    }

    fn set_favorite(&mut self, path: PathBuf, on: bool, cx: &mut Context<Self>) {
        let name = oryn_core::favorites::Favorites::label(&path);
        let changed = if on {
            self.favorites.add(&path)
        } else {
            self.favorites.remove(&path)
        };
        if changed {
            self.favorites.save();
        }
        let text = match (on, changed) {
            (true, true) => format!("Added \u{201c}{name}\u{201d} to Favourites."),
            (true, false) => format!("\u{201c}{name}\u{201d} is already in Favourites."),
            (false, _) => format!("Removed \u{201c}{name}\u{201d} from Favourites."),
        };
        self.report(text, cx);
        cx.notify();
    }

    pub(super) fn add_current_favorite(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        if self.read_only(cx) {
            return;
        }
        let path = self.active_pane().read(cx).path.clone();
        self.set_favorite(path, true, cx);
    }

    pub(super) fn toggle_current_favorite(
        &mut self,
        _: &FavoriteThisFolder,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.read_only(cx) {
            return;
        }
        let path = self.active_pane().read(cx).path.clone();
        let on = !self.favorites.contains(&path);
        self.set_favorite(path, on, cx);
    }

    pub(super) fn add_favorite(&mut self, _: &AddFavorite, _: &mut Window, cx: &mut Context<Self>) {
        if self.read_only(cx) {
            return;
        }
        let pane = self.active_pane().read(cx);
        let target = match pane.cursor_entry() {
            Some((name, true)) => pane.op_dir().join(name),
            _ => pane.path.clone(),
        };
        let on = !self.favorites.contains(&target);
        self.set_favorite(target, on, cx);
    }

    pub(super) fn remove_favorite(&mut self, path: &Path, cx: &mut Context<Self>) {
        self.set_favorite(path.to_path_buf(), false, cx);
    }

    pub(super) fn add_bookmark(
        &mut self,
        _: &AddBookmark,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.read_only(cx) {
            return;
        }
        let pane = self.active_pane().read(cx);
        let dir = pane.op_dir();
        let item = pane.cursor_entry().map(|(name, _)| name);
        let prefill = oryn_core::bookmarks::suggest_name(&dir, item.as_deref());
        self.open_dialog(Dialog::AddBookmark { dir, item }, &prefill, window, cx);
    }

    pub(super) fn open_rename_bookmark(
        &mut self,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(name) = self.bookmarks.list.get(index).map(|b| b.name.clone()) else {
            return;
        };
        self.open_dialog(Dialog::RenameBookmark { index }, &name, window, cx);
    }

    pub(super) fn remove_bookmark(&mut self, index: usize, cx: &mut Context<Self>) {
        self.bookmarks.remove(index);
        self.bookmarks.save();
        cx.notify();
    }

    pub(super) fn rename_saved_search(
        &mut self,
        _: &RenameSavedSearch,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let picked = self.picked_search.take().and_then(|index| {
            let saved = self.saved_searches.list.get(index)?;
            Some((index, saved.name.clone()))
        });
        picked.into_iter().for_each(|(index, name)| {
            self.open_dialog(Dialog::RenameSearch { index }, &name, window, cx)
        });
    }

    pub(super) fn edit_saved_search(
        &mut self,
        _: &EditSavedSearch,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let picked = self.picked_search.take();
        picked
            .into_iter()
            .for_each(|index| self.open_saved_search(index, false, window, cx));
    }

    pub(super) fn remove_saved_search(
        &mut self,
        _: &RemoveSavedSearch,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let picked = self.picked_search.take();
        picked
            .into_iter()
            .for_each(|index| self.saved_searches.remove(index));
        self.saved_searches.save();
        cx.notify();
    }

    pub(super) fn open_bookmark_in_tab(
        &mut self,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let folder = self
            .bookmarks
            .list
            .get(index)
            .map(|b| b.target())
            .filter(|t| t.is_dir() && mount::parse(t).is_none());
        if let Some(dir) = folder {
            self.open_background_tab(dir, window, cx);
        }
    }

    pub(super) fn open_bookmark(
        &mut self,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(bookmark) = self.bookmarks.list.get(index).cloned() else {
            return;
        };
        if !bookmark.dir.is_dir() {
            self.report(
                format!("The folder for \u{201c}{}\u{201d} is gone.", bookmark.name),
                cx,
            );
            return;
        }
        let target = bookmark.target();
        if bookmark.item.is_some() && target.symlink_metadata().is_ok() {
            self.with_pane(window, cx, |p, cx| p.reveal(&target, cx));
        } else {
            self.go_to(bookmark.dir, window, cx);
        }
    }

    pub(super) fn remember_paths(&mut self, cx: &mut Context<Self>) {
        let keep = |p: &Path| (p.is_dir()).then(|| p.to_string_lossy().into_owned());
        let left = keep(&self.pane(0).read(cx).path);
        let right = keep(&self.pane(1).read(cx).path);
        let mut changed = false;
        if left.is_some() && left != self.settings.left {
            self.settings.left = left;
            changed = true;
        }
        if right.is_some() && right != self.settings.right {
            self.settings.right = right;
            changed = true;
        }
        if changed {
            self.settings.save();
        }
    }

    pub(super) fn click_tag(&mut self, label: &str, w: &mut Window, cx: &mut Context<Self>) {
        let pane = self.active_pane().read(cx);
        let marked = pane.has_marks() && !pane.in_archive();
        if marked {
            let targets = pane.targets();
            let mut tags = oryn_core::tools::tags::Tags::load();
            if !targets.iter().all(|t| tags.has(t, label)) {
                tags.toggle(&targets, label);
                tags.save();
                self.refresh_all(None, cx);
            }
        }
        self.open_tool_with(ToolKind::Tags, Some(label.to_string()), w, cx);
    }

    pub(super) fn clear_filter(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.search.update(cx, |s, cx| s.set_value("", window, cx));
        self.instant_changed(cx);
        let pane = self.active_pane().clone();
        pane.update(cx, |p, cx| p.set_filter("", cx));
        self.focus_pane(self.active, window, cx);
    }

    pub(super) fn go_to_path(&mut self, _: &GoToPath, window: &mut Window, cx: &mut Context<Self>) {
        let here = self.active_pane().read(cx).path.display().to_string();
        self.open_dialog(Dialog::GoTo, &here, window, cx);
    }

    pub(super) fn toggle_hidden(
        &mut self,
        _: &ToggleHidden,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let show = !self.settings.show_hidden;
        self.settings.show_hidden = show;
        for pane in self.tabs.iter().flatten().cloned().collect::<Vec<_>>() {
            pane.update(cx, |p, cx| {
                p.show_hidden = show;
                p.refresh(None, cx);
            });
        }
        self.settings.save();
        self.report(
            if show {
                "Showing hidden files."
            } else {
                "Hiding hidden files."
            }
            .into(),
            cx,
        );
    }

    pub(super) fn sort_active(&mut self, field: SortField, w: &mut Window, cx: &mut Context<Self>) {
        self.with_pane(w, cx, |p, cx| p.sort_by(field, cx));
    }

    pub(super) fn show_properties(
        &mut self,
        _: &ShowProperties,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let pane = self.active_pane().read(cx);
        let path = match pane.cursor_entry() {
            Some((name, _)) => pane.op_dir().join(name),
            None => pane.path.clone(),
        };
        let row = pane
            .rows
            .iter()
            .find(|r| Some(r.name.as_ref()) == path.file_name().and_then(|n| n.to_str()))
            .cloned();
        let virt = oryn_core::vfs::is_virtual(&path);
        let mut rows: Vec<(&'static str, String)> = vec![("Where", path.display().to_string())];
        let is_dir = if virt {
            row.as_ref().is_some_and(|r| r.is_dir)
        } else {
            path.is_dir()
        };
        rows.push((
            "Kind",
            if is_dir {
                "Folder".into()
            } else {
                match oryn_core::preview::extension(&path).as_str() {
                    "" => "File".into(),
                    ext => format!("{} file", ext.to_uppercase()),
                }
            },
        ));
        if let Some((target, exists)) = oryn_core::links::link_target(&path) {
            let shown = target.display().to_string();
            rows.push((
                "Link to",
                if exists {
                    shown
                } else {
                    format!("{shown} (missing)")
                },
            ));
        }
        if virt {
            if let Some(r) = &row {
                rows.push(("Size", fmt_size(r.size)));
                rows.push(("Modified", row_date_text(&r.mtime)));
            }
        } else {
            match oryn_core::services::fs_props::stat_props(&path) {
                Ok(props) => {
                    rows.push((
                        "Size",
                        if props.is_dir {
                            "Calculating\u{2026}".into()
                        } else {
                            format!("{} ({} bytes)", fmt_size(Some(props.size)), props.size)
                        },
                    ));
                    rows.push(("Modified", row_date_text(&props.mtime)));
                    if cfg!(unix) {
                        rows.push(("Permissions", props.mode_oct.clone()));
                    }
                }
                Err(e) => rows.push(("Error", plain_error(&e.to_string()))),
            }
            if is_dir {
                let target = path.clone();
                let task = cx.background_spawn({
                    let target = target.clone();
                    async move { oryn_core::services::fs_size::path_size(&target) }
                });
                self.info_task = Some(cx.spawn(async move |this, cx| {
                    let sum = task.await;
                    let _ = this.update(cx, |ws, cx| {
                        if let Some(Dialog::Info { path, rows, .. }) = &mut ws.dialog
                            && *path == target
                        {
                            for (k, v) in rows.iter_mut() {
                                if *k == "Size" {
                                    *v = format!(
                                        "{} in {} files and {} folders",
                                        fmt_size(Some(sum.bytes)),
                                        sum.files,
                                        sum.dirs
                                    );
                                }
                            }
                            cx.notify();
                        }
                    });
                }));
            }
        }
        let editable = super::permissions::editable(&path);
        self.open_dialog(
            Dialog::Info {
                path,
                rows,
                editable,
            },
            "",
            window,
            cx,
        );
    }

    pub(super) fn open_in_terminal(
        &mut self,
        _: &OpenInTerminal,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.read_only(cx) {
            return;
        }
        let pane = self.active_pane().read(cx);
        let dir = match pane.cursor_entry() {
            Some((name, true)) => pane.op_dir().join(name),
            _ => pane.op_dir(),
        };
        self.show_terminal_at(dir, window, cx);
    }

    pub(super) fn open_with(&mut self, _: &OpenWith, window: &mut Window, cx: &mut Context<Self>) {
        let (remote, archive, files) = {
            let pane = self.active_pane().read(cx);
            let files: Vec<PathBuf> = pane
                .targets()
                .into_iter()
                .filter(|p| pane.is_file_path(p))
                .collect();
            (pane.in_remote(), pane.in_archive(), files)
        };
        if archive && !remote {
            return self.report(
                "Extract the file first to open it in another app.".into(),
                cx,
            );
        }
        let Some(path) = files.into_iter().next() else {
            return;
        };
        let recent = self.settings.open_with.clone();
        let prefill = recent.first().cloned().unwrap_or_default();
        if !remote {
            self.open_dialog(Dialog::OpenWith { path, recent }, &prefill, window, cx);
            return;
        }
        let task = cx.background_spawn(async move { crate::pane::materialize(&path).ok() });
        cx.spawn_in(window, async move |this, cx| {
            let local = task.await;
            let _ = this.update_in(cx, |ws, window, cx| match local {
                Some(local) => ws.open_dialog(
                    Dialog::OpenWith {
                        path: local,
                        recent,
                    },
                    &prefill,
                    window,
                    cx,
                ),
                None => ws.report(SAVE_FIRST.into(), cx),
            });
        })
        .detach();
    }

    fn launch_editor(&self, file: &Path) -> Result<(), String> {
        editor_command(&self.settings.editor, file, Os::current())
            .and_then(|(program, args)| crate::opener::launch(&program, &args))
    }

    pub(super) fn open_in_editor(
        &mut self,
        _: &OpenInEditor,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (remote, archive, files) = {
            let pane = self.active_pane().read(cx);
            let files: Vec<PathBuf> = pane
                .targets()
                .into_iter()
                .filter(|p| pane.is_file_path(p))
                .take(20)
                .collect();
            (pane.in_remote(), pane.in_archive(), files)
        };
        if archive && !remote {
            return self.report(
                "Extract the file first to open it in another app.".into(),
                cx,
            );
        }
        if !remote {
            for file in files {
                if let Err(e) = self.launch_editor(&file) {
                    return self.report(e, cx);
                }
            }
            return;
        }
        cx.spawn(async move |this, cx| {
            for file in files {
                let source = file.clone();
                let local = cx
                    .background_spawn(async move { crate::pane::materialize(&source).ok() })
                    .await;
                let Some(local) = local else {
                    let _ = this.update(cx, |ws, cx| ws.report(SAVE_FIRST.into(), cx));
                    break;
                };
                let launched = this.update(cx, |ws, cx| match ws.launch_editor(&local) {
                    Ok(()) => true,
                    Err(e) => {
                        ws.report(e, cx);
                        false
                    }
                });
                if !matches!(launched, Ok(true)) {
                    break;
                }
            }
        })
        .detach();
    }

    pub(super) fn set_editor(
        &mut self,
        _: &SetEditor,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let editor = self.settings.editor.clone();
        self.open_dialog(Dialog::SetEditor, &editor, window, cx);
    }

    pub(super) fn swap_panes(
        &mut self,
        _: &SwapPanes,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.dual {
            return;
        }
        self.tabs.swap(0, 1);
        self.tab_ix.swap(0, 1);
        self.remember_paths(cx);
        self.focus_pane(self.active, window, cx);
    }

    fn stash(&mut self, kind: BatchKind, cx: &mut Context<Self>) {
        let targets = self.active_pane().read(cx).targets();
        if targets.is_empty() {
            return self.report("Select a file or folder first.".into(), cx);
        }
        if kind == BatchKind::Move && self.read_only(cx) {
            return;
        }
        let text = paths_text(&targets);
        cx.write_to_clipboard(ClipboardItem::new_string(text.clone()));
        let effect = if kind == BatchKind::Move {
            Effect::Move
        } else {
            Effect::Copy
        };
        let refused = file_clipboard::publish(&targets, effect, &text).err();
        let n = targets.len();
        let what = if n == 1 {
            "1 item".to_string()
        } else {
            format!("{n} items")
        };
        let done = format!(
            "{what} {} Paste with Ctrl+V.",
            if kind == BatchKind::Move {
                "cut."
            } else {
                "copied."
            }
        );
        self.report(refused.unwrap_or(done), cx);
        self.clipboard = Some((kind, targets));
    }

    pub(super) fn cut_items(&mut self, _: &CutItems, _: &mut Window, cx: &mut Context<Self>) {
        self.stash(BatchKind::Move, cx);
    }

    pub(super) fn copy_items(&mut self, _: &CopyItems, _: &mut Window, cx: &mut Context<Self>) {
        self.stash(BatchKind::Copy, cx);
    }

    pub(super) fn paste_files(
        &mut self,
        kind: BatchKind,
        sources: Vec<PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let dir = self.active_pane().read(cx).op_dir();
        let sources: Vec<PathBuf> = sources
            .into_iter()
            .filter(|p| p.parent() != Some(dir.as_path()) || kind == BatchKind::Copy)
            .collect();
        if sources.is_empty() {
            return;
        }
        let in_remote = self.active_pane().read(cx).in_remote();
        if in_remote && sources.iter().any(|p| p.parent() == Some(dir.as_path())) {
            return self.report(SERVER_FOLDER_NO_CHANGES.into(), cx);
        }
        if sources.iter().all(|p| p.parent() == Some(dir.as_path())) {
            return self.dispatch_duplicate(window, cx, sources);
        }
        let value = dir.to_string_lossy().into_owned();
        self.open_dialog(
            Dialog::Transfer {
                kind,
                sources,
                conflicts: None,
                verify: self.settings.verify_copies,
            },
            &value,
            window,
            cx,
        );
        self.choose(Choice::Confirm, window, cx);
    }

    fn dispatch_duplicate(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        sources: Vec<PathBuf>,
    ) {
        self.duplicate_paths(sources, cx);
        self.focus_pane(self.active, window, cx);
    }

    pub(super) fn reload_profiles(&mut self) {
        self.profiles = oryn_core::services::remote::profile::load_profiles().unwrap_or_default();
    }

    #[cfg(test)]
    pub fn favorite_paths(&self) -> Vec<PathBuf> {
        self.favorites.paths.clone()
    }

    #[cfg(test)]
    pub fn bookmark_list(&self) -> Vec<oryn_core::bookmarks::Bookmark> {
        self.bookmarks.list.clone()
    }

    #[cfg(test)]
    pub fn collapsed(&self) -> Vec<String> {
        self.settings.collapsed.clone()
    }

    #[cfg(test)]
    pub fn settings_view_for_test(&self) -> crate::pane::ViewMode {
        self.view
    }
    #[cfg(test)]
    pub fn view_mode(&self, cx: &gpui_kit::App) -> crate::pane::ViewMode {
        self.active_pane().read(cx).view
    }

    #[cfg(test)]
    pub fn dialog_kind(&self) -> Option<&'static str> {
        self.dialog.as_ref().map(|d| d.kind())
    }

    #[cfg(test)]
    pub fn dialog_title(&self) -> Option<String> {
        self.dialog.as_ref().map(|d| d.title())
    }

    #[cfg(test)]
    pub fn dialog_clashes(&self) -> Vec<oryn_core::clash::Clash> {
        match &self.dialog {
            Some(Dialog::Transfer {
                conflicts: Some(found),
                ..
            }) => found.clashes.clone(),
            _ => Vec::new(),
        }
    }

    #[cfg(test)]
    pub fn dialog_subtitle(&self) -> String {
        self.dialog
            .as_ref()
            .map(|d| d.subtitle())
            .unwrap_or_default()
    }

    #[cfg(test)]
    pub fn dialog_diff(&self) -> Option<Vec<String>> {
        match &self.dialog {
            Some(Dialog::Transfer {
                conflicts: Some(found),
                ..
            }) => found
                .diff
                .as_ref()
                .map(|lines| lines.iter().map(|l| l.text.clone()).collect()),
            _ => None,
        }
    }

    #[cfg(test)]
    pub fn dialog_error(&self) -> Option<String> {
        self.dialog_error.as_ref().map(|e| e.to_string())
    }

    #[cfg(test)]
    pub fn dialog_input_for_test(&self) -> Entity<gpui_kit::component::input::InputState> {
        self.dialog_input.clone()
    }

    #[cfg(test)]
    pub fn dialog_input_value(&self, cx: &App) -> String {
        self.dialog_input.read(cx).value().to_string()
    }

    #[cfg(test)]
    pub fn dialog_rows(&self) -> Vec<(String, String)> {
        match &self.dialog {
            Some(Dialog::Info { rows, .. }) => rows
                .iter()
                .map(|(k, v)| (k.to_string(), v.clone()))
                .collect(),
            _ => Vec::new(),
        }
    }

    #[cfg(test)]
    pub fn set_dialog_value(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.dialog_input
            .update(cx, |s, cx| s.set_value(text.to_string(), window, cx));
    }

    #[cfg(test)]
    pub fn quick_path(&self, cx: &App) -> Option<PathBuf> {
        let (view, _) = self.quick.as_ref()?;
        Some(view.read(cx).shown().to_path_buf())
    }

    #[cfg(test)]
    pub fn cipher_hint(&self) -> Option<&'static str> {
        match &self.dialog {
            Some(Dialog::ZipPassword { cipher, .. }) => Some(super::dialog::cipher_hint(*cipher)),
            _ => None,
        }
    }

    #[cfg(test)]
    pub fn set_dialog_repeat(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.dialog_repeat.update(cx, |s, cx| {
            s.set_value(text.to_string(), window, cx);
            s.focus(window, cx);
        });
    }

    #[cfg(test)]
    pub fn saved_search_list(&self) -> Vec<oryn_core::saved_searches::SavedSearch> {
        self.saved_searches.list.clone()
    }

    #[cfg(test)]
    pub fn tool_kind(&self) -> Option<ToolKind> {
        self.tool.as_ref().map(|t| t.kind())
    }

    #[cfg(test)]
    pub fn tool_view<T: 'static>(&self) -> Option<Entity<T>> {
        self.tool.as_ref()?.view::<T>()
    }

    #[cfg(test)]
    pub fn search_tool(&self) -> Option<Entity<crate::tools::search::SearchTool>> {
        self.tool_view()
    }

    #[cfg(test)]
    pub fn home_tool(&self) -> Option<Entity<crate::tools::home::HomeTool>> {
        self.tool_view()
    }

    #[cfg(test)]
    pub fn trash_tool(&self) -> Option<Entity<crate::tools::trash::TrashTool>> {
        self.tool_view()
    }

    #[cfg(test)]
    pub fn disk_tool(&self) -> Option<Entity<crate::tools::disk::DiskTool>> {
        self.tool_view()
    }

    #[cfg(test)]
    pub fn stats_tool(&self) -> Option<Entity<crate::tools::stats::StatsTool>> {
        self.tool.as_ref()?.stats()
    }

    #[cfg(test)]
    pub fn terminal_text(&self, cx: &gpui_kit::App) -> String {
        self.terminal
            .as_ref()
            .map(|t| t.read(cx).text())
            .unwrap_or_default()
    }

    #[cfg(test)]
    pub fn pane_at(&self, side: usize) -> Entity<crate::pane::FilePane> {
        self.pane(side).clone()
    }

    #[cfg(test)]
    pub fn tab_paths(&self, side: usize, cx: &gpui_kit::App) -> Vec<std::path::PathBuf> {
        self.tabs[side]
            .iter()
            .map(|p| p.read(cx).path.clone())
            .collect()
    }

    #[cfg(test)]
    pub fn tab_pins(&self, side: usize, cx: &gpui_kit::App) -> Vec<Option<std::path::PathBuf>> {
        self.tabs[side]
            .iter()
            .map(|p| p.read(cx).pinned.clone())
            .collect()
    }

    #[cfg(test)]
    pub fn tab_pane(&self, side: usize) -> Entity<crate::pane::FilePane> {
        self.pane(side).clone()
    }

    #[cfg(test)]
    pub fn tab_pane_at(&self, side: usize, ix: usize) -> Entity<crate::pane::FilePane> {
        self.tabs[side][ix].clone()
    }

    #[cfg(test)]
    pub fn tab_index(&self, side: usize) -> usize {
        self.tab_ix[side]
    }

    #[cfg(test)]
    pub fn menu_has(&self, label: &str) -> bool {
        self.has_menu_item(label)
    }
}

#[cfg(test)]
mod tests {
    use gpui_kit::AppContext;
    use gpui_kit::TestAppContext;

    use crate::ui_tests::{dirs, open, pane_notice, pane_path, serial};

    #[gpui_kit::test]
    fn a_missing_bookmark_row_does_nothing(cx: &mut TestAppContext) {
        let _serial = serial();
        let (_tmp, a, b) = dirs();
        let (window, ws) = open(cx, &a, &b);
        cx.update_window(window, |_, w, cx| {
            ws.update(cx, |ws, cx| ws.open_rename_bookmark(3, w, cx))
        })
        .unwrap();
        assert!(cx.update(|cx| ws.read(cx).open_overlays()).is_empty());
        cx.update_window(window, |_, w, cx| {
            ws.update(cx, |ws, cx| ws.open_bookmark(3, w, cx))
        })
        .unwrap();
        assert_eq!(pane_path(cx, &ws, 0), a);
        assert_eq!(pane_notice(cx, &ws), None);
    }
}
