use std::path::PathBuf;

use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::scale::px;
use oryn_core::batch::BatchKind;
use oryn_core::copy_contents::{Format, Plan, plan as copy_plan};
use oryn_core::file_types::FileType;
use oryn_core::links::LinkState;
use oryn_core::path_format::{PathFormat, format_many};
use oryn_core::recent::{Reason, RecentKind};
use oryn_core::tools::launch::Os;

use super::Workspace;
use super::dialog::Unlocked;
use crate::actions::*;
use crate::icons::icon;
use crate::pane::{FilePane, PaneEvent, ViewMode};
use crate::theme::{Palette, black_alpha, with_alpha};
use oryn_core::ui::arrange::SortField;

pub struct Menu {
    position: Point<Pixels>,
    entries: Vec<Entry>,
    selected: Option<usize>,
    scroll: ScrollHandle,
    focus: FocusHandle,
    pub(super) more: bool,
    pub(super) drive: Option<PathBuf>,
    pub(super) search: Option<usize>,
    history: Option<bool>,
}

enum Entry {
    Item {
        icon: &'static str,
        label: &'static str,
        keys: &'static str,
        danger: bool,
        action: Box<dyn Action>,
    },
    Folder {
        name: String,
        parent: String,
        missing: bool,
    },
    Separator,
}

impl Entry {
    fn pickable(&self) -> bool {
        matches!(
            self,
            Entry::Item { .. } | Entry::Folder { missing: false, .. }
        )
    }
}

fn item(icon: &'static str, label: &'static str, keys: &'static str, action: impl Action) -> Entry {
    Entry::Item {
        icon,
        label,
        keys,
        danger: false,
        action: Box::new(action),
    }
}

fn danger(
    icon: &'static str,
    label: &'static str,
    keys: &'static str,
    action: impl Action,
) -> Entry {
    Entry::Item {
        icon,
        label,
        keys,
        danger: true,
        action: Box::new(action),
    }
}

enum Copied {
    Text { text: String, lines: usize },
    Image { image: Image, size: (u32, u32) },
    Notice(String),
}

fn prepare_copy(paths: &[PathBuf]) -> Copied {
    match copy_plan(paths) {
        Plan::Text { text, lines } => Copied::Text { text, lines },
        Plan::Image { path, format } => match read_image(&path, format) {
            Ok((image, size)) => Copied::Image { image, size },
            Err(e) => Copied::Notice(format!("Could not read the image: {e}")),
        },
        Plan::Refuse(message) => Copied::Notice(message),
    }
}

fn image_size(bytes: &[u8]) -> std::io::Result<(u32, u32)> {
    image::ImageReader::new(std::io::Cursor::new(bytes))
        .with_guessed_format()?
        .into_dimensions()
        .map_err(std::io::Error::other)
}

fn read_image(path: &std::path::Path, format: Format) -> std::io::Result<(Image, (u32, u32))> {
    let bytes = std::fs::read(path)?;
    let size = image_size(&bytes)?;
    let format = match format {
        Format::Png => ImageFormat::Png,
        Format::Jpeg => ImageFormat::Jpeg,
        Format::Gif => ImageFormat::Gif,
        Format::Webp => ImageFormat::Webp,
        Format::Bmp => ImageFormat::Bmp,
    };
    Ok((Image::from_bytes(format, bytes), size))
}

fn menu_keys(keys: &str, mac: bool) -> String {
    keys.replace("Shift+", ["Shift+", "\u{21e7}"][mac as usize])
}

fn shown_menu_keys(name: &str, keys: &str, cx: &App) -> String {
    menu_keys(
        &crate::keys::hint(name, keys.to_string(), cx),
        cfg!(target_os = "macos"),
    )
}

pub(super) struct MenuCtx {
    pub on_item: bool,
    pub on_dir: bool,
    pub folders: bool,
    pub on_link: bool,
    pub archive: bool,
    pub sealed: bool,
    pub inside_archive: bool,
    pub favorite: bool,
    pub can_paste: bool,
    pub can_paste_file: bool,
    pub first_part: bool,
    pub picture: bool,
}

