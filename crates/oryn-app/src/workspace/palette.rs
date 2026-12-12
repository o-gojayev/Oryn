use std::path::PathBuf;

use gpui_kit::base::FocusTrapElement as _;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::scale::px;
use oryn_core::recent::now_ms;
use oryn_core::ui::arrange::fuzzy_score;

use super::Workspace;
use super::dialog::virtual_dir;
use super::history_list::HistoryList;
use super::user_commands::{RUN_ICON, STOP_ICON, run_label, stop_label};
use crate::actions::*;
use crate::icons::icon;
use crate::theme::{Palette, black_alpha};

type Make = fn() -> Box<dyn Action>;

#[derive(Clone)]
enum Hit {
    Builtin(usize),
    Run(String),
    Stop(u64, String),
}

pub struct CommandPalette {
    input: Entity<InputState>,
    selected: usize,
    hits: Option<(String, Vec<Hit>)>,
    focus: FocusHandle,
    jump: Option<Vec<PathBuf>>,
    history: Option<HistoryList>,
}

const JUMP_ROWS: usize = 12;

pub const COMMANDS: &[(&str, &str, &str, Make)] = &[
    ("folder-open", "Open", "Enter", || Box::new(OpenEntry)),
    ("app-window", "Open With\u{2026}", "", || Box::new(OpenWith)),
    ("file-pen", "Open in Editor", "F4", || {
        Box::new(OpenInEditor)
    }),
    ("file-cog", "Set Editor\u{2026}", "", || Box::new(SetEditor)),
    ("copy", "Copy to Other Pane", "F5", || Box::new(CopyToOther)),
    ("folder-input", "Move to Other Pane", "F6", || {
        Box::new(MoveToOther)
    }),
    ("copy-plus", "Duplicate", "Shift+F5", || {
        Box::new(DuplicateItems)
    }),
    ("link", "Make Link", "", || Box::new(MakeLink)),
    ("corner-up-right", "Show Link Target", "", || {
        Box::new(ShowLinkTarget)
    }),
    ("clock", "Set Modified Date", "", || Box::new(SetDate)),
    ("pencil", "Rename", "F2", || Box::new(RenameItem)),
    ("text-cursor-input", "Batch Rename", "Ctrl+M", || {
        Box::new(MultiRename)
    }),
    ("folder-plus", "New Folder", "F7", || Box::new(NewFolder)),
    (
        "folder-input",
        "New Folder with Selection",
        GROUP_HINT,
        || Box::new(NewFolderWithSelection),
    ),
    ("file-plus", "New File", "Shift+F7", || Box::new(NewFile)),
    ("trash", "Move to Trash", "F8", || Box::new(DeleteItems)),
    ("archive-x", "Delete Permanently", "Shift+Del", || {
        Box::new(DeletePermanently)
    }),
    ("file-archive", "Compress to ZIP", "", || {
        Box::new(CompressZip)
    }),
    ("file-lock", "Compress with Password\u{2026}", "", || {
        Box::new(CompressZipWithPassword)
    }),
    ("file-archive", "Compress As\u{2026}", "", || {
        Box::new(CompressAs)
    }),
    ("file-lock", "Encrypt\u{2026}", "", || {
        Box::new(EncryptFiles)
    }),
    ("file-key", "Decrypt\u{2026}", "", || Box::new(DecryptFiles)),
    ("package-open", "Extract Here", "", || Box::new(ExtractHere)),
    ("scissors-line-dashed", "Split File", "", || {
        Box::new(SplitFile)
    }),
    ("combine", "Join Files", "", || Box::new(JoinFiles)),
    ("image", "Resize and Convert Pictures", "", || {
        Box::new(ConvertPictures)
    }),
    ("clipboard", "Copy Path", "", || Box::new(CopyPath)),
    ("clipboard", "Copy Contents", "", || Box::new(CopyContents)),
    ("clipboard", "Copy Path: Name", "", || {
        Box::new(CopyPathName)
    }),
    ("clipboard", "Copy Path: Name Without Extension", "", || {
        Box::new(CopyPathStem)
    }),
    ("clipboard", "Copy Path: Parent Folder", "", || {
        Box::new(CopyPathParent)
    }),
    ("clipboard", "Copy Path: Quoted Path", "", || {
        Box::new(CopyPathQuoted)
    }),
    ("clipboard", "Copy Path: Shell-Escaped Path", "", || {
        Box::new(CopyPathShell)
    }),
    ("clipboard", "Copy Path: POSIX Path", "", || {
        Box::new(CopyPathPosix)
    }),
    ("clipboard", "Copy Path: Windows Path", "", || {
        Box::new(CopyPathWindows)
    }),
    ("clipboard", "Copy Path: File URL", "", || {
        Box::new(CopyPathUrl)
    }),
    (
        "clipboard",
        "Copy Path: Path Relative to the Other Pane",
        "",
        || Box::new(CopyPathRelative),
    ),
    ("refresh-cw", "Refresh", "Ctrl+R", || Box::new(RefreshPanes)),
    ("undo-2", "Undo", "Ctrl+Z", || Box::new(Undo)),
    ("redo-2", "Redo", "Ctrl+Shift+Z", || Box::new(Redo)),
    ("list-checks", "Select by Mask", "Alt+S", || {
        Box::new(SelectByMask)
    }),
    ("list-checks", "Deselect by Mask", "Alt+D", || {
        Box::new(DeselectByMask)
    }),
    ("list-checks", "Invert Selection", "Alt+I", || {
        Box::new(InvertSelection)
    }),
    ("list-checks", "Deselect All", "Alt+A", || {
        Box::new(ClearSelection)
    }),
    ("list-checks", "Select by Extension", "Alt+E", || {
        Box::new(SelectByExtension)
    }),
    ("files", "List View", "Ctrl+1", || Box::new(ViewList)),
    ("files", "Grid View", "Ctrl+2", || Box::new(ViewGrid)),
    ("files", "Column View", "Ctrl+3", || Box::new(ViewColumns)),
    ("chart-pie", "Calculate Folder Sizes", "", || {
        Box::new(CalculateFolderSizes)
    }),
    ("folder-tree", "Flat View", "", || Box::new(ToggleFlatView)),
    ("refresh-cw", "Reset View for This Folder", "", || {
        Box::new(ResetFolderView)
    }),
    ("folder-plus", "New Tab", "Ctrl+T", || Box::new(NewTab)),
    ("external-link", "Open in New Tab", "", || {
        Box::new(OpenInNewTab)
    }),
    ("x", "Close Tab", "Ctrl+W", || Box::new(CloseTab)),
    ("x", "Close Other Tabs", "", || Box::new(CloseOtherTabs)),
    ("x", "Close Tabs to the Right", "", || {
        Box::new(CloseTabsToTheRight)
    }),
    ("pin", "Pin Tab", "", || Box::new(PinTab)),
    ("pin-off", "Unpin Tab", "", || Box::new(UnpinTab)),
    ("folder-open", "Back to Pinned Folder", "", || {
        Box::new(BackToPinnedFolder)
    }),
    ("rotate-ccw", "Reopen Closed Tab", "Ctrl+Shift+T", || {
        Box::new(ReopenClosedTab)
    }),
    ("files", "Dual or Single Pane", "Ctrl+\\", || {
        Box::new(TogglePanes)
    }),
    ("folder-sync", "Sync Browsing", "", || {
        Box::new(ToggleSyncBrowsing)
    }),
    ("files", "Show or Hide Sidebar", "Ctrl+B", || {
        Box::new(ToggleSidebar)
    }),
    ("plus", "Larger Interface", "Ctrl+=", || Box::new(ScaleUp)),
    ("minus", "Smaller Interface", "Ctrl+-", || {
        Box::new(ScaleDown)
    }),
    ("rotate-ccw", "Reset Interface Size", "Ctrl+0", || {
        Box::new(ScaleReset)
    }),
    ("plus", "Larger Grid Icons", "Ctrl+Alt+=", || {
        Box::new(ZoomIn)
    }),
    ("minus", "Smaller Grid Icons", "Ctrl+Alt+-", || {
        Box::new(ZoomOut)
    }),
    ("terminal", "Toggle Terminal", "Ctrl+`", || {
        Box::new(ToggleTerminal)
    }),
    ("files", "Show or Hide Shelf", "Ctrl+Shift+E", || {
        Box::new(ToggleShelf)
    }),
    ("files", "Add to Shelf", "", || Box::new(AddToShelf)),
    ("eject", "Eject Drive", "", || Box::new(EjectDrive)),
    ("copy", "Copy Shelf Here", "", || Box::new(CopyShelfHere)),
    ("folder-input", "Move Shelf Here", "", || {
        Box::new(MoveShelfHere)
    }),
    ("search", "Filter Files", "Ctrl+F", || Box::new(FocusSearch)),
    ("search", "Search Files", "Ctrl+Shift+F", || {
        Box::new(ShowSearch)
    }),
    (
        "replace",
        "Find and Replace in Files",
        "Ctrl+Shift+H",
        || Box::new(ShowReplace),
    ),
    ("git-branch", "Git", "Ctrl+Shift+G", || Box::new(ShowGit)),
    ("file-clock", "File History", "Ctrl+Shift+L", || {
        Box::new(ShowFileHistory)
    }),
    (
        "git-compare",
        "Compare and Sync Folders",
        "Ctrl+Shift+D",
        || Box::new(ShowCompare),
    ),
    ("files", "Find Duplicates", "Ctrl+Shift+U", || {
        Box::new(ShowDuplicates)
    }),
    ("folder-x", "Find Empty Folders", "", || {
        Box::new(ShowEmptyFolders)
    }),
    ("hash", "Checksums", "Ctrl+Shift+K", || {
        Box::new(ShowChecksums)
    }),
    ("chart-pie", "Disk Space", "Ctrl+Shift+S", || {
        Box::new(ShowDiskSpace)
    }),
    ("activity", "System Stats", "Ctrl+Shift+Y", || {
        Box::new(ShowStats)
    }),
    ("house", "Home", "", || Box::new(ShowHome)),
    ("trash", "Open Trash", "", || Box::new(ShowTrash)),
    ("tag", "Tags", "", || Box::new(ShowTags)),
    ("server", "SFTP", "Ctrl+Shift+R", || Box::new(ShowSftp)),
    ("settings", "Settings", "Ctrl+,", || Box::new(OpenSettings)),
    ("palette", "Next Accent Colour", "", || Box::new(CycleTray)),
    ("star", "Add to Favourites", "Ctrl+D", || {
        Box::new(AddFavorite)
    }),
    ("bookmark", "Add Bookmark\u{2026}", "Ctrl+Shift+B", || {
        Box::new(AddBookmark)
    }),
    ("eye-off", "Show or Hide Hidden Files", "Ctrl+H", || {
        Box::new(ToggleHidden)
    }),
    ("arrow-up-down", "Sort by Name", "", || Box::new(SortByName)),
    ("arrow-up-down", "Sort by Date Modified", "", || {
        Box::new(SortByDate)
    }),
    ("arrow-up-down", "Sort by Size", "", || Box::new(SortBySize)),
    ("info", "Properties", "Alt+Enter", || {
        Box::new(ShowProperties)
    }),
    ("square-terminal", "Open in Terminal", "", || {
        Box::new(OpenInTerminal)
    }),
    ("arrow-left-right", "Swap Panes", "Ctrl+U", || {
        Box::new(SwapPanes)
    }),
    ("scissors", "Cut", "Ctrl+X", || Box::new(CutItems)),
    ("copy", "Copy", "Ctrl+C", || Box::new(CopyItems)),
    ("clipboard-paste", "Paste", "Ctrl+V", || {
        Box::new(PasteItems)
    }),
    ("file-down", "Paste as File", "", || Box::new(PasteAsFile)),
    ("folder-open", "Go to Folder", "Ctrl+L", || {
        Box::new(GoToPath)
    }),
    ("folder-clock", "Jump to Folder", "Ctrl+J", || {
        Box::new(JumpToFolder)
    }),
    ("arrow-left", "Go Back To\u{2026}", "", || {
        Box::new(GoBackTo)
    }),
    ("arrow-right", "Go Forward To\u{2026}", "", || {
        Box::new(GoForwardTo)
    }),
    ("trash", "Clear Folder History", "", || {
        Box::new(ClearFolderHistory)
    }),
];