fn entries(m: &MenuCtx) -> Vec<Entry> {
    let mut v = Vec::new();
    if m.on_item {
        v.push(item("folder-open", "Open", "Enter", OpenEntry));
        if m.folders {
            v.push(item("external-link", "Open in New Tab", "", OpenInNewTab));
        }
        if !m.on_dir && !m.inside_archive {
            v.push(item("app-window", "Open With\u{2026}", "", OpenWith));
            v.push(item("file-pen", "Open in Editor", "F4", OpenInEditor));
        }
        if !m.inside_archive {
            v.push(item("bookmark", "Add Bookmark\u{2026}", "", AddBookmark));
        }
        if m.on_dir && !m.inside_archive {
            v.push(if m.favorite {
                item("star-off", "Remove from Favourites", "", AddFavorite)
            } else {
                item("star", "Add to Favourites", "", AddFavorite)
            });
            v.push(item(
                "square-terminal",
                "Open in Terminal",
                "",
                OpenInTerminal,
            ));
            v.push(item(
                "folder-x",
                "Find Empty Folders\u{2026}",
                "",
                ShowEmptyFolders,
            ));
        }
        if !m.inside_archive {
            v.push(item("files", "Add to Shelf", "", AddToShelf));
        }
        v.push(Entry::Separator);
        if m.inside_archive {
            v.extend([
                item("copy", "Copy to Other Pane", "F5", CopyToOther),
                item("copy", "Copy", "", CopyItems),
                item("clipboard", "Copy Path", "", CopyPath),
                item("clipboard", "Copy Path As\u{2026}", "", CopyPathAs),
                Entry::Separator,
            ]);
        } else {
            v.extend([
                item("scissors", "Cut", "", CutItems),
                item("copy", "Copy", "", CopyItems),
            ]);
            if m.can_paste {
                v.push(item("clipboard-paste", "Paste", "", PasteItems));
            }
            if m.can_paste_file {
                v.push(item("file-down", "Paste as File", "", PasteAsFile));
            }
            v.extend([
                Entry::Separator,
                item("copy", "Copy to Other Pane", "F5", CopyToOther),
                item("folder-input", "Move to Other Pane", "F6", MoveToOther),
                item("copy-plus", "Duplicate", "Shift+F5", DuplicateItems),
                item("link", "Make Link", "", MakeLink),
                item("clock", "Set Modified Date", "", SetDate),
                item("pencil", "Rename", "F2", RenameItem),
                item("text-cursor-input", "Batch Rename\u{2026}", "", MultiRename),
                item(
                    "folder-input",
                    "New Folder with Selection",
                    GROUP_MENU_HINT,
                    NewFolderWithSelection,
                ),
                item("file-archive", "Compress to ZIP", "", CompressZip),
                item(
                    "file-lock",
                    "Compress with Password\u{2026}",
                    "",
                    CompressZipWithPassword,
                ),
                item("file-archive", "Compress As\u{2026}", "", CompressAs),
                item("file-lock", "Encrypt\u{2026}", "", EncryptFiles),
            ]);
            if m.sealed {
                v.push(item("file-key", "Decrypt\u{2026}", "", DecryptFiles));
            }
            if m.archive {
                v.push(item("package-open", "Extract Here", "", ExtractHere));
            }
            if !m.on_dir {
                v.push(item(
                    "scissors-line-dashed",
                    "Split File\u{2026}",
                    "",
                    SplitFile,
                ));
            }
            if m.first_part {
                v.push(item("combine", "Join Files", "", JoinFiles));
            }
            if m.picture {
                v.push(item(
                    "image",
                    "Resize and Convert Pictures\u{2026}",
                    "",
                    ConvertPictures,
                ));
            }
            v.extend([
                item("clipboard", "Copy Path", "", CopyPath),
                item("clipboard", "Copy Path As\u{2026}", "", CopyPathAs),
            ]);
            if !m.on_dir {
                v.push(item("clipboard", "Copy Contents", "", CopyContents));
            }
            v.extend([
                item("tag", "Tags\u{2026}", "", ShowTags),
                item("hash", "Checksums", "", ShowChecksums),
            ]);
            if m.on_link {
                v.push(item(
                    "corner-up-right",
                    "Show Link Target",
                    "",
                    ShowLinkTarget,
                ));
            }
            if !m.on_dir {
                v.push(item(
                    "file-clock",
                    "Git History\u{2026}",
                    "",
                    ShowFileHistory,
                ));
            }
            v.extend([
                item("info", "Properties", "Alt+Enter", ShowProperties),
                Entry::Separator,
                danger("trash", "Move to Trash", "F8", DeleteItems),
                danger(
                    "archive-x",
                    "Delete Permanently",
                    "Shift+Del",
                    DeletePermanently,
                ),
                Entry::Separator,
            ]);
        }
    }
    if !m.inside_archive {
        v.extend([
            item("folder-plus", "New Folder", "F7", NewFolder),
            item("file-plus", "New File", "Shift+F7", NewFile),
        ]);
        if m.can_paste && !m.on_item {
            v.push(item("clipboard-paste", "Paste", "", PasteItems));
        }
        if m.can_paste_file && !m.on_item {
            v.push(item("file-down", "Paste as File", "", PasteAsFile));
        }
        if !m.on_item {
            v.push(if m.favorite {
                item(
                    "star-off",
                    "Remove Folder from Favourites",
                    "",
                    FavoriteThisFolder,
                )
            } else {
                item("star", "Add Folder to Favourites", "", FavoriteThisFolder)
            });
            v.push(item(
                "square-terminal",
                "Open in Terminal",
                "",
                OpenInTerminal,
            ));
        }
    }
    v.extend([
        item(
            "list-checks",
            "Select by Mask\u{2026}",
            "Alt+S",
            SelectByMask,
        ),
        item("refresh-cw", "Refresh", "", RefreshPanes),
    ]);
    v
}

fn column_entries(dimensions: bool, length: bool) -> Vec<Entry> {
    let mark = |on: bool, icon: &'static str| if on { "check" } else { icon };
    vec![
        item(
            mark(dimensions, "image"),
            "Dimensions",
            "",
            ToggleDimensionsColumn,
        ),
        item(mark(length, "clock"), "Length", "", ToggleLengthColumn),
    ]
}

fn type_entries(picked: &[FileType]) -> Vec<Entry> {
    let mark = |on: bool, icon: &'static str| if on { "check" } else { icon };
    let on = |kind: FileType| picked.contains(&kind);
    vec![
        item(
            mark(picked.is_empty(), "files"),
            "All",
            "",
            ClearTypeFilters,
        ),
        Entry::Separator,
        item(
            mark(on(FileType::Folders), "folder"),
            "Folders",
            "",
            ToggleTypeFolders,
        ),
        item(
            mark(on(FileType::Images), "image"),
            "Images",
            "",
            ToggleTypeImages,
        ),
        item(
            mark(on(FileType::Videos), "play"),
            "Videos",
            "",
            ToggleTypeVideos,
        ),
        item(
            mark(on(FileType::Audio), "music"),
            "Audio",
            "",
            ToggleTypeAudio,
        ),
        item(
            mark(on(FileType::Documents), "file-text"),
            "Documents",
            "",
            ToggleTypeDocuments,
        ),
        item(
            mark(on(FileType::Archives), "file-archive"),
            "Archives",
            "",
            ToggleTypeArchives,
        ),
        item(
            mark(on(FileType::Code), "file-code"),
            "Code",
            "",
            ToggleTypeCode,
        ),
    ]
}

pub(super) struct MoreCtx {
    pub view: ViewMode,
    pub sort: SortField,
    pub hidden: bool,
    pub favorite: bool,
    pub flat: bool,
}

fn more_entries(m: &MoreCtx) -> Vec<Entry> {
    let mark = |on: bool, icon: &'static str| if on { "check" } else { icon };
    vec![
        item(
            mark(m.view == ViewMode::List, "files"),
            "List View",
            "",
            ViewList,
        ),
        item(
            mark(m.view == ViewMode::Grid, "files"),
            "Grid View",
            "",
            ViewGrid,
        ),
        item(
            mark(m.view == ViewMode::Columns, "files"),
            "Column View",
            "",
            ViewColumns,
        ),
        item(
            "chart-pie",
            "Calculate Folder Sizes",
            "",
            CalculateFolderSizes,
        ),
        item(mark(m.flat, "folder-tree"), "Flat View", "", ToggleFlatView),
        Entry::Separator,
        item(
            mark(m.sort == SortField::Name, "arrow-up-down"),
            "Sort by Name",
            "",
            SortByName,
        ),
        item(
            mark(m.sort == SortField::Date, "arrow-up-down"),
            "Sort by Date Modified",
            "",
            SortByDate,
        ),
        item(
            mark(m.sort == SortField::Size, "arrow-up-down"),
            "Sort by Size",
            "",
            SortBySize,
        ),
        item(
            mark(m.hidden, "eye-off"),
            "Show Hidden Files",
            "",
            ToggleHidden,
        ),
        Entry::Separator,
        item("folder-plus", "New Folder", "F7", NewFolder),
        item("file-plus", "New File", "Shift+F7", NewFile),
        if m.favorite {
            item(
                "star-off",
                "Remove Folder from Favourites",
                "",
                FavoriteThisFolder,
            )
        } else {
            item("star", "Add Folder to Favourites", "", FavoriteThisFolder)
        },
        item("square-terminal", "Open in Terminal", "", OpenInTerminal),
        item("info", "Properties", "", ShowProperties),
        item("clipboard", "Copy Path", "", CopyPath),
        item("clipboard", "Copy Path As\u{2026}", "", CopyPathAs),
        Entry::Separator,
        item("chart-pie", "Disk Space\u{2026}", "", ShowDiskSpace),
        item("files", "Find Duplicates\u{2026}", "", ShowDuplicates),
        item(
            "folder-x",
            "Find Empty Folders\u{2026}",
            "",
            ShowEmptyFolders,
        ),
        item("arrow-left-right", "Swap Panes", "Ctrl+U", SwapPanes),
        item("folder-open", "Go to Folder\u{2026}", "Ctrl+L", GoToPath),
    ]
}