pub(super) fn expand(raw: &str) -> Option<PathBuf> {
    let raw = raw.trim();
    if let Some(rest) = raw
        .strip_prefix('~')
        .filter(|rest| rest.is_empty() || rest.starts_with(['/', '\\']))
    {
        let home = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE"))?;
        return Some(PathBuf::from(home).join(rest.trim_start_matches(['/', '\\'])));
    }
    let p = PathBuf::from(raw);
    p.is_absolute().then_some(p)
}

impl Workspace {
    pub(super) fn open_palette(
        &mut self,
        _: &OpenPalette,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_picker(false, None, window, cx);
    }

    pub(super) fn open_jump(
        &mut self,
        _: &JumpToFolder,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_picker(true, None, window, cx);
    }

    pub(super) fn clear_folder_history(
        &mut self,
        _: &ClearFolderHistory,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.frecency.clear();
        self.frecency.save();
        self.report("Folder history cleared.".into(), cx);
    }

    pub(super) fn open_picker_with(
        &mut self,
        query: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_picker(false, None, window, cx);
        let input = self
            .palette
            .as_ref()
            .expect("the picker just opened")
            .input
            .clone();
        input.update(cx, |s, cx| s.set_value(query.to_string(), window, cx));
    }

    pub(super) fn open_history_picker(
        &mut self,
        back: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let list = self.history_list(back, cx);
        self.open_picker(false, Some(list), window, cx);
    }