impl Workspace {
    pub(super) fn on_pane_event(
        &mut self,
        pane: &Entity<FilePane>,
        event: &PaneEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let side = (0..2).find(|s| self.pane(*s) == pane);
        if let (Some(side), PaneEvent::Opened(path)) = (side, event)
            && self.mirrored.as_ref() == Some(&(side, path.clone()))
        {
            self.mirrored = None;
            return;
        }
        if let Some(side) = side {
            self.active = side;
        }
        match event {
            PaneEvent::Opened(path) => {
                self.forget_closed_archives(cx);
                self.remember_path(path, RecentKind::Folder, Reason::Opened);
                self.count_open(path.clone());
                self.visit_folder(path);
                if let Some(side) = side {
                    self.mirror(side, path, cx);
                }
            }
            PaneEvent::OpenedFile(path) => {
                self.remember_path(path, RecentKind::File, Reason::Opened)
            }
            PaneEvent::OpenTab(path) => self.open_background_tab(path.clone(), window, cx),
            PaneEvent::Locked(locked, path) => {
                let then = match locked.entry {
                    None => Unlocked::Browse(pane.clone(), path.clone()),
                    Some(_) => Unlocked::Open(pane.clone(), path.clone()),
                };
                self.ask_password(locked.clone(), then, window, cx);
            }
            PaneEvent::Sealed(path) => {
                let dir = path.parent().unwrap_or(path).to_path_buf();
                let then = super::seal::Unsealed::Open(pane.clone());
                self.ask_key(vec![path.clone()], dir, then, window, cx);
            }
            PaneEvent::Back => self.navigate_history(false, window, cx),
            PaneEvent::Forward => self.navigate_history(true, window, cx),
            PaneEvent::ContextMenu(position, on_item) => {
                let ctx = self.menu_ctx(pane, *on_item, cx);
                self.show_menu(*position, entries(&ctx), window, cx);
            }
            PaneEvent::SelectionMenu(position) => {
                let mut ctx = self.menu_ctx(pane, true, cx);
                (ctx.on_dir, ctx.on_link) = pane.read(cx).marked_mix();
                self.show_menu(*position, entries(&ctx), window, cx);
            }
            PaneEvent::HeaderMenu(position) => {
                let (dimensions, length) =
                    (self.settings.show_dimensions, self.settings.show_length);
                self.show_menu(*position, column_entries(dimensions, length), window, cx);
            }
            PaneEvent::Drop { paths, dir } => {
                self.drop_paths(paths.clone(), dir.clone(), window, cx)
            }
        }
    }

    pub(super) fn drop_paths(
        &mut self,
        paths: Vec<PathBuf>,
        dir: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let sources: Vec<_> = paths
            .iter()
            .filter(|p| p.parent() != Some(dir.as_path()) && **p != dir)
            .cloned()
            .collect();
        if sources.is_empty() {
            return;
        }
        let kind = if window.modifiers().shift {
            BatchKind::Move
        } else {
            BatchKind::Copy
        };
        let value = dir.to_string_lossy().into_owned();
        self.begin_transfer(kind, sources, value, true, window, cx);
    }

    fn menu_ctx(&self, pane: &Entity<FilePane>, on_item: bool, cx: &App) -> MenuCtx {
        let pasteable = super::paste_file::has_content(cx.read_from_clipboard().as_ref());
        let pane = pane.read(cx);
        let inside_archive = pane.in_archive();
        let cursor = pane.cursor_entry();
        let on_dir = on_item && cursor.as_ref().is_some_and(|(_, d)| *d);
        let first_part = on_item
            && !on_dir
            && cursor
                .as_ref()
                .is_some_and(|(n, _)| oryn_core::split_join::first_part(n.as_ref()).is_some());
        let picture = on_item
            && !on_dir
            && cursor.as_ref().is_some_and(|(n, _)| {
                oryn_core::picture_batch::is_picture(std::path::Path::new(n.as_str()))
            });
        let fav_target = if on_dir {
            cursor.map(|(n, _)| pane.op_dir().join(n))
        } else if on_item {
            None
        } else {
            Some(pane.path.clone())
        };
        MenuCtx {
            on_item,
            on_dir,
            folders: !pane.folder_targets().is_empty(),
            on_link: on_item && pane.cursor_link() != LinkState::None,
            archive: pane
                .targets()
                .iter()
                .any(|t| oryn_core::batch::is_archive(t)),
            sealed: pane
                .targets()
                .iter()
                .any(|t| oryn_core::services::age_lock::is_sealed(t)),
            inside_archive,
            favorite: fav_target.is_some_and(|p| self.favorites.contains(&p)),
            can_paste: self.clipboard.is_some() || pasteable,
            can_paste_file: pasteable,
            first_part,
            picture,
        }
    }

    fn show_menu(
        &mut self,
        position: Point<Pixels>,
        entries: Vec<Entry>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        self.menu = Some(Menu {
            position,
            entries,
            selected: None,
            scroll: ScrollHandle::new(),
            focus,
            more: false,
            drive: None,
            search: None,
            history: None,
        });
        cx.notify();
    }

    pub(super) fn open_drive_menu(
        &mut self,
        mount: PathBuf,
        position: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.show_menu(
            position,
            vec![item("eject", "Eject", "", EjectDrive)],
            window,
            cx,
        );
        self.menu
            .iter_mut()
            .for_each(|menu| menu.drive = Some(mount.clone()));
    }

    pub(super) fn open_tab_menu(
        &mut self,
        position: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let pinned = self.is_pinned(self.active, self.tab_ix[self.active], cx);
        let entries = vec![
            if pinned {
                item("pin-off", "Unpin Tab", "", UnpinTab)
            } else {
                item("pin", "Pin Tab", "", PinTab)
            },
            Entry::Separator,
            item("x", "Close Tab", "", CloseTab),
            item("x", "Close Other Tabs", "", CloseOtherTabs),
            item("x", "Close Tabs to the Right", "", CloseTabsToTheRight),
        ];
        self.show_menu(position, entries, window, cx);
    }

    pub(crate) fn open_search_menu(
        &mut self,
        index: usize,
        position: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let entries = vec![
            item("pencil", "Rename\u{2026}", "", RenameSavedSearch),
            item("search", "Edit\u{2026}", "", EditSavedSearch),
            danger("trash", "Remove", "", RemoveSavedSearch),
        ];
        self.show_menu(position, entries, window, cx);
        self.menu
            .iter_mut()
            .for_each(|menu| menu.search = Some(index));
    }

    pub(super) fn open_history_menu(
        &mut self,
        back: bool,
        position: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let list = self.history_list(back, cx);
        if list.rows.is_empty() {
            return;
        }
        let entries = list
            .rows
            .iter()
            .map(|row| Entry::Folder {
                name: row.name(),
                parent: row.parent(),
                missing: row.missing,
            })
            .collect();
        self.show_menu(position, entries, window, cx);
        self.menu
            .iter_mut()
            .for_each(|menu| menu.history = Some(back));
    }

    pub(super) fn open_more_menu(
        &mut self,
        position: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let pane = self.active_pane().read(cx);
        let ctx = MoreCtx {
            view: pane.view,
            sort: pane.order.field,
            hidden: self.settings.show_hidden,
            favorite: self.favorites.contains(&pane.path),
            flat: pane.is_flat(),
        };
        self.show_menu(position, more_entries(&ctx), window, cx);
        self.menu = self.menu.take().map(|m| Menu { more: true, ..m });
    }

    pub(super) fn open_type_menu(
        &mut self,
        position: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let picked = self.active_pane().read(cx).picked_types().to_vec();
        self.show_menu(position, type_entries(&picked), window, cx);
    }

    pub(super) fn open_context_menu(
        &mut self,
        _: &OpenContextMenu,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let pane = self.active_pane().clone();
        let on_item = pane.read(cx).cursor_entry().is_some();
        let b = window.bounds();
        let position = point(b.size.width / 2.0 - px(110.0), b.size.height / 3.0);
        self.on_pane_event(
            &pane,
            &PaneEvent::ContextMenu(position, on_item),
            window,
            cx,
        );
        if let Some(menu) = &mut self.menu {
            menu.selected = menu
                .entries
                .iter()
                .position(|e| matches!(e, Entry::Item { .. }));
        }
    }