    fn open_picker(
        &mut self,
        jump: bool,
        history: Option<HistoryList>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let hint = if history.is_some() {
            "Pick a folder with Up, Down and Enter"
        } else if jump {
            "Type part of a folder name"
        } else {
            "Type a command, or a path to jump to"
        };
        let input = cx.new(|cx| InputState::new(window, cx).placeholder(hint));
        cx.subscribe_in(
            &input,
            window,
            |this, _, ev: &InputEvent, window, cx| match ev {
                InputEvent::Change => {
                    if let Some(p) = &mut this.palette {
                        p.selected = 0;
                    }
                    this.refresh_jump(cx);
                    this.refresh_hits(cx);
                    cx.notify();
                }
                InputEvent::PressEnter { .. } => this.run_palette(window, cx),
                _ => {}
            },
        )
        .detach();
        let first = input.clone();
        cx.defer_in(window, move |_, window, cx| {
            first.update(cx, |s, cx| s.focus(window, cx));
        });
        self.palette = Some(CommandPalette {
            input,
            selected: 0,
            hits: None,
            focus: cx.focus_handle(),
            jump: jump.then(Vec::new),
            history,
        });
        self.refresh_jump(cx);
        self.refresh_hits(cx);
        cx.notify();
    }

    fn refresh_jump(&mut self, cx: &App) {
        let Some(p) = &mut self.palette else {
            return;
        };
        if p.jump.is_some() {
            let text = p.input.read(cx).value().to_string();
            let hits = self.frecency.query(&text, now_ms(), JUMP_ROWS);
            p.selected = p.selected.min(hits.len().saturating_sub(1));
            p.jump = Some(hits);
        }
    }