    fn close_menu(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.menu = None;
        self.focus_pane(self.active, window, cx);
    }

    fn run_entry(&mut self, ix: usize, window: &mut Window, cx: &mut Context<Self>) {
        let action = match self.menu.as_ref().and_then(|m| m.entries.get(ix)) {
            Some(Entry::Item { action, .. }) => action.boxed_clone(),
            Some(Entry::Folder { missing: false, .. }) => {
                let back = self.menu.as_ref().and_then(|m| m.history).unwrap_or(true);
                self.close_menu(window, cx);
                self.go_history(back, ix + 1, window, cx);
                return;
            }
            _ => return,
        };
        let drive = self.menu.as_ref().and_then(|m| m.drive.clone());
        let search = self.menu.as_ref().and_then(|m| m.search);
        self.close_menu(window, cx);
        self.picked_drive = drive;
        self.picked_search = search;
        window.dispatch_action(action, cx);
    }

    fn step_menu(&mut self, delta: isize, cx: &mut Context<Self>) {
        let Some(menu) = &mut self.menu else {
            return;
        };
        let items: Vec<usize> = menu
            .entries
            .iter()
            .enumerate()
            .filter(|(_, e)| e.pickable())
            .map(|(i, _)| i)
            .collect();
        if items.is_empty() {
            return;
        }
        let pos = menu
            .selected
            .and_then(|s| items.iter().position(|i| *i == s));
        let next = match pos {
            None if delta > 0 => 0,
            None => items.len() - 1,
            Some(p) => (p as isize + delta).rem_euclid(items.len() as isize) as usize,
        };
        menu.selected = Some(items[next]);
        menu.scroll.scroll_to_item(items[next]);
        cx.notify();
    }

    pub(super) fn copy_path(&mut self, _: &CopyPath, _: &mut Window, cx: &mut Context<Self>) {
        self.copy_path_as(PathFormat::Full, cx);
    }

    pub(super) fn copy_path_as_name(
        &mut self,
        _: &CopyPathName,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.copy_path_as(PathFormat::Name, cx);
    }

    pub(super) fn copy_path_as_stem(
        &mut self,
        _: &CopyPathStem,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.copy_path_as(PathFormat::Stem, cx);
    }

    pub(super) fn copy_path_as_parent(
        &mut self,
        _: &CopyPathParent,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.copy_path_as(PathFormat::Parent, cx);
    }

    pub(super) fn copy_path_as_quoted(
        &mut self,
        _: &CopyPathQuoted,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.copy_path_as(PathFormat::Quoted, cx);
    }

    pub(super) fn copy_path_as_shell(
        &mut self,
        _: &CopyPathShell,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.copy_path_as(PathFormat::ShellEscaped, cx);
    }

    pub(super) fn copy_path_as_posix(
        &mut self,
        _: &CopyPathPosix,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.copy_path_as(PathFormat::Posix, cx);
    }

    pub(super) fn copy_path_as_windows(
        &mut self,
        _: &CopyPathWindows,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.copy_path_as(PathFormat::Windows, cx);
    }

    pub(super) fn copy_path_as_url(
        &mut self,
        _: &CopyPathUrl,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.copy_path_as(PathFormat::FileUrl, cx);
    }

    pub(super) fn copy_path_as_relative(
        &mut self,
        _: &CopyPathRelative,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.copy_path_as(PathFormat::RelativeToOther, cx);
    }

    pub(super) fn pick_path_format(
        &mut self,
        _: &CopyPathAs,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_picker_with("Copy Path:", window, cx);
    }

    fn copy_path_as(&mut self, fmt: PathFormat, cx: &mut Context<Self>) {
        let mut paths = self.active_pane().read(cx).targets();
        if paths.is_empty() {
            paths.push(self.active_pane().read(cx).path.clone());
        }
        let other = self.other_dir(cx);
        let text = format_many(&paths, fmt, Os::current(), Some(&other));
        cx.write_to_clipboard(ClipboardItem::new_string(text));
        let notice = match paths.len() {
            1 => "Copied 1 path".to_string(),
            n => format!("Copied {n} paths"),
        };
        self.active_pane()
            .clone()
            .update(cx, |p, cx| p.report(notice, cx));
    }