    fn remove_jump(&mut self, path: &std::path::Path, cx: &mut Context<Self>) {
        self.frecency.remove(path);
        self.frecency.save();
        self.refresh_jump(cx);
        cx.notify();
    }

    fn refresh_hits(&mut self, cx: &App) {
        let hits = self.matches(cx);
        if let Some(p) = &mut self.palette {
            p.hits = Some((p.input.read(cx).value().to_string(), hits));
        }
    }

    fn matches(&self, cx: &App) -> Vec<Hit> {
        let Some(p) = &self.palette else {
            return Vec::new();
        };
        let query = p.input.read(cx).value().to_string();
        if let Some((built, hits)) = &p.hits
            && *built == query
        {
            return hits.clone();
        }
        let all: Vec<(Hit, String)> = (0..COMMANDS.len())
            .map(|i| (Hit::Builtin(i), COMMANDS[i].1.to_string()))
            .chain(
                self.commands
                    .list
                    .iter()
                    .map(|c| (Hit::Run(c.name.clone()), run_label(&c.name))),
            )
            .chain(
                self.running_rows()
                    .into_iter()
                    .map(|(id, name)| (Hit::Stop(id, name.clone()), stop_label(&name))),
            )
            .collect();
        let mut scored: Vec<(i64, usize)> = all
            .iter()
            .enumerate()
            .map(|(i, (_, label))| (fuzzy_score(label, &query), i))
            .filter(|(s, _)| query.is_empty() || *s > 0)
            .collect();
        scored.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
        scored.into_iter().map(|(_, i)| all[i].0.clone()).collect()
    }

    fn close_palette(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.palette = None;
        self.focus_pane(self.active, window, cx);
    }

    #[cfg(test)]
    pub fn jump_list(&self) -> Option<Vec<PathBuf>> {
        self.palette.as_ref()?.jump.clone()
    }

    #[cfg(test)]
    pub fn history_picker(&self) -> Option<Vec<(PathBuf, bool)>> {
        let list = self.palette.as_ref()?.history.as_ref()?;
        Some(
            list.rows
                .iter()
                .map(|r| (r.path.clone(), r.missing))
                .collect(),
        )
    }

    #[cfg(test)]
    pub fn goto_list(&self) -> Vec<PathBuf> {
        self.goto.clone()
    }

    fn palette_row(&self, hit: &Hit, cx: &App) -> (&'static str, String, String, bool) {
        match hit {
            Hit::Builtin(ix) => {
                let (icon, label, ..) = COMMANDS[*ix];
                (icon, label.to_string(), command_keys(*ix, cx), false)
            }
            Hit::Run(name) => {
                let keys = crate::keys::hint(&crate::keys::run_key(name), String::new(), cx);
                let blocked = self.command_blocked(cx);
                (
                    RUN_ICON,
                    run_label(name),
                    blocked.map_or(keys, String::from),
                    blocked.is_some(),
                )
            }
            Hit::Stop(_, name) => (STOP_ICON, stop_label(name), String::new(), false),
        }
    }

    #[cfg(test)]
    pub fn palette_matches(&self, cx: &App) -> Vec<String> {
        self.matches(cx)
            .iter()
            .map(|hit| self.palette_row(hit, cx).1)
            .collect()
    }

    #[cfg(test)]
    pub fn palette_keys(&self, cx: &App) -> Vec<(String, String)> {
        self.matches(cx)
            .iter()
            .map(|hit| {
                let (_, label, keys, _) = self.palette_row(hit, cx);
                (label, keys)
            })
            .collect()
    }

    #[cfg(test)]
    pub fn palette_input(&self) -> Option<Entity<InputState>> {
        self.palette.as_ref().map(|p| p.input.clone())
    }

    #[cfg(test)]
    pub fn run_palette_for_test(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.run_palette(window, cx);
    }

    fn run_palette(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(p) = &self.palette else {
            return;
        };
        if let Some(list) = &p.history {
            if !list.rows.get(p.selected).is_some_and(|r| !r.missing) {
                return;
            }
            let (back, steps) = (list.back, p.selected + 1);
            self.close_palette(window, cx);
            self.go_history(back, steps, window, cx);
            return;
        }
        if let Some(hits) = &p.jump {
            let Some(path) = hits.get(p.selected).cloned() else {
                return;
            };
            self.close_palette(window, cx);
            self.go_to(path, window, cx);
            return;
        }
        let query = p.input.read(cx).value().to_string();
        if let Some(path) = expand(&query) {
            self.close_palette(window, cx);
            if path.is_dir() || oryn_core::vfs::is_archive_file(&path) || virtual_dir(&path) {
                self.go_to(path, window, cx);
            } else if path.is_file() {
                self.active_pane()
                    .clone()
                    .update(cx, |p, cx| p.reveal(&path, cx));
            } else {
                self.notify_active("That folder doesn't exist.".into(), cx);
            }
            return;
        }
        let Some(hit) = self.matches(cx).get(p.selected).cloned() else {
            return;
        };
        self.close_palette(window, cx);
        let action: Box<dyn Action> = match hit {
            Hit::Builtin(ix) => (COMMANDS[ix].3)(),
            Hit::Run(name) => Box::new(RunCommand(name)),
            Hit::Stop(id, _) => Box::new(StopCommand(id)),
        };
        window.dispatch_action(action, cx);
    }

    fn step_palette(&mut self, delta: isize, cx: &mut Context<Self>) {
        let n = match self.palette.as_ref() {
            Some(CommandPalette {
                history: Some(list),
                ..
            }) => list.rows.len(),
            Some(CommandPalette {
                jump: Some(hits), ..
            }) => hits.len(),
            _ => self.matches(cx).len(),
        };
        if let Some(p) = &mut self.palette
            && n > 0
        {
            p.selected = (p.selected as isize + delta).rem_euclid(n as isize) as usize;
            cx.notify();
        }
    }

    fn command_label(&self, label: &str) -> String {
        match label {
            "Undo" => self
                .undo_label()
                .map_or("Undo".into(), |l| format!("Undo {l}")),
            "Redo" => self
                .redo_label()
                .map_or("Redo".into(), |l| format!("Redo {l}")),
            _ => label.into(),
        }
    }