    pub(super) fn copy_contents(
        &mut self,
        _: &CopyContents,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let pane = self.active_pane().read(cx);
        if pane.in_archive() || pane.in_remote() {
            return self.report("Copy Contents works on files in local folders.".into(), cx);
        }
        let paths = pane.targets();
        let target = self.active_pane().clone();
        cx.spawn(async move |this, cx| {
            let outcome = cx
                .background_executor()
                .spawn(async move { prepare_copy(&paths) })
                .await;
            let _ = this.update(cx, |_, cx| {
                let notice = match outcome {
                    Copied::Text { text, lines } => {
                        cx.write_to_clipboard(ClipboardItem::new_string(text));
                        match lines {
                            1 => "Copied 1 line".to_string(),
                            n => format!("Copied {n} lines"),
                        }
                    }
                    Copied::Image {
                        image,
                        size: (w, h),
                    } => {
                        cx.write_to_clipboard(ClipboardItem::new_image(&image));
                        format!("Copied image {w}\u{d7}{h}")
                    }
                    Copied::Notice(message) => message,
                };
                target.update(cx, |p, cx| p.report(notice, cx));
            });
        })
        .detach();
    }

    #[cfg(test)]
    pub fn menu_folders(&self) -> Vec<(String, String, bool)> {
        self.menu
            .iter()
            .flat_map(|m| m.entries.iter())
            .filter_map(|e| match e {
                Entry::Folder {
                    name,
                    parent,
                    missing,
                } => Some((name.clone(), parent.clone(), *missing)),
                _ => None,
            })
            .collect()
    }

    #[cfg(test)]
    pub fn menu_item_keys(&self, cx: &App) -> Vec<(String, String)> {
        self.menu
            .iter()
            .flat_map(|m| m.entries.iter())
            .filter_map(|e| match e {
                Entry::Item {
                    label,
                    keys,
                    action,
                    ..
                } => Some((label.to_string(), shown_menu_keys(action.name(), keys, cx))),
                _ => None,
            })
            .collect()
    }

    #[cfg(test)]
    pub fn menu_selected(&self) -> Option<usize> {
        self.menu.as_ref()?.selected
    }

    #[cfg(test)]
    pub(super) fn has_menu_item(&self, label: &str) -> bool {
        self.menu.as_ref().is_some_and(|m| {
            m.entries
                .iter()
                .any(|e| matches!(e, Entry::Item { label: l, .. } if *l == label))
        })
    }