    pub(super) fn render_palette(&self, p: &Palette, cx: &mut Context<Self>) -> Option<AnyElement> {
        let pal = self.palette.as_ref()?;
        let query = pal.input.read(cx).value().to_string();
        let history = pal.history.is_some();
        let folders: Option<Vec<(PathBuf, bool)>> = match (&pal.history, &pal.jump) {
            (Some(list), _) => Some(
                list.rows
                    .iter()
                    .map(|r| (r.path.clone(), r.missing))
                    .collect(),
            ),
            (None, Some(hits)) => Some(hits.iter().map(|p| (p.clone(), false)).collect()),
            (None, None) => None,
        };
        let jump = expand(&query).filter(|_| folders.is_none());
        let hits = self.matches(cx);
        let rows: Vec<AnyElement> = if let Some(found) = &folders {
            found
                .iter()
                .enumerate()
                .map(|(row, (path, missing))| {
                    let missing = *missing;
                    let on = row == pal.selected;
                    let name = path
                        .file_name()
                        .unwrap_or(path.as_os_str())
                        .to_string_lossy()
                        .into_owned();
                    let parent = path.parent().map(|d| d.display().to_string());
                    let target = path.clone();
                    let (row_id, remove_id) = (
                        match (history, missing) {
                            (false, _) => format!("jump-row-{row}"),
                            (true, false) => format!("history-row-{row}"),
                            (true, true) => format!("history-missing-{row}"),
                        },
                        format!("jump-remove-{row}"),
                    );
                    div()
                        .id(("jump", row))
                        .debug_selector(move || row_id.clone())
                        .role(Role::ListBoxOption)
                        .aria_label(name.clone())
                        .aria_selected(on)
                        .flex()
                        .items_center()
                        .gap(px(10.0))
                        .px(px(10.0))
                        .h(px(32.0))
                        .rounded(px(6.0))
                        .text_size(px(14.0))
                        .cursor_pointer()
                        .text_color(if on { p.on_accent } else { p.text })
                        .when(missing, |d| d.opacity(0.4))
                        .when(on, |d| d.bg(p.accent))
                        .when(!on, |d| d.hover(|s| s.bg(p.ink(0.06))))
                        .on_click(cx.listener(move |this, _, w, cx| {
                            this.palette.iter_mut().for_each(|p| p.selected = row);
                            this.run_palette(w, cx);
                        }))
                        .child(icon(
                            "folder",
                            14.0,
                            if on { p.on_accent } else { p.text_muted },
                        ))
                        .child(
                            div()
                                .flex()
                                .flex_1()
                                .min_w_0()
                                .gap(px(8.0))
                                .child(div().flex_none().child(name))
                                .child(
                                    div()
                                        .min_w_0()
                                        .truncate()
                                        .text_size(px(12.0))
                                        .text_color(if on { p.on_accent } else { p.text_muted })
                                        .children(parent),
                                ),
                        )
                        .when(!history, |d| {
                            d.child(
                                div()
                                    .id(("jump-remove", row))
                                    .debug_selector(move || remove_id.clone())
                                    .role(Role::Button)
                                    .aria_label("Remove from history")
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .size(px(22.0))
                                    .rounded(px(4.0))
                                    .hover(|s| s.bg(black_alpha(0.2)))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        cx.stop_propagation();
                                        this.remove_jump(&target, cx);
                                    }))
                                    .child(icon(
                                        "x",
                                        12.0,
                                        if on { p.on_accent } else { p.text_muted },
                                    )),
                            )
                        })
                        .into_any_element()
                })
                .collect()
        } else if let Some(path) = jump {
            let ok = path.is_dir();
            vec![
                div()
                    .debug_selector(|| "palette-jump".into())
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .px(px(10.0))
                    .h(px(32.0))
                    .rounded(px(6.0))
                    .bg(p.ink(0.08))
                    .text_size(px(14.0))
                    .text_color(if ok { p.text_strong } else { p.text_muted })
                    .child(icon(
                        "folder",
                        14.0,
                        if ok { p.accent } else { p.text_muted },
                    ))
                    .child(div().flex_1().truncate().child(if ok {
                        format!("Go to {}", path.display())
                    } else {
                        format!("No folder at {}", path.display())
                    }))
                    .into_any_element(),
            ]
        } else {
            hits.iter()
                .take(12)
                .enumerate()
                .map(|(row, hit)| {
                    let (name, label, keys, blocked) = self.palette_row(hit, cx);
                    let label = self.command_label(&label);
                    let on = row == pal.selected;
                    div()
                        .id(("cmd", row))
                        .role(Role::ListBoxOption)
                        .aria_label(label.clone())
                        .aria_selected(on)
                        .when(blocked, |d| d.opacity(0.4).aria_description(keys.clone()))
                        .flex()
                        .items_center()
                        .gap(px(10.0))
                        .px(px(10.0))
                        .h(px(32.0))
                        .rounded(px(6.0))
                        .text_size(px(14.0))
                        .cursor_pointer()
                        .text_color(if on { p.on_accent } else { p.text })
                        .when(on, |d| d.bg(p.accent))
                        .when(!on, |d| d.hover(|s| s.bg(p.ink(0.06))))
                        .on_click(cx.listener(move |this, _, w, cx| {
                            if let Some(p) = &mut this.palette {
                                p.selected = row;
                            }
                            this.run_palette(w, cx);
                        }))
                        .child(icon(
                            name,
                            14.0,
                            if on { p.on_accent } else { p.text_muted },
                        ))
                        .child(div().flex_1().child(label))
                        .when(!keys.is_empty(), |d| {
                            d.child(
                                div()
                                    .text_size(px(12.0))
                                    .text_color(if on { p.on_accent } else { p.text_muted })
                                    .child(keys),
                            )
                        })
                        .into_any_element()
                })
                .collect()
        };
        let empty = rows.is_empty();
        Some(
            div()
                .id("palette-overlay")
                .key_context("Dialog")
                .focus_trap("palette", &pal.focus)
                .on_action(cx.listener(|this, _: &CancelPrompt, w, cx| this.close_palette(w, cx)))
                .capture_key_down(cx.listener(|this, ev: &KeyDownEvent, _, cx| {
                    match ev.keystroke.key.as_str() {
                        "up" => this.step_palette(-1, cx),
                        "down" => this.step_palette(1, cx),
                        _ => return,
                    }
                    cx.stop_propagation();
                }))
                .occlude()
                .absolute()
                .inset_0()
                .flex()
                .flex_col()
                .items_center()
                .pt(px(90.0))
                .bg(black_alpha(0.45))
                .on_click(cx.listener(|this, _, w, cx| this.close_palette(w, cx)))
                .child(
                    div()
                        .id("palette")
                        .role(Role::Dialog)
                        .aria_label("Command palette")
                        .on_click(|_, _, cx| cx.stop_propagation())
                        .w(px(560.0))
                        .flex()
                        .flex_col()
                        .p(px(8.0))
                        .gap(px(6.0))
                        .rounded(px(14.0))
                        .bg(p.card.opacity(0.97))
                        .border_1()
                        .border_color(p.ink(0.12))
                        .shadow(vec![BoxShadow {
                            color: black_alpha(0.7),
                            offset: point(px(0.0), px(24.0)),
                            blur_radius: px(60.0),
                            spread_radius: px(0.0),
                            inset: false,
                        }])
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(8.0))
                                .h(px(40.0))
                                .px(px(10.0))
                                .border_b_1()
                                .border_color(p.ink(0.08))
                                .child(icon("command", 15.0, p.text_muted))
                                .child(
                                    div()
                                        .flex_1()
                                        .when(pal.jump.is_some(), |d| {
                                            d.debug_selector(|| "jump-input".to_string())
                                        })
                                        .child(
                                            Input::new(&pal.input)
                                                .appearance(false)
                                                .text_size(px(14.0))
                                                .text_color(p.text_strong),
                                        ),
                                ),
                        )
                        .children(rows)
                        .when(empty, |d| {
                            d.child(
                                div()
                                    .px(px(10.0))
                                    .py(px(8.0))
                                    .text_size(px(14.0))
                                    .text_color(p.text_muted)
                                    .child(
                                        ["No matching command", "No matching folder"]
                                            [usize::from(pal.jump.is_some())],
                                    ),
                            )
                        }),
                )
                .into_any_element(),
        )
    }
}