    pub(super) fn render_menu(
        &self,
        p: &Palette,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let menu = self.menu.as_ref()?;
        let rows = menu
            .entries
            .iter()
            .enumerate()
            .map(|(ix, entry)| match entry {
                Entry::Separator => div()
                    .h(px(1.0))
                    .my(px(4.0))
                    .mx(px(6.0))
                    .bg(p.ink(0.08))
                    .into_any_element(),
                Entry::Folder {
                    name,
                    parent,
                    missing,
                } => {
                    let selected = menu.selected == Some(ix);
                    let missing = *missing;
                    let id = if missing {
                        format!("history-missing-{ix}")
                    } else {
                        format!("history-row-{ix}")
                    };
                    div()
                        .id(("menu-item", ix))
                        .debug_selector(move || id.clone())
                        .role(Role::MenuItem)
                        .aria_label(name.clone())
                        .flex()
                        .items_center()
                        .gap(px(7.0))
                        .px(px(8.0))
                        .py(px(4.0))
                        .rounded(px(4.0))
                        .text_size(px(12.5))
                        .text_color(if selected { p.accent } else { p.text })
                        .when(missing, |d| d.opacity(0.4))
                        .when(!missing, |d| {
                            d.cursor_pointer()
                                .when(selected, |d| d.bg(p.ink(0.08)))
                                .hover(|s| s.bg(p.ink(0.08)))
                                .on_mouse_move(cx.listener(move |this, _, _, cx| {
                                    if let Some(m) = &mut this.menu
                                        && m.selected != Some(ix)
                                    {
                                        m.selected = Some(ix);
                                        cx.notify();
                                    }
                                }))
                                .on_click(
                                    cx.listener(move |this, _, w, cx| this.run_entry(ix, w, cx)),
                                )
                        })
                        .child(icon("folder", 13.0, p.text_muted))
                        .child(div().flex_none().child(name.clone()))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .text_size(px(11.0))
                                .text_color(p.text_muted)
                                .child(parent.clone()),
                        )
                        .into_any_element()
                }
                Entry::Item {
                    icon: name,
                    label,
                    keys,
                    danger,
                    action,
                } => {
                    let keys = shown_menu_keys(action.name(), keys, cx);
                    let selected = menu.selected == Some(ix);
                    let hot = if *danger {
                        p.tone(0xff6961)
                    } else {
                        p.accent_text
                    };
                    let base = if *danger { p.tone(0xff6961) } else { p.text };
                    div()
                        .id(("menu-item", ix))
                        .debug_selector(|| format!("menu-{label}"))
                        .role(Role::MenuItem)
                        .aria_label(*label)
                        .flex()
                        .items_center()
                        .gap(px(7.0))
                        .px(px(8.0))
                        .py(px(4.0))
                        .rounded(px(4.0))
                        .text_size(px(12.5))
                        .text_color(if selected { hot } else { base })
                        .cursor_pointer()
                        .when(selected, |d| d.bg(p.ink(0.08)))
                        .hover(move |s| s.bg(p.ink(0.08)).text_color(hot))
                        .on_mouse_move(cx.listener(move |this, _, _, cx| {
                            if let Some(m) = &mut this.menu
                                && m.selected != Some(ix)
                            {
                                m.selected = Some(ix);
                                cx.notify();
                            }
                        }))
                        .on_click(cx.listener(move |this, _, w, cx| this.run_entry(ix, w, cx)))
                        .child(icon(name, 13.0, if selected { hot } else { p.text_muted }))
                        .child(div().flex_1().truncate().child(*label))
                        .when(!keys.is_empty(), |d| {
                            d.child(
                                div()
                                    .pl(px(10.0))
                                    .text_size(px(11.0))
                                    .text_color(if selected { hot } else { p.text_muted })
                                    .child(keys),
                            )
                        })
                        .into_any_element()
                }
            });
        Some(
            div()
                .id("menu-overlay")
                .key_context("ContextMenu")
                .track_focus(&menu.focus)
                .on_action(cx.listener(|this, _: &CancelPrompt, w, cx| this.close_menu(w, cx)))
                .on_action(cx.listener(|this, _: &MoveUp, _, cx| this.step_menu(-1, cx)))
                .on_action(cx.listener(|this, _: &MoveDown, _, cx| this.step_menu(1, cx)))
                .on_action(cx.listener(|this, _: &ConfirmPrompt, w, cx| {
                    if let Some(ix) = this.menu.as_ref().and_then(|m| m.selected) {
                        this.run_entry(ix, w, cx);
                    }
                }))
                .occlude()
                .absolute()
                .inset_0()
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, _, w, cx| {
                        this.close_menu(w, cx);
                        w.prevent_default();
                    }),
                )
                .on_mouse_down(
                    MouseButton::Right,
                    cx.listener(|this, _, w, cx| {
                        this.close_menu(w, cx);
                        w.prevent_default();
                    }),
                )
                .child(deferred(
                    anchored()
                        .position(menu.position)
                        .snap_to_window_with_margin(px(8.0))
                        .child(
                            div()
                                .id("menu")
                                .debug_selector(|| "menu-box".into())
                                .role(Role::Menu)
                                .aria_label("Context menu")
                                .occlude()
                                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                                .min_w(px(230.0))
                                .max_w(px(290.0))
                                .max_h(window.viewport_size().height - px(16.0))
                                .track_scroll(&menu.scroll)
                                .overflow_y_scroll()
                                .p(px(4.0))
                                .flex()
                                .flex_col()
                                .rounded(px(10.0))
                                .bg(p.panel.opacity(0.97))
                                .border_1()
                                .border_color(with_alpha(p.accent, 0.15))
                                .shadow(vec![BoxShadow {
                                    color: black_alpha(0.5),
                                    offset: point(px(0.0), px(12.0)),
                                    blur_radius: px(36.0),
                                    spread_radius: px(0.0),
                                    inset: false,
                                }])
                                .children(rows),
                        ),
                ))
                .into_any_element(),
        )
    }
}

#[cfg(test)]
mod copy_image_tests {
    use super::{image_size, read_image};
    use oryn_core::copy_contents::Format;

    fn png(width: u32, height: u32) -> Vec<u8> {
        let mut out = Vec::new();
        image::RgbaImage::new(width, height)
            .write_to(&mut std::io::Cursor::new(&mut out), image::ImageFormat::Png)
            .unwrap();
        out
    }

    #[test]
    fn size_comes_from_the_bytes_in_memory() {
        assert_eq!(image_size(&png(3, 2)).unwrap(), (3, 2));
    }

    #[test]
    fn size_of_garbage_is_an_error() {
        assert!(image_size(&[1, 2, 3]).is_err());
    }

    #[test]
    fn read_image_reports_the_size_of_the_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.png");
        std::fs::write(&path, png(4, 5)).unwrap();
        let (_, size) = read_image(&path, Format::Png).unwrap();
        assert_eq!(size, (4, 5));
    }
}