pub(super) fn label_of(key: &str) -> String {
    match crate::keys::user_command(key) {
        Some(name) => run_label(name),
        None => COMMANDS
            .iter()
            .find(|c| (c.3)().name() == key)
            .map_or(key, |c| c.1)
            .to_string(),
    }
}

fn command_keys(ix: usize, cx: &App) -> String {
    let (_, _, keys, make) = COMMANDS[ix];
    crate::keys::hint(
        make().name(),
        shown_keys(keys, cfg!(target_os = "macos")),
        cx,
    )
}

pub fn shown_keys(keys: &str, mac: bool) -> String {
    match keys.strip_prefix("Ctrl+") {
        Some(_) if !mac || keys == "Ctrl+`" => keys.to_string(),
        Some(_) if keys == "Ctrl+H" => "Cmd+Shift+.".to_string(),
        Some(rest) => format!("Cmd+{rest}"),
        None => keys.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::{expand, shown_keys};

    #[test]
    fn shortcuts_read_cmd_on_macos_and_ctrl_elsewhere() {
        assert_eq!(shown_keys("Ctrl+Shift+L", true), "Cmd+Shift+L");
        assert_eq!(shown_keys("Ctrl+Shift+L", false), "Ctrl+Shift+L");
        assert_eq!(shown_keys("Ctrl+`", true), "Ctrl+`");
        assert_eq!(shown_keys("Ctrl+H", true), "Cmd+Shift+.");
        assert_eq!(shown_keys("F5", true), "F5");
    }

    #[test]
    fn expands_home_and_absolute_paths() {
        assert!(expand("open").is_none());
        let abs = std::env::temp_dir();
        assert_eq!(expand(&abs.to_string_lossy()), Some(abs.clone()));
        assert!(expand("relative/path").is_none());
        if std::env::var_os("HOME").is_some() {
            assert!(expand("~/x").unwrap().ends_with("x"));
            assert!(expand("~").is_some());
            assert!(expand("~backup").is_none());
            assert!(expand("~backup/x").is_none());
        }
    }
}

#[cfg(test)]
mod ui_tests {
    use crate::tools::ToolKind;
    use crate::ui_tests::{
        cursor_to, dialog_kind_of, dirs, launched, open, overlays, send, serial,
    };
    use gpui_kit::AppContext;
    use gpui_kit::{AnyWindowHandle, Entity, TestAppContext};

    use super::super::Workspace;

    fn run_command(
        cx: &mut TestAppContext,
        window: AnyWindowHandle,
        ws: &Entity<Workspace>,
        query: &str,
    ) {
        send(cx, window, crate::actions::OpenPalette);
        cx.update_window(window, |_, w, cx| {
            ws.update(cx, |ws, cx| {
                let input = ws
                    .palette
                    .as_ref()
                    .expect("the palette is open")
                    .input
                    .clone();
                input.update(cx, |s, cx| s.set_value(query.to_string(), w, cx));
                ws.run_palette(w, cx);
            })
        })
        .unwrap();
        cx.run_until_parked();
    }

    #[gpui_kit::test]
    fn the_palette_opens_the_app_picker_for_a_file(cx: &mut TestAppContext) {
        let _serial = serial();
        let (_tmp, a, b) = dirs();
        let (window, ws) = open(cx, &a, &b);
        cursor_to(cx, &ws, "notes.txt");
        run_command(cx, window, &ws, "Open With\u{2026}");
        assert_eq!(dialog_kind_of(cx, &ws), Some("open-with"));
    }

    #[gpui_kit::test]
    fn the_palette_opens_the_file_in_the_editor(cx: &mut TestAppContext) {
        let _serial = serial();
        let (_tmp, a, b) = dirs();
        let (window, ws) = open(cx, &a, &b);
        cursor_to(cx, &ws, "notes.txt");
        run_command(cx, window, &ws, "Open in Editor");
        assert!(!launched().is_empty());
    }

    #[gpui_kit::test]
    fn the_palette_opens_the_editor_setting(cx: &mut TestAppContext) {
        let _serial = serial();
        let (_tmp, a, b) = dirs();
        let (window, ws) = open(cx, &a, &b);
        run_command(cx, window, &ws, "Set Editor\u{2026}");
        assert_eq!(dialog_kind_of(cx, &ws), Some("set-editor"));
    }

    #[gpui_kit::test]
    fn the_palette_opens_file_history(cx: &mut TestAppContext) {
        let _serial = serial();
        let (_tmp, a, b) = dirs();
        let (window, ws) = open(cx, &a, &b);
        cursor_to(cx, &ws, "notes.txt");
        run_command(cx, window, &ws, "File History");
        assert_eq!(
            cx.update(|cx| ws.read(cx).tool_kind()),
            Some(ToolKind::FileHistory)
        );
    }

    #[gpui_kit::test]
    fn the_palette_opens_system_stats(cx: &mut TestAppContext) {
        let _serial = serial();
        let (_tmp, a, b) = dirs();
        let (window, ws) = open(cx, &a, &b);
        run_command(cx, window, &ws, "System Stats");
        assert_eq!(
            cx.update(|cx| ws.read(cx).tool_kind()),
            Some(ToolKind::Stats)
        );
    }

    #[gpui_kit::test]
    fn the_palette_starts_a_bookmark(cx: &mut TestAppContext) {
        let _serial = serial();
        let (_tmp, a, b) = dirs();
        let (window, ws) = open(cx, &a, &b);
        run_command(cx, window, &ws, "Add Bookmark\u{2026}");
        assert_eq!(dialog_kind_of(cx, &ws), Some("add-bookmark"));
        assert!(overlays(cx, &ws).contains(&"dialog"));
    }
}
