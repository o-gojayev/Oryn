use std::path::{Path, PathBuf};
use std::time::Duration;

use crate::tools::ToolKind;
use crate::view_store::ViewStore;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::scale::px;
use oryn_core::disk_space::DiskSpace;
use oryn_core::eject::ejectable;
use oryn_core::file_types::FileType;
use oryn_core::format::{fmt_size, plural};
use oryn_core::media_columns::MediaColumn;
use oryn_core::settings::Settings;
use oryn_core::shown::{SidebarSection, ToolbarButton};
use oryn_core::stats::{Volume, list_volumes, volume_icon, volume_label, volume_label_parts};
use oryn_core::tools::launch::Os;

use crate::actions::*;
use crate::icons::{file_icon, icon, oryn_icon, place_tile};
use crate::pane::{DragItem, FilePane, ViewMode, file_drop_target, spring_pulse};
use crate::terminal::TerminalView;
use crate::theme::{
    OrynTheme, Palette, TRAYS, black_alpha, hex, palette, tag_list, ui_font, with_alpha,
};
use crate::tooltip::tip;

mod batch_rename;
mod dialog;
mod drag_out;
mod eject;
mod extras;
mod history_list;
mod home;
mod instant;
mod jobs;
mod links;
mod menu;
mod pack;
pub(crate) mod palette;
mod paste_file;
mod permissions;
mod picture_batch;
mod pinned;
mod quick;
mod seal;
mod set_date;
pub(crate) mod settings_view;
mod shelf;
mod split_join;
mod spring;
mod sync;
mod title_bar;
mod tool_sheet;
mod trash_bin;
mod updates;
pub(crate) mod user_commands;
mod watch;

#[cfg(test)]
pub(crate) fn instant_builds() -> usize {
    instant::BUILDS.load(std::sync::atomic::Ordering::Relaxed)
}

#[cfg(test)]
pub(crate) fn set_instant_cap(cap: usize) {
    instant::set_cap(cap);
}

use dialog::Dialog;
use jobs::Job;
#[cfg(test)]
pub use jobs::{JobView, after_next_job, hold_next_job};
use oryn_core::closed_tabs::ClosedTabs;

const NARROW_HEADER: f32 = 700.0;
const TOOLBAR_WIDTH: f32 = 580.0;
const TAB_ROOM: f32 = 140.0;
const TRAFFIC_LIGHTS: f32 = 78.0;

pub struct Workspace {
    favorites: oryn_core::favorites::Favorites,
    bookmarks: oryn_core::bookmarks::Bookmarks,
    saved_searches: oryn_core::saved_searches::SavedSearches,
    picked_search: Option<usize>,
    profiles: Vec<oryn_core::services::remote::profile::RemoteProfile>,
    clipboard: Option<(oryn_core::batch::BatchKind, Vec<PathBuf>)>,
    pub(crate) drag_out: Option<drag_out::SystemDrag>,
    journal: oryn_core::undo::Journal,
    info_task: Option<Task<()>>,
    save_timer: Option<Task<()>>,
    unsaved_window_place: bool,
    tabs: [Vec<Entity<FilePane>>; 2],
    tab_ix: [usize; 2],
    view: ViewMode,
    active: usize,
    dual: bool,
    sync: Option<[PathBuf; 2]>,
    pub(crate) mirrored: Option<(usize, PathBuf)>,
    sidebar: bool,
    preview_panel: bool,
    terminal: Option<Entity<TerminalView>>,
    show_terminal: bool,
    shelf: oryn_core::shelf::Shelf,
    closed: ClosedTabs,
    show_shelf: bool,
    search: Entity<InputState>,
    dialog_input: Entity<InputState>,
    dialog_repeat: Entity<InputState>,
    dialog: Option<Dialog>,
    dialog_error: Option<SharedString>,
    dialog_focus: FocusHandle,
    jobs: Vec<Job>,
    grouping: bool,
    history: Option<Vec<(String, Vec<oryn_core::undo::Change>)>>,
    queue: oryn_core::job_queue::JobQueue<jobs::Queued>,
    failed: Vec<jobs::Failed>,
    menu: Option<menu::Menu>,
    batch: Option<batch_rename::BatchRename>,
    palette: Option<palette::CommandPalette>,
    settings: Settings,
    settings_open: Option<FocusHandle>,
    pub(crate) theme_focus: [FocusHandle; 3],
    pub(crate) cipher_focus: [FocusHandle; 2],
    pub(crate) row_height_focus: [FocusHandle; 3],
    settings_scroll: crate::scrollbar::Scroll,
    settings_section: oryn_core::settings_sections::Section,
    settings_search: Option<Entity<InputState>>,
    settings_rows: Vec<FocusHandle>,
    key_recording: Option<String>,
    key_intercept: Option<Subscription>,
    commands: oryn_core::user_commands::UserCommands,
    commands_locked: Option<String>,
    command_edit: Option<user_commands::CommandEdit>,
    running: Vec<(u64, oryn_core::user_commands::Running)>,
    next_run: u64,
    tool: Option<tool_sheet::ToolHost>,
    quick: Option<(Entity<crate::quick_view::QuickView>, Subscription)>,
    quick_ticket: u64,
    placeholder_for: SharedString,
    update: Option<oryn_core::update::Release>,
    installing: bool,
    updates: std::sync::Arc<dyn crate::update::UpdateSource>,
    _update_task: Option<Task<()>>,
    watch: Option<watch::Watch>,
    instant: Option<instant::Instant>,
    opens: std::collections::HashMap<PathBuf, u32>,
    recent: oryn_core::recent::Recent,
    frecency: oryn_core::frecency::Frecency,
    goto: Vec<PathBuf>,
    goto_sel: Option<usize>,
    volumes: Vec<Volume>,
    picked_drive: Option<PathBuf>,
    _volumes_task: Option<Task<()>>,
    chrome: std::rc::Rc<dyn crate::chrome::WindowChrome>,
    drag_armed: bool,
    hold: Option<Task<()>>,
    quitting: bool,
    window_handle: AnyWindowHandle,
    #[cfg(test)]
    quit_asked: bool,
}

struct Place {
    label: &'static str,
    icon: &'static str,
    path: PathBuf,
}

pub(crate) fn home_dir() -> PathBuf {
    std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("/"))
}

type Hook = fn(&mut Workspace, &mut Window, &mut Context<Workspace>);

fn fav_look(path: &Path, home: &Path) -> (String, &'static str) {
    if path == home {
        return ("Home".into(), "house");
    }
    let label = oryn_core::favorites::Favorites::label(path);
    let icon = if path.parent() == Some(home) {
        match label.as_str() {
            "Desktop" => "monitor",
            "Documents" => "file-text",
            "Downloads" => "download",
            "Pictures" => "image",
            "Music" => "music",
            "Movies" | "Videos" => "play",
            _ => "folder",
        }
    } else {
        "folder"
    };
    (label, icon)
}

fn system_drive() -> Place {
    Place {
        label: if cfg!(target_os = "macos") {
            "Macintosh HD"
        } else if cfg!(windows) {
            "Local Disk (C:)"
        } else {
            "File System"
        },
        icon: "hard-drive",
        path: PathBuf::from(if cfg!(windows) { "C:\\" } else { "/" }),
    }
}

fn header_drag() -> Stateful<Div> {
    div()
        .id("header-drag")
        .debug_selector(|| "header-drag".into())
}

const CRUMB_HEIGHT: f32 = 28.0;

fn crumb_item() -> Div {
    div()
        .flex()
        .flex_none()
        .items_center()
        .max_w_full()
        .h(px(CRUMB_HEIGHT))
}

fn crumb_link(i: usize, label: &str) -> Stateful<Div> {
    div()
        .id(("crumb", i))
        .debug_selector(move || format!("crumb-{i}"))
        .role(Role::Link)
        .aria_label(label.to_string())
}

fn crumbs(path: &Path, home: &Path, root_label: &str) -> Vec<(String, PathBuf)> {
    use std::path::Component;
    let mut out = Vec::new();
    let mut acc = PathBuf::new();
    let rest = match path.strip_prefix(home) {
        Ok(rest) if home.parent().is_some() => {
            acc.push(home);
            out.push(("Home".to_string(), acc.clone()));
            rest
        }
        _ => path,
    };
    for comp in rest.components() {
        acc.push(comp.as_os_str());
        match comp {
            Component::RootDir if !out.is_empty() => {
                if let Some(last) = out.last_mut() {
                    last.1 = acc.clone();
                }
            }
            Component::RootDir => out.push((root_label.to_string(), acc.clone())),
            other => out.push((other.as_os_str().to_string_lossy().to_string(), acc.clone())),
        }
    }
    out
}

pub(crate) fn drive_text(i: usize, v: &Volume, os: Os) -> Div {
    let (name, letter) = volume_label_parts(v, os);
    div()
        .flex()
        .flex_1()
        .min_w_0()
        .child(
            div()
                .min_w_0()
                .truncate()
                .debug_selector(move || format!("drive-name-{i}"))
                .child(name),
        )
        .when(!letter.is_empty(), |d| {
            d.child(
                div()
                    .flex_none()
                    .debug_selector(move || format!("drive-letter-{i}"))
                    .child(letter),
            )
        })
}

fn disk_usage(space: DiskSpace, p: &Palette) -> Div {
    let used = space.used_fraction();
    let fill = if used >= 0.9 { hex(0xff9f0a) } else { p.accent };
    div()
        .flex()
        .flex_col()
        .gap(px(4.0))
        .pl(px(38.0))
        .pr(px(12.0))
        .pb(px(6.0))
        .child(
            div()
                .h(px(3.0))
                .w_full()
                .rounded_full()
                .bg(p.ink(0.08))
                .child(div().h_full().w(relative(used)).rounded_full().bg(fill)),
        )
        .child(
            div()
                .text_size(px(12.0))
                .text_color(p.text_dim)
                .child(format!(
                    "{} free of {}",
                    fmt_size(Some(space.free)),
                    fmt_size(Some(space.total))
                )),
        )
}

impl Workspace {
    pub fn new(left: PathBuf, right: PathBuf, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let settings = Settings::load();
        crate::scale::apply(settings.text_size, window);
        let view = ViewMode::from_name(&settings.view);
        ViewStore::install(cx);
        Self::cancel_drags_on_escape(cx);
        crate::size_store::SizeStore::install(cx);
        crate::media_store::MediaStore::install(cx);
        let l = Self::spawn_pane(left, settings.dual, window, cx);
        let r = Self::spawn_pane(right, settings.dual, window, cx);
        for pane in [&l, &r] {
            pane.update(cx, |p, cx| {
                p.default_view = view;
                p.auto_sizes = settings.auto_folder_sizes;
                p.set_spring(settings.spring_loading, settings.spring_delay, cx);
                p.type_chips = settings.type_chips;
                p.row_height = settings.row_height;
                p.show_dimensions = settings.show_dimensions;
                p.show_length = settings.show_length;
                p.set_folders_on_top(settings.folders_on_top, cx);
                if !settings.show_hidden {
                    p.show_hidden = false;
                    p.refresh(None, cx);
                }
            });
        }
        let (commands, commands_locked) = match oryn_core::user_commands::UserCommands::load() {
            Ok(commands) => (commands, None),
            Err(text) => {
                l.update(cx, |p, _| p.report_after_load(text.clone()));
                let kept =
                    oryn_core::user_commands::UserCommands::path().is_some_and(|p| p.exists());
                (Default::default(), kept.then_some(text))
            }
        };
        let search = cx.new(|cx| InputState::new(window, cx));
        cx.subscribe_in(
            &search,
            window,
            |this, state, ev: &InputEvent, window, cx| {
                if matches!(ev, InputEvent::Change) {
                    let text = state.read(cx).value().to_string();
                    let pane = this.active_pane().clone();
                    pane.update(cx, |p, cx| p.set_filter(&text, cx));
                    this.instant_changed(cx);
                }
                if matches!(ev, InputEvent::PressEnter { .. }) {
                    this.open_instant(window, cx);
                }
            },
        )
        .detach();
        let dialog_input = cx.new(|cx| InputState::new(window, cx));
        cx.subscribe_in(
            &dialog_input,
            window,
            |this, _, ev: &InputEvent, window, cx| {
                if matches!(ev, InputEvent::PressEnter { .. }) {
                    this.confirm_prompt(&ConfirmPrompt, window, cx);
                } else if matches!(ev, InputEvent::Change) {
                    this.refresh_goto(cx);
                }
            },
        )
        .detach();
        let dialog_repeat = cx.new(|cx| InputState::new(window, cx).masked(true));
        cx.subscribe_in(
            &dialog_repeat,
            window,
            |this, _, ev: &InputEvent, window, cx| {
                if matches!(ev, InputEvent::PressEnter { .. }) {
                    this.confirm_prompt(&ConfirmPrompt, window, cx);
                }
            },
        )
        .detach();
        let focus = l.read(cx).focus.clone();
        window.focus(&focus, cx);
        let check = settings.check_updates;
        cx.observe_window_appearance(window, Self::follow_appearance)
            .detach();
        cx.observe_window_bounds(window, |this, window, cx| {
            let last = this.settings.window.clone();
            this.settings.window = crate::window_place::place_of(window, cx).or(last);
            this.unsaved_window_place = true;
            this.save_timer = Some(cx.spawn(async move |this, cx| {
                cx.background_executor()
                    .timer(Duration::from_millis(500))
                    .await;
                this.update(cx, |this, _| this.flush_window_place()).ok();
            }));
        })
        .detach();
        cx.on_app_quit(|this, _| {
            this.flush_window_place();
            crate::opener::drop_copies(&oryn_core::services::zip_lock::keep_only(&[]));
            crate::opener::drop_sealed_copies();
            async {}
        })
        .detach();
        cx.background_spawn(async { crate::opener::drop_stale() })
            .detach();
        cx.on_release(|this, _| this.flush_window_place()).detach();
        let mut this = Self {
            favorites: oryn_core::favorites::Favorites::load(&home_dir()),
            bookmarks: oryn_core::bookmarks::Bookmarks::load(),
            saved_searches: oryn_core::saved_searches::SavedSearches::load(),
            picked_search: None,
            profiles: oryn_core::services::remote::profile::load_profiles().unwrap_or_default(),
            clipboard: None,
            drag_out: drag_out::system_drag(),
            journal: Default::default(),
            info_task: None,
            save_timer: None,
            unsaved_window_place: false,
            tabs: [vec![l], vec![r]],
            tab_ix: [0, 0],
            view,
            active: 0,
            dual: settings.dual,
            sync: None,
            mirrored: None,
            sidebar: settings.sidebar,
            preview_panel: settings.preview_panel,
            terminal: None,
            show_terminal: false,
            shelf: oryn_core::shelf::Shelf::load(),
            closed: ClosedTabs::load(),
            show_shelf: false,
            search,
            dialog_input,
            dialog_repeat,
            dialog: None,
            dialog_error: None,
            dialog_focus: cx.focus_handle(),
            jobs: Vec::new(),
            grouping: false,
            history: None,
            queue: Default::default(),
            failed: Vec::new(),
            menu: None,
            batch: None,
            palette: None,
            settings,
            settings_open: None,
            theme_focus: [(); 3].map(|_| cx.focus_handle().tab_stop(true)),
            cipher_focus: [(); 2].map(|_| cx.focus_handle().tab_stop(true)),
            row_height_focus: [(); 3].map(|_| cx.focus_handle().tab_stop(true)),
            settings_scroll: Default::default(),
            settings_section: oryn_core::settings_sections::Section::Look,
            settings_search: None,
            settings_rows: Vec::new(),
            key_recording: None,
            key_intercept: None,
            commands,
            commands_locked,
            command_edit: None,
            running: Vec::new(),
            next_run: 0,
            tool: None,
            quick: None,
            quick_ticket: 0,
            placeholder_for: SharedString::default(),
            update: None,
            installing: false,
            updates: std::sync::Arc::new(crate::update::GitHubUpdates::default()),
            _update_task: None,
            watch: None,
            instant: None,
            opens: std::collections::HashMap::new(),
            recent: oryn_core::recent::Recent::load(),
            frecency: oryn_core::frecency::Frecency::load(),
            goto: Vec::new(),
            goto_sel: None,
            volumes: Vec::new(),
            picked_drive: None,
            _volumes_task: None,
            chrome: std::rc::Rc::new(crate::chrome::NativeChrome::for_platform()),
            drag_armed: false,
            hold: None,
            quitting: false,
            window_handle: window.window_handle(),
            #[cfg(test)]
            quit_asked: false,
        };
        if std::env::var_os("ORYN_NO_WATCH").is_none() {
            this.watch = Some(Self::start_watch(cx));
            this._volumes_task = Some(Self::start_volumes(cx));
        }
        let closing = cx.weak_entity();
        window.on_window_should_close(cx, move |window, cx| {
            closing
                .update(cx, |ws, cx| ws.close_requested(window, cx))
                .unwrap_or(true)
        });
        this.restore_pinned(window, cx);
        if this.settings.start_on_home {
            this.open_tool(ToolKind::Home, window, cx);
        }
        if check {
            this.check_updates(cx);
        }
        this
    }

    #[cfg(test)]
    pub fn set_volumes_for_test(&mut self, volumes: Vec<Volume>, cx: &mut Context<Self>) {
        self.set_volumes(volumes, cx);
    }

    #[cfg(test)]
    pub fn volumes_for_test(&self) -> Vec<Volume> {
        self.volumes.clone()
    }

    #[cfg(test)]
    pub fn quick_view(&self) -> Option<Entity<crate::quick_view::QuickView>> {
        self.quick.as_ref().map(|(v, _)| v.clone())
    }

    #[cfg(test)]
    pub fn open_overlays(&self) -> Vec<&'static str> {
        [
            ("settings", self.settings_open.is_some()),
            ("palette", self.palette.is_some()),
            ("tool", self.tool.is_some()),
            ("quick", self.quick.is_some()),
            ("menu", self.menu.is_some()),
            ("terminal", self.show_terminal),
            ("dialog", self.dialog.is_some()),
        ]
        .into_iter()
        .filter(|(_, on)| *on)
        .map(|(n, _)| n)
        .collect()
    }

    fn spawn_pane(
        path: PathBuf,
        dual: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<FilePane> {
        let pane = cx.new(|cx| {
            let mut pane = FilePane::new(path, cx);
            pane.dual = dual;
            pane
        });
        cx.observe(&pane, |this, _, cx| {
            this.remember_paths(cx);
            cx.notify()
        })
        .detach();
        cx.subscribe_in(&pane, window, Self::on_pane_event).detach();
        pane
    }

    pub fn left(&self) -> Entity<FilePane> {
        self.pane(0).clone()
    }

    fn pane(&self, side: usize) -> &Entity<FilePane> {
        &self.tabs[side][self.tab_ix[side]]
    }

    #[cfg(test)]
    pub fn active_for_test(&self) -> usize {
        self.active
    }

    fn active_pane(&self) -> &Entity<FilePane> {
        self.pane(self.active)
    }

    fn build_tab(
        &mut self,
        side: usize,
        path: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<FilePane> {
        let pane = Self::spawn_pane(path, self.dual, window, cx);
        let view = self.view;
        let hidden = self.settings.show_hidden;
        let folders = self.settings.folders_on_top;
        let auto_sizes = self.settings.auto_folder_sizes;
        let (spring, delay) = (self.settings.spring_loading, self.settings.spring_delay);
        let chips = self.settings.type_chips;
        let row_height = self.settings.row_height;
        let (dimensions, length) = (self.settings.show_dimensions, self.settings.show_length);
        let synced = self.sync.is_some().then_some(side);
        pane.update(cx, |p, cx| {
            p.sync_side = synced;
            p.auto_sizes = auto_sizes;
            p.set_spring(spring, delay, cx);
            p.type_chips = chips;
            p.row_height = row_height;
            p.show_dimensions = dimensions;
            p.show_length = length;
            p.default_view = view;
            p.set_folders_on_top(folders, cx);
            if !hidden {
                p.show_hidden = false;
                p.refresh(None, cx);
            }
        });
        pane
    }

    fn new_tab(&mut self, _: &NewTab, window: &mut Window, cx: &mut Context<Self>) {
        let side = self.active;
        let path = self.active_pane().read(cx).path.clone();
        let pane = self.build_tab(side, path, window, cx);
        self.tabs[side].push(pane);
        self.tab_ix[side] = self.tabs[side].len() - 1;
        self.focus_pane(side, window, cx);
    }

    fn open_beside(
        &mut self,
        side: usize,
        paths: Vec<PathBuf>,
        activate: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if paths.is_empty() {
            return;
        }
        let first = (self.tab_ix[side] + 1).max(self.pinned_count(side, cx));
        for (n, path) in paths.into_iter().enumerate() {
            let pane = self.build_tab(side, path, window, cx);
            self.tabs[side].insert(first + n, pane);
        }
        if activate {
            self.tab_ix[side] = first;
            self.focus_pane(side, window, cx);
        }
    }

    fn open_in_new_tab(&mut self, _: &OpenInNewTab, window: &mut Window, cx: &mut Context<Self>) {
        let side = self.active;
        let paths = self.active_pane().read(cx).folder_targets();
        self.open_beside(side, paths, true, window, cx);
    }

    fn open_background_tab(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        let side = self.active;
        self.open_beside(side, vec![path], false, window, cx);
    }

    fn reopen_closed_tab(
        &mut self,
        _: &ReopenClosedTab,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let side = self.active;
        let Some(tab) = self.closed.pop(side as u8) else {
            return;
        };
        self.closed.save();
        let path = ClosedTabs::nearest_existing(&tab.path);
        let pane = self.build_tab(side, path.clone(), window, cx);
        pane.update(cx, |p, cx| p.restore_closed(&tab, path, cx));
        let at = tab
            .index
            .min(self.tabs[side].len())
            .max(self.pinned_count(side, cx));
        self.tabs[side].insert(at, pane);
        self.tab_ix[side] = at;
        self.focus_pane(side, window, cx);
    }

    pub(super) fn set_view(&mut self, view: ViewMode, window: &mut Window, cx: &mut Context<Self>) {
        let pane = self.active_pane().clone();
        pane.update(cx, |p, cx| p.change_view(view, cx));
        self.focus_pane(self.active, window, cx);
    }

    fn reset_folder_view(
        &mut self,
        _: &ResetFolderView,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let pane = self.active_pane().clone();
        pane.update(cx, |p, cx| p.reset_folder_view(cx));
        self.focus_pane(self.active, window, cx);
    }

    fn calculate_folder_sizes(
        &mut self,
        _: &CalculateFolderSizes,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let pane = self.active_pane().clone();
        pane.update(cx, |p, cx| p.calculate_sizes(cx));
        self.focus_pane(self.active, window, cx);
    }

    fn pick_type(&mut self, kind: Option<FileType>, window: &mut Window, cx: &mut Context<Self>) {
        self.with_pane(window, cx, |p, cx| match kind {
            Some(kind) => p.toggle_type(kind, cx),
            None => p.clear_types(cx),
        });
    }

    fn toggle_flat_view(
        &mut self,
        _: &ToggleFlatView,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let pane = self.active_pane().clone();
        pane.update(cx, |p, cx| p.toggle_flat(cx));
        self.focus_pane(self.active, window, cx);
    }

    fn close_tab_at(
        &mut self,
        side: usize,
        ix: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.tabs[side].len() <= 1 || ix >= self.tabs[side].len() {
            return;
        }
        if self.is_pinned(side, ix, cx) {
            self.notify_active("Unpin the tab to close it.".into(), cx);
            return;
        }
        let pane = self.tabs[side].remove(ix);
        self.forget_closed_archives(cx);
        let closed = pane.read(cx).closed_snapshot(side as u8, ix);
        self.closed.push(closed);
        self.closed.save();
        let current = self.tab_ix[side];
        if current > ix || current >= self.tabs[side].len() {
            self.tab_ix[side] = current.saturating_sub(1);
        }
        self.focus_pane(side, window, cx);
    }

    fn close_tab(&mut self, _: &CloseTab, window: &mut Window, cx: &mut Context<Self>) {
        let side = self.active;
        self.close_tab_at(side, self.tab_ix[side], window, cx);
    }

    fn select_tab(&mut self, side: usize, ix: usize, window: &mut Window, cx: &mut Context<Self>) {
        if ix < self.tabs[side].len() {
            self.tab_ix[side] = ix;
            self.focus_pane(side, window, cx);
        }
    }

    fn next_tab(&mut self, _: &NextTab, window: &mut Window, cx: &mut Context<Self>) {
        let side = self.active;
        let n = self.tabs[side].len();
        self.select_tab(side, (self.tab_ix[side] + 1) % n, window, cx);
    }

    fn prev_tab(&mut self, _: &PrevTab, window: &mut Window, cx: &mut Context<Self>) {
        let side = self.active;
        let n = self.tabs[side].len();
        self.select_tab(side, (self.tab_ix[side] + n - 1) % n, window, cx);
    }

    fn focus_pane(&mut self, ix: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.active = ix;
        let f = self.pane(ix).read(cx).focus.clone();
        window.focus(&f, cx);
        cx.notify();
    }

    fn switch_pane(&mut self, _: &SwitchPane, window: &mut Window, cx: &mut Context<Self>) {
        if self.dual {
            self.focus_pane(1 - self.active, window, cx);
        }
    }

    pub(super) fn toggle_panes(
        &mut self,
        _: &TogglePanes,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.dual = !self.dual;
        let dual = self.dual;
        for pane in self.tabs.iter().flatten().cloned().collect::<Vec<_>>() {
            pane.update(cx, |p, _| p.dual = dual);
        }
        if !self.dual {
            self.stop_sync(cx);
            self.focus_pane(0, window, cx);
        }
        self.persist(cx);
        cx.notify();
    }

    pub(super) fn toggle_preview_panel(
        &mut self,
        _: &TogglePreviewPanel,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.preview_panel = !self.preview_panel;
        self.persist(cx);
        cx.notify();
    }

    pub(super) fn toggle_sidebar(
        &mut self,
        _: &ToggleSidebar,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.sidebar = !self.sidebar;
        self.persist(cx);
        cx.notify();
    }

    fn focus_search(&mut self, _: &FocusSearch, window: &mut Window, cx: &mut Context<Self>) {
        self.search.update(cx, |s, cx| s.focus(window, cx));
    }

    fn toggle_terminal(&mut self, _: &ToggleTerminal, window: &mut Window, cx: &mut Context<Self>) {
        if self.show_terminal {
            self.show_terminal = false;
            self.focus_pane(self.active, window, cx);
            return;
        }
        let cwd = self.active_pane().read(cx).path.clone();
        self.show_terminal_at(cwd, window, cx);
    }

    pub(super) fn show_terminal_at(
        &mut self,
        cwd: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self
            .terminal
            .as_ref()
            .is_some_and(|t| t.read(cx).has_exited())
        {
            self.terminal = None;
        }
        let term = self
            .terminal
            .get_or_insert_with(|| cx.new(|cx| TerminalView::new(&cwd, cx)))
            .clone();
        term.update(cx, |t, _| t.follow(&cwd));
        self.show_terminal = true;
        let f = term.read(cx).focus.clone();
        window.focus(&f, cx);
        cx.notify();
    }

    fn cycle_tray(&mut self, _: &CycleTray, _: &mut Window, cx: &mut Context<Self>) {
        let next = cx
            .try_global::<OrynTheme>()
            .map(|t| t.tray + 1)
            .unwrap_or(1)
            % TRAYS.len();
        cx.update_global::<OrynTheme, _>(|t, _| t.tray = next);
        cx.refresh_windows();
        self.persist(cx);
    }

    pub(crate) fn follow_appearance(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let dark = crate::theme::is_dark_appearance(window.appearance());
        cx.update_global::<OrynTheme, _>(|t, _| t.system_dark = dark);
        cx.refresh_windows();
    }

    pub(super) fn persist(&mut self, cx: &mut Context<Self>) {
        let s = &mut self.settings;
        s.view = self.view.name().into();
        s.dual = self.dual;
        s.sidebar = self.sidebar;
        s.preview_panel = self.preview_panel;
        s.tray = cx.try_global::<OrynTheme>().map(|t| t.tray).unwrap_or(0);
        s.theme = cx
            .try_global::<OrynTheme>()
            .map(|t| t.choice)
            .unwrap_or_default();
        s.save();
    }

    fn go_to(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        let pane = self.active_pane().clone();
        pane.update(cx, |p, cx| p.navigate(path, cx));
        self.focus_pane(self.active, window, cx);
    }

    fn with_pane(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        f: impl FnOnce(&mut FilePane, &mut Context<FilePane>),
    ) {
        let pane = self.active_pane().clone();
        pane.update(cx, f);
        self.focus_pane(self.active, window, cx);
    }

    fn navigate_history(&mut self, forward: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.with_pane(window, cx, |p, cx| {
            if forward {
                p.go_forward(cx)
            } else {
                p.go_back(cx)
            }
        });
    }

    fn section_header(
        &self,
        key: &'static str,
        title: &'static str,
        plus: Option<(&'static str, Hook)>,
        p: &Palette,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let collapsed = self.is_collapsed(key);
        let chevron = oryn_icon("section-chevron", 10.0, p.text_secondary).when(collapsed, |s| {
            s.with_transformation(Transformation::rotate(percentage(0.75)))
        });
        div()
            .id(SharedString::from(format!("section-{key}")))
            .debug_selector(|| format!("section-{key}"))
            .role(Role::Button)
            .aria_label(format!(
                "{title}, {}",
                if collapsed { "collapsed" } else { "expanded" }
            ))
            .flex()
            .items_center()
            .h(px(30.0))
            .pl(px(8.0))
            .pr(px(6.0))
            .mt(px(14.0))
            .rounded(px(6.0))
            .cursor_pointer()
            .hover(|s| s.bg(p.ink(0.03)))
            .on_click(cx.listener(move |this, _, _, cx| this.toggle_section(key, cx)))
            .child(
                div()
                    .flex()
                    .flex_1()
                    .items_center()
                    .gap(px(6.0))
                    .text_size(px(14.0))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(p.text_strong)
                    .child(chevron)
                    .child(title),
            )
            .when_some(plus, |d, (label, hook)| {
                d.child(
                    div()
                        .id(SharedString::from(format!("{key}-add")))
                        .debug_selector(|| format!("{key}-add"))
                        .role(Role::Button)
                        .aria_label(label)
                        .flex()
                        .items_center()
                        .justify_center()
                        .size(px(20.0))
                        .rounded(px(4.0))
                        .text_size(px(14.0))
                        .text_color(p.text_muted)
                        .hover(|s| s.bg(p.ink(0.08)).text_color(p.text_strong))
                        .on_click(cx.listener(move |this, _, w, cx| {
                            cx.stop_propagation();
                            hook(this, w, cx)
                        }))
                        .child("+"),
                )
            })
    }

    fn drop_in_folder(
        &mut self,
        paths: Vec<PathBuf>,
        dir: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if dir.is_dir() {
            self.drop_paths(paths, dir, window, cx);
        }
    }

    fn sidebar_item(
        id: impl Into<ElementId>,
        label: SharedString,
        lead: AnyElement,
        selected: bool,
        p: &Palette,
    ) -> Stateful<Div> {
        let text = div().flex_1().min_w_0().truncate().child(label.clone());
        Self::sidebar_row(id, label, lead, text, selected, p)
    }

    fn sidebar_row(
        id: impl Into<ElementId>,
        label: SharedString,
        lead: AnyElement,
        text: Div,
        selected: bool,
        p: &Palette,
    ) -> Stateful<Div> {
        div()
            .id(id)
            .role(Role::Link)
            .aria_label(label)
            .flex()
            .items_center()
            .gap(px(10.0))
            .h(px(30.0))
            .px(px(12.0))
            .rounded(px(6.0))
            .text_size(px(14.0))
            .text_color(if selected {
                p.text_strong
            } else {
                p.text_sidebar
            })
            .when(selected, |d| d.bg(p.ink(0.08)))
            .when(!selected, |d| d.hover(|s| s.bg(p.ink(0.05))))
            .cursor_pointer()
            .child(lead)
            .child(text)
    }

    fn volume_rows(&self, current: &Path, p: &Palette, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let os = Os::current();
        self.volumes
            .iter()
            .enumerate()
            .flat_map(|(i, v)| {
                let target = v.mount.clone();
                let middle = v.mount.clone();
                let menu_for = v.mount.clone();
                let eject_for = v.mount.clone();
                let row = Self::sidebar_row(
                    ("drive", i),
                    volume_label(v, os).into(),
                    place_tile(volume_icon(v), &volume_label(v, os)).into_any_element(),
                    drive_text(i, v, os),
                    current == v.mount,
                    p,
                )
                .debug_selector(|| format!("drive-{i}"))
                .on_click(
                    cx.listener(move |this, _, window, cx| this.go_to(target.clone(), window, cx)),
                )
                .on_aux_click(cx.listener(move |this, ev: &ClickEvent, window, cx| {
                    if ev.is_middle_click() {
                        this.open_background_tab(middle.clone(), window, cx);
                    }
                }))
                .when(ejectable(v), |row| {
                    row.on_mouse_down(
                        MouseButton::Right,
                        cx.listener(move |this, e: &MouseDownEvent, window, cx| {
                            this.open_drive_menu(menu_for.clone(), e.position, window, cx)
                        }),
                    )
                    .child(
                        div()
                            .id(("eject", i))
                            .debug_selector(|| format!("eject-{i}"))
                            .role(Role::Button)
                            .aria_label("Eject")
                            .flex()
                            .items_center()
                            .justify_center()
                            .size(px(18.0))
                            .rounded(px(4.0))
                            .hover(|s| s.bg(p.ink(0.1)))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                cx.stop_propagation();
                                this.eject_mount(eject_for.clone(), cx)
                            }))
                            .child(icon("eject", 13.0, p.text_muted)),
                    )
                });
                let row = file_drop_target(row, v.mount.clone(), cx, Self::drop_in_folder);
                let space = DiskSpace {
                    total: v.total,
                    free: v.free,
                };
                [
                    row.into_any_element(),
                    disk_usage(space, p).into_any_element(),
                ]
            })
            .collect()
    }

    fn flush_window_place(&mut self) {
        if std::mem::take(&mut self.unsaved_window_place) {
            self.settings.save();
        }
    }

    fn start_volumes(cx: &mut Context<Self>) -> Task<()> {
        cx.spawn(async move |this, cx| {
            loop {
                let volumes = cx
                    .background_executor()
                    .spawn(async { list_volumes() })
                    .await;
                let _ = this.update(cx, |ws, cx| ws.set_volumes(volumes, cx));
                cx.background_executor().timer(Duration::from_secs(5)).await;
            }
        })
    }

    fn set_volumes(&mut self, volumes: Vec<Volume>, cx: &mut Context<Self>) {
        if self.volumes != volumes {
            self.volumes = volumes;
            cx.notify();
        }
    }

    fn render_sidebar(
        &self,
        current: &Path,
        p: &Palette,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let home = home_dir();
        let favs: Vec<AnyElement> = self
            .favorites
            .paths
            .iter()
            .enumerate()
            .map(|(i, path)| {
                let (label, icon_name) = fav_look(path, &home);
                let tile = place_tile(icon_name, &label).into_any_element();
                let target = path.clone();
                let gone = path.clone();
                let middle = path.clone();
                let group = SharedString::from(format!("fav-group-{i}"));
                let item = Self::sidebar_item(
                    ("fav", i),
                    label.into(),
                    tile,
                    current == path.as_path(),
                    p,
                )
                .debug_selector(|| format!("fav-{i}"))
                .group(group.clone())
                .on_click(
                    cx.listener(move |this, _, window, cx| this.go_to(target.clone(), window, cx)),
                )
                .on_aux_click(cx.listener(move |this, ev: &ClickEvent, window, cx| {
                    if ev.is_middle_click() {
                        this.open_background_tab(middle.clone(), window, cx);
                    }
                }))
                .child(
                    div()
                        .id(("fav-remove", i))
                        .debug_selector(|| format!("fav-remove-{i}"))
                        .role(Role::Button)
                        .aria_label("Remove from favourites")
                        .flex()
                        .items_center()
                        .justify_center()
                        .size(px(18.0))
                        .rounded(px(4.0))
                        .text_size(px(14.0))
                        .text_color(p.text_muted)
                        .opacity(0.0)
                        .group_hover(group, |s| s.opacity(1.0))
                        .hover(|s| s.bg(p.ink(0.1)).text_color(p.text_strong))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            cx.stop_propagation();
                            this.remove_favorite(&gone, cx);
                        }))
                        .child("\u{00d7}"),
                );
                file_drop_target(item, path.clone(), cx, Self::drop_in_folder).into_any_element()
            })
            .collect();
        let bookmark_hint = if cfg!(target_os = "macos") {
            "Press Cmd+Shift+B to bookmark a place"
        } else {
            "Press Ctrl+Shift+B to bookmark a place"
        };
        let bookmarks: Vec<AnyElement> = self
            .bookmarks
            .list
            .iter()
            .enumerate()
            .map(|(i, b)| {
                let group = SharedString::from(format!("bookmark-group-{i}"));
                let rename_group = group.clone();
                let remove_group = group.clone();
                let exists = b.dir.is_dir();
                let item = Self::sidebar_item(
                    ("bookmark", i),
                    b.name.clone().into(),
                    icon("bookmark", 16.0, p.text_sidebar).into_any_element(),
                    false,
                    p,
                )
                .debug_selector(|| format!("bookmark-{i}"))
                .group(group)
                .when(!exists, |d| d.opacity(0.45))
                .on_click(cx.listener(move |this, _, window, cx| this.open_bookmark(i, window, cx)))
                .on_aux_click(cx.listener(move |this, ev: &ClickEvent, window, cx| {
                    if ev.is_middle_click() {
                        this.open_bookmark_in_tab(i, window, cx);
                    }
                }))
                .child(
                    div()
                        .id(("bookmark-rename", i))
                        .debug_selector(|| format!("bookmark-rename-{i}"))
                        .role(Role::Button)
                        .aria_label("Rename bookmark")
                        .flex()
                        .items_center()
                        .justify_center()
                        .size(px(18.0))
                        .rounded(px(4.0))
                        .text_color(p.text_muted)
                        .opacity(0.0)
                        .group_hover(rename_group, |s| s.opacity(1.0))
                        .hover(|s| s.bg(p.ink(0.1)).text_color(p.text_strong))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            cx.stop_propagation();
                            this.open_rename_bookmark(i, window, cx)
                        }))
                        .child(icon("pencil", 12.0, p.text_muted)),
                )
                .child(
                    div()
                        .id(("bookmark-remove", i))
                        .debug_selector(|| format!("bookmark-remove-{i}"))
                        .role(Role::Button)
                        .aria_label("Remove bookmark")
                        .flex()
                        .items_center()
                        .justify_center()
                        .size(px(18.0))
                        .rounded(px(4.0))
                        .text_size(px(14.0))
                        .text_color(p.text_muted)
                        .opacity(0.0)
                        .group_hover(remove_group, |s| s.opacity(1.0))
                        .hover(|s| s.bg(p.ink(0.1)).text_color(p.text_strong))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            cx.stop_propagation();
                            this.remove_bookmark(i, cx);
                        }))
                        .child("\u{00d7}"),
                );
                if b.item.is_none() || b.target().is_dir() {
                    file_drop_target(item, b.target(), cx, Self::drop_in_folder)
                } else {
                    item
                }
                .into_any_element()
            })
            .collect();
        let searches: Vec<AnyElement> = self
            .saved_searches
            .list
            .iter()
            .enumerate()
            .map(|(i, saved)| {
                Self::sidebar_item(
                    ("saved-search", i),
                    saved.name.clone().into(),
                    icon("search", 16.0, p.text_sidebar).into_any_element(),
                    false,
                    p,
                )
                .debug_selector(|| format!("saved-search-{i}"))
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.open_saved_search(i, true, window, cx)
                }))
                .on_mouse_down(
                    MouseButton::Right,
                    cx.listener(move |this, e: &MouseDownEvent, window, cx| {
                        this.open_search_menu(i, e.position, window, cx)
                    }),
                )
                .into_any_element()
            })
            .collect();
        let servers: Vec<AnyElement> = self
            .profiles
            .iter()
            .enumerate()
            .map(|(i, prof)| {
                let id = prof.id.clone();
                Self::sidebar_item(
                    ("server", i),
                    prof.name.clone().into(),
                    icon("server", 16.0, p.text_sidebar).into_any_element(),
                    false,
                    p,
                )
                .debug_selector(|| format!("server-{i}"))
                .on_click(cx.listener(move |this, _, w, cx| {
                    this.open_tool_with(ToolKind::Sftp, Some(id.clone()), w, cx)
                }))
                .into_any_element()
            })
            .collect();
        let tags: Vec<AnyElement> = tag_list(cx)
            .into_iter()
            .enumerate()
            .map(|(i, def)| {
                let color = def.color;
                let selector = format!("tag-{}", def.name);
                Self::sidebar_item(
                    ("tag", i),
                    def.name.clone().into(),
                    div()
                        .size(px(9.0))
                        .rounded_full()
                        .bg(hex(color))
                        .mx(px(3.5))
                        .into_any_element(),
                    false,
                    p,
                )
                .debug_selector(move || selector)
                .on_click(cx.listener(move |this, _, w, cx| this.click_tag(&def.name, w, cx)))
                .into_any_element()
            })
            .collect();
        let no_servers = servers.is_empty();

        div()
            .flex()
            .flex_col()
            .flex_none()
            .w(px(220.0))
            .h_full()
            .bg(p.bg)
            .border_r_1()
            .border_color(p.divider)
            .child(
                self.drag_region(div().id("sidebar-top"), cx)
                    .flex()
                    .items_center()
                    .justify_between()
                    .h(px(52.0))
                    .pl(px(if cfg!(target_os = "macos") {
                        TRAFFIC_LIGHTS
                    } else {
                        16.0
                    }))
                    .pr(px(16.0))
                    .child(self.brand(p))
                    .child(
                        div()
                            .id("sidebar-toggle")
                            .debug_selector(|| "sidebar-toggle".into())
                            .occlude()
                            .role(Role::Button)
                            .aria_label("Hide sidebar")
                            .flex()
                            .items_center()
                            .justify_center()
                            .size(px(28.0))
                            .rounded(px(6.0))
                            .bg(p.ink(0.04))
                            .border_1()
                            .border_color(p.ink(0.06))
                            .cursor_pointer()
                            .hover(|s| s.bg(p.ink(0.1)))
                            .on_click(cx.listener(|this, _, w, cx| {
                                this.toggle_sidebar(&ToggleSidebar, w, cx)
                            }))
                            .child(oryn_icon("sidebar-toggle", 16.0, p.text_muted)),
                    ),
            )
            .child(
                div()
                    .id("sidebar-scroll")
                    .flex_1()
                    .overflow_y_scroll()
                    .px(px(8.0))
                    .child(
                        Self::sidebar_item(
                            "sidebar-home",
                            "Home".into(),
                            place_tile("house", "Home").into_any_element(),
                            false,
                            p,
                        )
                        .debug_selector(|| "sidebar-home".into())
                        .on_click(
                            cx.listener(|this, _, w, cx| this.open_tool(ToolKind::Home, w, cx)),
                        ),
                    )
                    .child(
                        Self::sidebar_item(
                            "sidebar-trash",
                            "Trash".into(),
                            place_tile("trash", "Trash").into_any_element(),
                            false,
                            p,
                        )
                        .debug_selector(|| "sidebar-trash".into())
                        .on_click(
                            cx.listener(|this, _, w, cx| this.open_tool(ToolKind::Trash, w, cx)),
                        ),
                    )
                    .child(self.section_header(
                        "favorites",
                        "Pinned folders",
                        Some(("Add this folder to favourites", |this, w, cx| {
                            this.add_current_favorite(w, cx)
                        })),
                        p,
                        cx,
                    ))
                    .when(!self.is_collapsed("favorites"), |d| {
                        d.children(favs).when(self.favorites.paths.is_empty(), |d| {
                            d.child(Self::sidebar_hint("Press + to add this folder", p))
                        })
                    })
                    .when(self.shows_section(SidebarSection::Bookmarks), |d| {
                        d.child(self.section_header(
                            "bookmarks",
                            "Bookmarks",
                            Some(("Add a bookmark", |this, w, cx| {
                                this.add_bookmark(&AddBookmark, w, cx)
                            })),
                            p,
                            cx,
                        ))
                        .when(!self.is_collapsed("bookmarks"), |d| {
                            d.children(bookmarks)
                                .when(self.bookmarks.list.is_empty(), |d| {
                                    d.child(Self::sidebar_hint(bookmark_hint, p))
                                })
                        })
                    })
                    .when(self.shows_section(SidebarSection::Searches), |d| {
                        d.child(self.section_header(
                            "searches",
                            "Saved searches",
                            Some(("Open the search panel", |this, w, cx| {
                                this.open_tool(ToolKind::Search, w, cx)
                            })),
                            p,
                            cx,
                        ))
                        .when(!self.is_collapsed("searches"), |d| {
                            d.children(searches)
                                .when(self.saved_searches.list.is_empty(), |d| {
                                    d.child(Self::sidebar_hint(
                                        "Save a search from the search panel",
                                        p,
                                    ))
                                })
                        })
                    })
                    .child(self.section_header("locations", "Disks", None, p, cx))
                    .when(!self.is_collapsed("locations"), |d| {
                        if self.volumes.is_empty() {
                            let drive = system_drive();
                            let target = drive.path.clone();
                            d.child(
                                Self::sidebar_item(
                                    ("drive", 0usize),
                                    drive.label.into(),
                                    icon(drive.icon, 16.0, p.accent_text).into_any_element(),
                                    current == drive.path,
                                    p,
                                )
                                .debug_selector(|| "system-drive".into())
                                .on_click(cx.listener(
                                    move |this, _, window, cx| {
                                        this.go_to(target.clone(), window, cx)
                                    },
                                )),
                            )
                        } else {
                            d.children(self.volume_rows(current, p, cx))
                        }
                    })
                    .when(self.shows_section(SidebarSection::Remote), |d| {
                        d.child(self.section_header(
                            "remote",
                            "Servers",
                            Some(("Add a server", |this, w, cx| {
                                this.open_tool(ToolKind::Sftp, w, cx)
                            })),
                            p,
                            cx,
                        ))
                        .when(!self.is_collapsed("remote"), |d| {
                            d.children(servers).when(no_servers, |d| {
                                d.child(Self::sidebar_hint("No saved servers", p))
                            })
                        })
                    })
                    .when(self.shows_section(SidebarSection::Tags), |d| {
                        d.child(self.section_header(
                            "tags",
                            "Tags",
                            Some(("Tag the selection", |this, w, cx| {
                                this.open_tool(ToolKind::Tags, w, cx)
                            })),
                            p,
                            cx,
                        ))
                        .when(!self.is_collapsed("tags"), |d| d.children(tags))
                    }),
            )
    }

    fn sidebar_hint(text: &'static str, p: &Palette) -> Div {
        div()
            .px(px(12.0))
            .py(px(6.0))
            .text_size(px(12.0))
            .text_color(p.text_muted)
            .child(text)
    }

    fn brand(&self, p: &Palette) -> impl IntoElement {
        div()
            .flex()
            .items_center()
            .h(px(28.0))
            .px(px(if cfg!(target_os = "macos") {
                13.0
            } else {
                20.0
            }))
            .rounded_full()
            .bg(p.ink(0.08))
            .border_1()
            .border_color(p.ink(0.14))
            .shadow(vec![
                BoxShadow {
                    color: black_alpha(0.45),
                    offset: point(px(0.0), px(1.0)),
                    blur_radius: px(2.0),
                    spread_radius: px(0.0),
                    inset: false,
                },
                BoxShadow {
                    color: with_alpha(p.accent, 0.2),
                    offset: point(px(0.0), px(0.0)),
                    blur_radius: px(18.0),
                    spread_radius: px(0.0),
                    inset: false,
                },
            ])
            .child(
                div()
                    .text_size(px(12.0))
                    .font_weight(FontWeight::BOLD)
                    .text_color(p.ink(0.92))
                    .child("O r y n"),
            )
    }

    fn icon_button(
        id: &'static str,
        name: &'static str,
        label: impl Into<SharedString>,
        active: bool,
        p: &Palette,
    ) -> Stateful<Div> {
        let label = label.into();
        let button = div()
            .id(id)
            .debug_selector(|| format!("btn-{id}"))
            .occlude()
            .role(Role::Button)
            .tooltip(tip(label.clone()))
            .aria_label(label);
        Self::button_face(button, name, active, p)
    }

    fn button_face(
        button: Stateful<Div>,
        name: &'static str,
        active: bool,
        p: &Palette,
    ) -> Stateful<Div> {
        button
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .size(px(32.0))
            .rounded(px(6.0))
            .border_1()
            .cursor_pointer()
            .when(active, |d| {
                d.bg(p.accent_soft).border_color(with_alpha(p.accent, 0.4))
            })
            .when(!active, |d| {
                d.bg(p.ink(0.06))
                    .border_color(p.control_border)
                    .hover(|s| s.bg(p.ink(0.12)))
            })
            .child(oryn_icon(
                name,
                15.0,
                if active {
                    p.text_strong
                } else {
                    p.text_secondary
                },
            ))
    }

    fn header_room(&self, width: f32, cx: &App) -> f32 {
        let flat = self.active_pane().read(cx).is_flat();
        let optional = [
            self.shows_button(ToolbarButton::Sync, self.sync.is_some()),
            self.shows_button(ToolbarButton::Flat, flat),
            self.shows_button(ToolbarButton::Remote, false),
            self.shows_button(ToolbarButton::Shelf, self.show_shelf),
        ];
        let buttons = 4 + optional.iter().filter(|on| **on).count();
        let right = buttons as f32 * 38.0;
        let update = if self.update.is_some() { 150.0 } else { 0.0 };
        let caption = if self.chrome.shows_captions() {
            120.0
        } else {
            0.0
        };
        let left = if self.sidebar {
            220.0 + 20.0
        } else {
            TRAFFIC_LIGHTS + 140.0
        };
        width - left - 20.0 - 16.0 * 3.0 - 24.0 - TAB_ROOM - right - update - caption
    }

    fn render_header(
        &self,
        narrow: bool,
        inline_tools: bool,
        p: &Palette,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let caption = self.chrome.shows_captions();
        let flat = self.active_pane().read(cx).is_flat();
        div()
            .id("header")
            .flex()
            .flex_none()
            .items_center()
            .gap(px(16.0))
            .h(px(52.0))
            .pl(px(if !self.sidebar && cfg!(target_os = "macos") {
                TRAFFIC_LIGHTS
            } else {
                20.0
            }))
            .pr(px(if caption { 8.0 } else { 20.0 }))
            .when(!self.sidebar, |d| {
                d.child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(10.0))
                        .child(self.brand(p))
                        .child(
                            div()
                                .id("sidebar-show")
                                .debug_selector(|| "sidebar-show".into())
                                .occlude()
                                .role(Role::Button)
                                .aria_label("Show sidebar")
                                .flex()
                                .items_center()
                                .justify_center()
                                .size(px(28.0))
                                .rounded(px(6.0))
                                .bg(p.ink(0.04))
                                .border_1()
                                .border_color(p.ink(0.06))
                                .cursor_pointer()
                                .on_click(cx.listener(|this, _, w, cx| {
                                    this.toggle_sidebar(&ToggleSidebar, w, cx)
                                }))
                                .child(oryn_icon("sidebar-toggle", 16.0, p.text_muted)),
                        ),
                )
            })
            .when(inline_tools, |d| d.child(self.render_toolbar(p, cx)))
            .child(
                self.drag_region(header_drag(), cx)
                    .flex_1()
                    .min_w(px(24.0))
                    .self_stretch(),
            )
            .child(self.render_tabs(p, cx))
            .when_some(self.update.clone(), |d, rel| {
                d.child(
                    div()
                        .id("update-pill")
                        .debug_selector(|| "update-pill".into())
                        .occlude()
                        .role(Role::Button)
                        .aria_label(format!("Update to Oryn {}", rel.version))
                        .flex()
                        .items_center()
                        .gap(px(6.0))
                        .h(px(26.0))
                        .px(px(10.0))
                        .rounded(px(13.0))
                        .bg(with_alpha(p.accent, 0.18))
                        .border_1()
                        .border_color(with_alpha(p.accent, 0.5))
                        .text_size(px(12.0))
                        .text_color(p.text_strong)
                        .cursor_pointer()
                        .hover(|s| s.bg(with_alpha(p.accent, 0.28)))
                        .on_click(cx.listener(|this, _, w, cx| this.offer_update(w, cx)))
                        .child(icon("download", 13.0, p.accent))
                        .child(format!("Update {}", rel.version)),
                )
            })
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.0))
                    .child(
                        Self::icon_button("add-tab", "add-tab", "New tab", false, p)
                            .on_click(cx.listener(|this, _, w, cx| this.new_tab(&NewTab, w, cx))),
                    )
                    .when(
                        self.shows_button(ToolbarButton::Sync, self.sync.is_some()),
                        |d| {
                            d.child(
                                Self::icon_button(
                                    "sync-toggle",
                                    "sync-toggle",
                                    "Sync browsing",
                                    self.sync.is_some(),
                                    p,
                                )
                                .on_click(cx.listener(
                                    |this, _, w, cx| this.toggle_sync(&ToggleSyncBrowsing, w, cx),
                                )),
                            )
                        },
                    )
                    .child(
                        Self::icon_button(
                            "pane-toggle",
                            "pane-toggle",
                            "Toggle dual pane",
                            self.dual,
                            p,
                        )
                        .on_click(
                            cx.listener(|this, _, w, cx| this.toggle_panes(&TogglePanes, w, cx)),
                        ),
                    )
                    .when(self.shows_button(ToolbarButton::Flat, flat), |d| {
                        d.child(
                            Self::icon_button("flat", "flat", "Flat view", flat, p).on_click(
                                cx.listener(|this, _, w, cx| {
                                    this.toggle_flat_view(&ToggleFlatView, w, cx)
                                }),
                            ),
                        )
                    })
                    .when(
                        !narrow && self.shows_button(ToolbarButton::Remote, false),
                        |d| {
                            d.child(
                                Self::icon_button("remote", "remote", "Remote servers", false, p)
                                    .on_click(cx.listener(|this, _, w, cx| {
                                        this.open_tool(ToolKind::Sftp, w, cx)
                                    })),
                            )
                        },
                    )
                    .when(!narrow, |d| {
                        d.child(
                            Self::icon_button(
                                "terminal",
                                "terminal",
                                "Toggle terminal",
                                self.show_terminal,
                                p,
                            )
                            .on_click(cx.listener(|this, _, w, cx| {
                                this.toggle_terminal(&ToggleTerminal, w, cx)
                            })),
                        )
                    })
                    .when(
                        self.shows_button(ToolbarButton::Shelf, self.show_shelf),
                        |d| {
                            d.child(
                                Self::icon_button(
                                    "shelf",
                                    "shelf",
                                    "Toggle Shelf",
                                    self.show_shelf,
                                    p,
                                )
                                .on_click(cx.listener(
                                    |this, _, w, cx| this.toggle_shelf(&ToggleShelf, w, cx),
                                )),
                            )
                        },
                    )
                    .child(
                        Self::icon_button("settings", "settings", "Settings", false, p).on_click(
                            cx.listener(|this, _, w, cx| this.open_settings(&OpenSettings, w, cx)),
                        ),
                    ),
            )
            .when(caption, |d| {
                d.child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(2.0))
                        .child(div().w(px(1.0)).h(px(20.0)).mr(px(6.0)).bg(p.ink(0.1)))
                        .child(self.caption("win-min", WindowControlArea::Min, cx))
                        .child(self.caption("win-max", WindowControlArea::Max, cx))
                        .child(self.caption("win-close", WindowControlArea::Close, cx)),
                )
            })
    }

    fn render_tabs(&self, p: &Palette, cx: &mut Context<Self>) -> impl IntoElement {
        let side = self.active;
        let many = self.tabs[side].len() > 1;
        let tabs = self.tabs[side].iter().enumerate().map(|(ix, pane)| {
            let active = ix == self.tab_ix[side];
            let pane = pane.read(cx);
            let pinned = pane.pinned.is_some();
            let name = match &pane.pinned {
                Some(home) => SharedString::from(oryn_core::pinned_tabs::short_name(
                    &FilePane::title_of(home),
                )),
                None => pane.title(),
            };
            let full = pane.path.display().to_string();
            let fg = if active {
                p.text_strong
            } else {
                p.tab_inactive
            };
            div()
                .id(("tab", ix))
                .debug_selector(move || {
                    if pinned {
                        format!("tab-pinned-{ix}")
                    } else {
                        format!("tab-{ix}")
                    }
                })
                .occlude()
                .role(Role::Tab)
                .aria_label(SharedString::from(full))
                .aria_selected(active)
                .flex()
                .items_center()
                .gap(px(7.0))
                .max_w(px(200.0))
                .px(px(12.0))
                .py(px(5.0))
                .rounded(px(6.0))
                .border_1()
                .text_size(px(14.0))
                .text_color(fg)
                .cursor_pointer()
                .when(active, |d| {
                    d.bg(p.accent_soft)
                        .border_color(with_alpha(p.accent, 0.4))
                        .font_weight(FontWeight::SEMIBOLD)
                })
                .when(!active, |d| {
                    d.bg(p.ink(0.05))
                        .border_color(p.control_border)
                        .font_weight(FontWeight::MEDIUM)
                        .hover(|s| s.bg(p.ink(0.1)).text_color(p.text_strong))
                })
                .on_click(cx.listener(move |this, _, w, cx| this.select_tab(side, ix, w, cx)))
                .on_aux_click(cx.listener(move |this, ev: &ClickEvent, w, cx| {
                    if ev.is_middle_click() {
                        this.close_tab_at(side, ix, w, cx);
                    }
                }))
                .on_mouse_down(
                    MouseButton::Right,
                    cx.listener(move |this, e: &MouseDownEvent, w, cx| {
                        this.select_tab(side, ix, w, cx);
                        this.open_tab_menu(e.position, w, cx);
                    }),
                )
                .child(icon("folder", 13.0, fg))
                .child(div().min_w_0().truncate().child(name))
                .when(many && !pinned, |d| {
                    d.child(
                        div()
                            .id(("tab-close", ix))
                            .role(Role::Button)
                            .aria_label("Close tab")
                            .flex()
                            .items_center()
                            .justify_center()
                            .size(px(15.0))
                            .ml(px(2.0))
                            .rounded_full()
                            .text_size(px(14.0))
                            .opacity(0.6)
                            .hover(|s| s.opacity(1.0).bg(black_alpha(0.25)))
                            .on_click(cx.listener(move |this, _, w, cx| {
                                cx.stop_propagation();
                                this.close_tab_at(side, ix, w, cx);
                            }))
                            .child("\u{00d7}"),
                    )
                })
        });
        div()
            .id("tabs")
            .role(Role::TabList)
            .aria_label("Tabs")
            .flex()
            .items_center()
            .gap(px(4.0))
            .min_w_0()
            .overflow_hidden()
            .children(tabs)
    }

    fn tool(
        id: &'static str,
        name: &'static str,
        aria: &'static str,
        active: bool,
        p: &Palette,
    ) -> Stateful<Div> {
        let button = div()
            .id(id)
            .debug_selector(|| format!("tool-{id}"))
            .role(Role::Button)
            .aria_label(aria)
            .tooltip(tip(aria));
        Self::button_face(button, name, active, p)
    }

    fn group() -> Div {
        div().flex().flex_none().items_center().gap(px(6.0))
    }

    fn render_toolbar(&self, p: &Palette, cx: &mut Context<Self>) -> Stateful<Div> {
        let view = self.active_pane().read(cx).view;
        let typed = !self.active_pane().read(cx).picked_types().is_empty();
        let (back, fwd) = {
            let a = self.active_pane().read(cx);
            (a.can_go_back(), a.can_go_forward())
        };
        div()
            .id("toolbar")
            .role(Role::Toolbar)
            .aria_label("Action toolbar")
            .flex()
            .flex_none()
            .items_center()
            .flex_wrap()
            .min_w_0()
            .gap_x(px(10.0))
            .gap_y(px(4.0))
            .child(
                Self::group()
                    .child(
                        self.history_button(
                            Self::tool("back", "nav-back", "Back", false, p),
                            true,
                            cx,
                        )
                        .when(!back, |d| d.opacity(0.45))
                        .on_click(cx.listener(|this, _, w, cx| {
                            this.with_pane(w, cx, |p, cx| p.go_back(cx))
                        })),
                    )
                    .child(
                        self.history_button(
                            Self::tool("forward", "nav-forward", "Forward", false, p),
                            false,
                            cx,
                        )
                        .when(!fwd, |d| d.opacity(0.45))
                        .on_click(cx.listener(|this, _, w, cx| {
                            this.with_pane(w, cx, |p, cx| p.go_forward(cx))
                        })),
                    )
                    .child(
                        Self::tool("up", "nav-up", "Parent folder", false, p).on_click(
                            cx.listener(|this, _, w, cx| {
                                this.with_pane(w, cx, |p, cx| p.go_parent(cx))
                            }),
                        ),
                    ),
            )
            .child(
                Self::group()
                    .child(
                        Self::tool("new-file", "new-file", "New file", false, p)
                            .on_click(cx.listener(|this, _, w, cx| this.new_file(&NewFile, w, cx))),
                    )
                    .child(
                        Self::tool("new-folder", "new-folder", "New folder", false, p).on_click(
                            cx.listener(|this, _, w, cx| this.new_folder(&NewFolder, w, cx)),
                        ),
                    )
                    .child(Self::tool("rename", "rename", "Rename", false, p).on_click(
                        cx.listener(|this, _, w, cx| this.rename_item(&RenameItem, w, cx)),
                    ))
                    .child(
                        Self::tool("duplicate", "duplicate", "Duplicate", false, p).on_click(
                            cx.listener(|this, _, w, cx| {
                                this.duplicate_items(&DuplicateItems, w, cx)
                            }),
                        ),
                    )
                    .child(Self::tool("delete", "delete", "Delete", false, p).on_click(
                        cx.listener(|this, _, w, cx| this.delete_items(&DeleteItems, w, cx)),
                    ))
                    .child(
                        Self::tool("preview", "preview", "Preview", false, p).on_click(
                            cx.listener(|this, _, w, cx| this.quick_look(&QuickLook, w, cx)),
                        ),
                    ),
            )
            .child(
                Self::group()
                    .child(
                        Self::tool(
                            "view-list",
                            "view-list",
                            "List view",
                            view == ViewMode::List,
                            p,
                        )
                        .on_click(
                            cx.listener(|this, _, w, cx| this.set_view(ViewMode::List, w, cx)),
                        ),
                    )
                    .child(
                        Self::tool(
                            "view-grid",
                            "view-grid",
                            "Grid view",
                            view == ViewMode::Grid,
                            p,
                        )
                        .on_click(
                            cx.listener(|this, _, w, cx| this.set_view(ViewMode::Grid, w, cx)),
                        ),
                    )
                    .child(
                        Self::tool(
                            "view-columns",
                            "view-columns",
                            "Columns view",
                            view == ViewMode::Columns,
                            p,
                        )
                        .on_click(
                            cx.listener(|this, _, w, cx| this.set_view(ViewMode::Columns, w, cx)),
                        ),
                    )
                    .child(
                        Self::tool("file-types", "filter", "File types", typed, p).on_click(
                            cx.listener(|this, ev: &ClickEvent, w, cx| {
                                let at = ev.position();
                                let at = point(at.x, at.y + px(14.0));
                                this.open_type_menu(at, w, cx)
                            }),
                        ),
                    )
                    .child(
                        Self::tool(
                            "preview-panel",
                            "preview-panel",
                            "Preview panel",
                            self.preview_panel,
                            p,
                        )
                        .on_click(cx.listener(|this, _, w, cx| {
                            this.toggle_preview_panel(&TogglePreviewPanel, w, cx)
                        })),
                    ),
            )
            .child(
                Self::group().child(
                    Self::tool(
                        "more",
                        "more",
                        "More options",
                        self.menu.as_ref().is_some_and(|m| m.more),
                        p,
                    )
                    .on_click(cx.listener(|this, ev: &ClickEvent, w, cx| {
                        let at = ev.position();
                        let at = point(at.x - px(200.0), at.y + px(14.0));
                        this.open_more_menu(at, w, cx)
                    })),
                ),
            )
    }

    fn render_nav_bar(&self, path: &Path, p: &Palette, cx: &mut Context<Self>) -> impl IntoElement {
        let armed_target = self
            .active_pane()
            .read(cx)
            .spring_target()
            .map(Path::to_path_buf);
        let crumbs = crumbs(path, &home_dir(), system_drive().label);
        let last = crumbs.len().saturating_sub(1);
        let children = crumbs.into_iter().enumerate().map(|(i, (label, target))| {
            let is_last = i == last;
            let armed = armed_target.as_deref() == Some(target.as_path());
            let watch = target.clone();
            crumb_item()
                .debug_selector(move || format!("crumb-item-{i}"))
                .when(i > 0, |d| {
                    d.child(
                        div()
                            .flex_none()
                            .mx(px(2.0))
                            .text_size(px(12.0))
                            .text_color(p.text_faint)
                            .child("\u{203a}"),
                    )
                })
                .child(
                    crumb_link(i, &label)
                        .relative()
                        .min_w_0()
                        .truncate()
                        .px(px(6.0))
                        .py(px(2.0))
                        .rounded(px(4.0))
                        .text_size(px(14.0))
                        .when(is_last, |d| {
                            d.text_color(p.text_strong)
                                .font_weight(FontWeight::SEMIBOLD)
                        })
                        .when(!is_last, |d| d.text_color(p.text_crumb))
                        .cursor_pointer()
                        .hover(|s| s.bg(p.ink(0.08)).text_color(p.text_strong))
                        .when(!is_last, |d| {
                            d.on_drag_move::<DragItem>(cx.listener(
                                move |this, ev: &DragMoveEvent<DragItem>, _, cx| {
                                    let inside = ev.bounds.contains(&ev.event.position);
                                    this.spring_crumb(&watch, inside, cx);
                                },
                            ))
                        })
                        .when(armed, |d| {
                            d.child(spring_pulse(&format!("crumb-{i}"), p.accent))
                        })
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.go_to(target.clone(), window, cx)
                        }))
                        .child(label),
                )
                .into_any_element()
        });
        let mut crumb_row: Vec<AnyElement> = children.collect();
        crumb_row.reverse();
        div()
            .flex()
            .flex_none()
            .items_center()
            .gap(px(10.0))
            .px(px(18.0))
            .pb(px(8.0))
            .h(px(38.0))
            .child(
                div()
                    .flex()
                    .flex_1()
                    .min_w_0()
                    .items_center()
                    .h(px(30.0))
                    .px(px(12.0))
                    .rounded_full()
                    .bg(p.ink(0.04))
                    .border_1()
                    .border_color(p.card_border)
                    .overflow_hidden()
                    .child(
                        div()
                            .debug_selector(|| "crumbs".into())
                            .flex()
                            .flex_row_reverse()
                            .flex_wrap()
                            .justify_start()
                            .flex_1()
                            .min_w_0()
                            .h(px(CRUMB_HEIGHT))
                            .overflow_hidden()
                            .children(crumb_row)
                            .child(crumb_item().pr(px(4.0)).child(icon(
                                "folder",
                                13.0,
                                p.text_muted,
                            ))),
                    )
                    .child(
                        div()
                            .id("path-edit")
                            .debug_selector(|| "path-edit".into())
                            .role(Role::Button)
                            .aria_label("Type a path")
                            .flex()
                            .flex_none()
                            .items_center()
                            .justify_center()
                            .size(px(22.0))
                            .rounded(px(4.0))
                            .cursor_pointer()
                            .hover(|s| s.bg(p.ink(0.08)))
                            .on_click(
                                cx.listener(|this, _, w, cx| this.go_to_path(&GoToPath, w, cx)),
                            )
                            .child(oryn_icon("rename", 12.0, p.icon_dim)),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .gap(px(8.0))
                    .w(px(250.0))
                    .h(px(30.0))
                    .pl(px(12.0))
                    .pr(px(10.0))
                    .rounded_full()
                    .bg(p.control)
                    .border_1()
                    .border_color(p.control_border)
                    .relative()
                    .capture_key_down(cx.listener(|this, ev: &KeyDownEvent, w, cx| {
                        if this.instant_key(ev, w, cx) {
                            cx.stop_propagation();
                        }
                    }))
                    .children(self.render_instant(p, cx))
                    .child(oryn_icon("search", 14.0, p.text_muted))
                    .child(
                        div().flex_1().min_w_0().text_size(px(14.0)).child(
                            Input::new(&self.search)
                                .appearance(false)
                                .text_size(px(14.0))
                                .text_color(p.text),
                        ),
                    )
                    .when(!self.search.read(cx).value().is_empty(), |d| {
                        d.child(
                            div()
                                .id("filter-clear")
                                .debug_selector(|| "filter-clear".into())
                                .role(Role::Button)
                                .aria_label("Clear the filter")
                                .flex()
                                .items_center()
                                .justify_center()
                                .size(px(18.0))
                                .rounded_full()
                                .text_size(px(14.0))
                                .text_color(p.text_muted)
                                .cursor_pointer()
                                .hover(|s| s.bg(p.ink(0.1)).text_color(p.text_strong))
                                .on_click(cx.listener(|this, _, w, cx| this.clear_filter(w, cx)))
                                .child("\u{00d7}"),
                        )
                    }),
            )
    }

    pub(crate) fn status_text(&self, cx: &App) -> String {
        let pane = self.active_pane().read(cx);
        let (n, bytes) = pane.marked_summary();
        let (total, total_bytes) = pane.totals();
        let note = pane.flat_note();
        if let Some(notice) = &pane.notice {
            notice.to_string()
        } else if n > 0 {
            format!("{n} of {total} selected ({}){note}", fmt_size(Some(bytes)))
        } else {
            let count = match pane.type_filter_total() {
                Some(all) if all != 1 => format!("{total} of {all} items"),
                _ => plural(total, "item"),
            };
            format!("{count} \u{2014} {}{note}", fmt_size(Some(total_bytes)))
        }
    }

    fn render_status(&self, p: &Palette, cx: &mut Context<Self>) -> impl IntoElement {
        let left = self.status_text(cx);
        let pane = self.active_pane().read(cx);
        let path = pane.path.display().to_string();
        div()
            .flex()
            .flex_none()
            .items_center()
            .gap(px(12.0))
            .h(px(28.0))
            .px(px(18.0))
            .border_t_1()
            .border_color(p.divider)
            .bg(p.bg)
            .text_size(px(12.0))
            .text_color(p.text_muted)
            .child(
                div().flex_1().min_w_0().child(
                    div()
                        .truncate()
                        .debug_selector(|| "status-left".into())
                        .child(left),
                ),
            )
            .child(
                div()
                    .id("status-term")
                    .debug_selector(|| "status-term".into())
                    .flex_none()
                    .role(Role::Button)
                    .aria_label("Toggle terminal")
                    .flex()
                    .items_center()
                    .gap(px(5.0))
                    .px(px(10.0))
                    .py(px(2.0))
                    .rounded(px(12.0))
                    .bg(p.ink(0.06))
                    .border_1()
                    .border_color(p.control_border)
                    .text_size(px(12.0))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(p.text_sidebar)
                    .cursor_pointer()
                    .hover(|s| s.bg(p.ink(0.12)).text_color(p.text_strong))
                    .on_click(
                        cx.listener(|this, _, w, cx| this.toggle_terminal(&ToggleTerminal, w, cx)),
                    )
                    .child(oryn_icon("status-terminal", 12.0, p.text_sidebar))
                    .child("Terminal"),
            )
            .child(
                div()
                    .flex_1()
                    .flex()
                    .justify_end()
                    .min_w_0()
                    .text_color(p.text_dim)
                    .child(
                        div()
                            .truncate()
                            .debug_selector(|| "status-path".into())
                            .child(path),
                    ),
            )
    }
}

impl Render for Workspace {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        gpui_kit::component::window_border().child(self.render_root(window, cx))
    }
}

impl Workspace {
    fn render_root(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Stateful<Div> {
        for i in 0..2 {
            if self.pane(i).read(cx).focus.contains_focused(window, cx) {
                self.active = i;
            }
        }
        let p = palette(cx);
        let width = crate::scale::logical(window.viewport_size().width.as_f32());
        let narrow = width < NARROW_HEADER;
        let inline_tools = self.header_room(width, cx) >= TOOLBAR_WIDTH;
        let (title, path) = {
            let a = self.active_pane().read(cx);
            (a.title(), a.path.clone())
        };
        if self.placeholder_for != title {
            self.placeholder_for = title.clone();
            let ph = format!("Search {title}\u{2026}");
            self.search
                .update(cx, |s, cx| s.set_placeholder(ph, window, cx));
        }
        let terminal = self.show_terminal.then(|| self.terminal.clone()).flatten();
        let show_preview = self.preview_panel
            && oryn_core::ui::preview::fits(
                crate::scale::logical(window.viewport_size().width.as_f32()),
                self.sidebar,
                1 + usize::from(self.dual),
            );
        let active = self.active;
        for i in 0..2 {
            for (ix, pane) in self.tabs[i].clone().into_iter().enumerate() {
                let on = show_preview && i == active && ix == self.tab_ix[i];
                pane.update(cx, |p, cx| p.set_preview_shown(on, cx));
            }
        }
        for i in 0..2 {
            let bar = self.settings.selection_bar && i == active;
            self.pane(i)
                .clone()
                .update(cx, |p, cx| p.set_selection_bar(bar, cx));
        }

        div()
            .id("workspace")
            .key_context("Workspace")
            .role(Role::Application)
            .aria_label("Oryn")
            .capture_any_mouse_up(cx.listener(|this, _, _, cx| this.end_spring(cx)))
            .on_drag_move::<DragItem>(cx.listener(Self::drag_left_window))
            .on_mouse_down(
                MouseButton::Navigate(NavigationDirection::Back),
                cx.listener(|this, _: &MouseDownEvent, w, cx| this.navigate_history(false, w, cx)),
            )
            .on_mouse_down(
                MouseButton::Navigate(NavigationDirection::Forward),
                cx.listener(|this, _: &MouseDownEvent, w, cx| this.navigate_history(true, w, cx)),
            )
            .on_action(cx.listener(Self::switch_pane))
            .on_action(cx.listener(Self::toggle_panes))
            .on_action(
                cx.listener(|this, _: &ViewList, w, cx| this.set_view(ViewMode::List, w, cx)),
            )
            .on_action(cx.listener(Self::reset_folder_view))
            .on_action(cx.listener(Self::calculate_folder_sizes))
            .on_action(cx.listener(Self::toggle_flat_view))
            .on_action(cx.listener(|this, _: &ToggleDimensionsColumn, w, cx| {
                this.toggle_media_column(MediaColumn::Dimensions, w, cx)
            }))
            .on_action(cx.listener(|this, _: &ToggleLengthColumn, w, cx| {
                this.toggle_media_column(MediaColumn::Length, w, cx)
            }))
            .on_action(cx.listener(|this, _: &ToggleTypeFolders, w, cx| {
                this.pick_type(Some(FileType::Folders), w, cx)
            }))
            .on_action(cx.listener(|this, _: &ToggleTypeImages, w, cx| {
                this.pick_type(Some(FileType::Images), w, cx)
            }))
            .on_action(cx.listener(|this, _: &ToggleTypeVideos, w, cx| {
                this.pick_type(Some(FileType::Videos), w, cx)
            }))
            .on_action(cx.listener(|this, _: &ToggleTypeAudio, w, cx| {
                this.pick_type(Some(FileType::Audio), w, cx)
            }))
            .on_action(cx.listener(|this, _: &ToggleTypeDocuments, w, cx| {
                this.pick_type(Some(FileType::Documents), w, cx)
            }))
            .on_action(cx.listener(|this, _: &ToggleTypeArchives, w, cx| {
                this.pick_type(Some(FileType::Archives), w, cx)
            }))
            .on_action(cx.listener(|this, _: &ToggleTypeCode, w, cx| {
                this.pick_type(Some(FileType::Code), w, cx)
            }))
            .on_action(cx.listener(|this, _: &ClearTypeFilters, w, cx| this.pick_type(None, w, cx)))
            .on_action(
                cx.listener(|this, _: &ViewGrid, w, cx| this.set_view(ViewMode::Grid, w, cx)),
            )
            .on_action(
                cx.listener(|this, _: &ViewColumns, w, cx| this.set_view(ViewMode::Columns, w, cx)),
            )
            .on_action(cx.listener(Self::new_tab))
            .on_action(cx.listener(Self::open_in_new_tab))
            .on_action(cx.listener(Self::close_tab))
            .on_action(cx.listener(Self::close_other_tabs))
            .on_action(cx.listener(Self::close_tabs_to_the_right))
            .on_action(cx.listener(Self::pin_tab))
            .on_action(cx.listener(Self::unpin_tab))
            .on_action(cx.listener(Self::back_to_pinned_folder))
            .on_action(cx.listener(Self::next_tab))
            .on_action(cx.listener(Self::prev_tab))
            .on_action(cx.listener(Self::toggle_sidebar))
            .on_action(cx.listener(|this, _: &ScaleUp, w, cx| this.step_scale(1, w, cx)))
            .on_action(cx.listener(|this, _: &ScaleDown, w, cx| this.step_scale(-1, w, cx)))
            .on_action(cx.listener(Self::reset_scale))
            .on_action(cx.listener(Self::toggle_preview_panel))
            .on_action(cx.listener(Self::toggle_terminal))
            .on_action(cx.listener(Self::reopen_closed_tab))
            .on_action(cx.listener(Self::toggle_shelf))
            .on_action(cx.listener(Self::eject_drive))
            .on_action(cx.listener(Self::add_to_shelf))
            .on_action(cx.listener(Self::copy_shelf_here))
            .on_action(cx.listener(Self::move_shelf_here))
            .on_action(cx.listener(Self::focus_search))
            .on_action(cx.listener(Self::cycle_tray))
            .on_action(cx.listener(|this, _: &SelectByMask, w, cx| this.open_mask(true, w, cx)))
            .on_action(cx.listener(|this, _: &DeselectByMask, w, cx| this.open_mask(false, w, cx)))
            .on_action(cx.listener(Self::rename_item))
            .on_action(cx.listener(Self::copy_to_other))
            .on_action(cx.listener(Self::move_to_other))
            .on_action(cx.listener(Self::duplicate_items))
            .on_action(cx.listener(Self::make_link))
            .on_action(cx.listener(Self::set_date))
            .on_action(cx.listener(Self::show_link_target))
            .on_action(cx.listener(Self::compress_zip))
            .on_action(cx.listener(Self::compress_zip_with_password))
            .on_action(cx.listener(Self::compress_as))
            .on_action(cx.listener(Self::encrypt_files))
            .on_action(cx.listener(Self::decrypt_files))
            .on_action(cx.listener(Self::extract_here))
            .on_action(cx.listener(Self::split_file))
            .on_action(cx.listener(Self::convert_pictures))
            .on_action(cx.listener(Self::join_files))
            .on_action(cx.listener(Self::new_folder))
            .on_action(cx.listener(Self::new_folder_with_selection))
            .on_action(cx.listener(Self::new_file))
            .on_action(cx.listener(Self::undo))
            .on_action(cx.listener(Self::redo))
            .on_action(cx.listener(Self::delete_items))
            .on_action(cx.listener(Self::delete_permanently))
            .on_action(cx.listener(Self::refresh_panes))
            .on_action(cx.listener(Self::copy_path))
            .on_action(cx.listener(Self::copy_contents))
            .on_action(cx.listener(Self::pick_path_format))
            .on_action(cx.listener(Self::copy_path_as_name))
            .on_action(cx.listener(Self::copy_path_as_stem))
            .on_action(cx.listener(Self::copy_path_as_parent))
            .on_action(cx.listener(Self::copy_path_as_quoted))
            .on_action(cx.listener(Self::copy_path_as_shell))
            .on_action(cx.listener(Self::copy_path_as_posix))
            .on_action(cx.listener(Self::copy_path_as_windows))
            .on_action(cx.listener(Self::copy_path_as_url))
            .on_action(cx.listener(Self::copy_path_as_relative))
            .on_action(cx.listener(Self::open_context_menu))
            .on_action(cx.listener(Self::open_batch_rename))
            .on_action(cx.listener(Self::open_palette))
            .on_action(cx.listener(Self::open_settings))
            .on_action(cx.listener(Self::quick_look))
            .on_action(
                cx.listener(|this, _: &ShowSearch, w, cx| this.open_tool(ToolKind::Search, w, cx)),
            )
            .on_action(
                cx.listener(|this, _: &ShowReplace, w, cx| {
                    this.open_tool(ToolKind::Replace, w, cx)
                }),
            )
            .on_action(cx.listener(|this, _: &ShowGit, w, cx| this.open_tool(ToolKind::Git, w, cx)))
            .on_action(cx.listener(|this, _: &ShowFileHistory, w, cx| {
                this.open_tool(ToolKind::FileHistory, w, cx)
            }))
            .on_action(
                cx.listener(|this, _: &ShowCompare, w, cx| {
                    this.open_tool(ToolKind::Compare, w, cx)
                }),
            )
            .on_action(cx.listener(|this, _: &ShowDuplicates, w, cx| {
                this.open_tool(ToolKind::Duplicates, w, cx)
            }))
            .on_action(cx.listener(|this, _: &ShowEmptyFolders, w, cx| {
                this.open_tool(ToolKind::EmptyFolders, w, cx)
            }))
            .on_action(cx.listener(|this, _: &ShowChecksums, w, cx| {
                this.open_tool(ToolKind::Checksum, w, cx)
            }))
            .on_action(
                cx.listener(|this, _: &ShowDiskSpace, w, cx| this.open_tool(ToolKind::Disk, w, cx)),
            )
            .on_action(
                cx.listener(|this, _: &ShowStats, w, cx| this.open_tool(ToolKind::Stats, w, cx)),
            )
            .on_action(
                cx.listener(|this, _: &ShowHome, w, cx| this.open_tool(ToolKind::Home, w, cx)),
            )
            .on_action(
                cx.listener(|this, _: &ShowTrash, w, cx| this.open_tool(ToolKind::Trash, w, cx)),
            )
            .on_action(
                cx.listener(|this, _: &ShowTags, w, cx| this.open_tool(ToolKind::Tags, w, cx)),
            )
            .on_action(
                cx.listener(|this, _: &ShowSftp, w, cx| this.open_tool(ToolKind::Sftp, w, cx)),
            )
            .on_action(cx.listener(|this, _: &Quit, w, cx| this.request_quit(w, cx)))
            .on_action(cx.listener(Self::add_favorite))
            .on_action(cx.listener(Self::add_bookmark))
            .on_action(cx.listener(Self::rename_saved_search))
            .on_action(cx.listener(Self::edit_saved_search))
            .on_action(cx.listener(Self::remove_saved_search))
            .on_action(cx.listener(Self::toggle_current_favorite))
            .on_action(cx.listener(Self::toggle_hidden))
            .on_action(cx.listener(|this, _: &SortByName, w, cx| {
                this.sort_active(oryn_core::ui::arrange::SortField::Name, w, cx)
            }))
            .on_action(cx.listener(|this, _: &SortByDate, w, cx| {
                this.sort_active(oryn_core::ui::arrange::SortField::Date, w, cx)
            }))
            .on_action(cx.listener(|this, _: &SortBySize, w, cx| {
                this.sort_active(oryn_core::ui::arrange::SortField::Size, w, cx)
            }))
            .on_action(cx.listener(Self::show_properties))
            .on_action(cx.listener(Self::open_in_terminal))
            .on_action(cx.listener(Self::open_with))
            .on_action(cx.listener(Self::open_in_editor))
            .on_action(cx.listener(Self::set_editor))
            .on_action(cx.listener(Self::swap_panes))
            .on_action(cx.listener(Self::toggle_sync))
            .on_action(cx.listener(Self::cut_items))
            .on_action(cx.listener(Self::copy_items))
            .on_action(cx.listener(Self::paste_items))
            .on_action(cx.listener(Self::paste_as_file))
            .on_action(cx.listener(Self::go_to_path))
            .on_action(cx.listener(Self::open_jump))
            .on_action(cx.listener(Self::go_back_to))
            .on_action(cx.listener(Self::go_forward_to))
            .on_action(cx.listener(Self::clear_folder_history))
            .on_action(cx.listener(Self::run_command))
            .on_action(cx.listener(Self::stop_command))
            .flex()
            .size_full()
            .bg(p.bg)
            .font_family(ui_font())
            .text_color(p.text)
            .when(self.sidebar, |d| {
                d.child(self.render_sidebar(&path, &p, cx))
            })
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .child(self.render_header(narrow, inline_tools, &p, cx))
                    .when(!inline_tools, |d| {
                        d.child(
                            self.render_toolbar(&p, cx)
                                .min_h(px(46.0))
                                .py(px(9.0))
                                .px(px(18.0)),
                        )
                    })
                    .child(self.render_nav_bar(&path, &p, cx))
                    .child(
                        div()
                            .flex()
                            .flex_1()
                            .min_h_0()
                            .gap(px(12.0))
                            .px(px(16.0))
                            .pb(px(12.0))
                            .child(self.pane(0).clone())
                            .when(self.dual, |d| d.child(self.pane(1).clone()))
                            .when(show_preview, |d| {
                                d.child(self.active_pane().read(cx).render_preview_panel(&p, cx))
                            }),
                    )
                    .when_some(terminal, |d, t| {
                        d.child(
                            div()
                                .flex_none()
                                .h(px(250.0))
                                .mx(px(16.0))
                                .mb(px(12.0))
                                .rounded(px(10.0))
                                .border_1()
                                .border_color(p.card_border)
                                .overflow_hidden()
                                .child(t),
                        )
                    })
                    .child(self.render_status(&p, cx)),
            )
            .children(self.render_shelf(&p, cx))
            .child(
                div()
                    .absolute()
                    .right(px(20.0))
                    .bottom(px(40.0))
                    .w(px(340.0))
                    .flex()
                    .flex_col()
                    .gap(px(8.0))
                    .children(self.render_failed(&p, cx))
                    .children(self.render_job(&p, cx)),
            )
            .children(self.render_batch_rename(&p, cx))
            .children(self.render_palette(&p, cx))
            .children(self.render_settings(&p, cx))
            .children(self.render_tool(&p, cx))
            .children(self.render_quick(cx))
            .children(self.render_menu(&p, window, cx))
            .children(self.render_dialog(&p, cx))
    }
}

#[cfg(test)]
mod spoken_name_tests {
    use super::crumb_link;
    use gpui_kit::{Div, Element, Role, Stateful};

    fn spoken(element: Stateful<Div>) -> Option<String> {
        let mut node = accesskit::Node::new(element.a11y_role().unwrap_or(Role::Unknown));
        element.write_a11y_info(&mut node);
        node.label().map(str::to_string)
    }

    #[test]
    fn a_path_part_is_read_by_its_text() {
        let name = spoken(crumb_link(2, "Documents"));
        assert_eq!(name.as_deref(), Some("Documents"));
    }
}

#[cfg(test)]
mod crumb_tests {
    use super::crumbs;
    use std::path::{Path, PathBuf};

    fn labels(path: &str, home: &str) -> Vec<String> {
        crumbs(Path::new(path), Path::new(home), "Disk")
            .into_iter()
            .map(|(label, _)| label)
            .collect()
    }

    #[test]
    fn paths_under_home_start_at_home() {
        assert_eq!(
            labels("/Users/me/Documents/Work", "/Users/me"),
            ["Home", "Documents", "Work"]
        );
        assert_eq!(labels("/Users/me", "/Users/me"), ["Home"]);
        let last = crumbs(
            Path::new("/Users/me/Documents"),
            Path::new("/Users/me"),
            "Disk",
        );
        assert_eq!(last[0].1, PathBuf::from("/Users/me"));
        assert_eq!(last[1].1, PathBuf::from("/Users/me/Documents"));
    }

    #[test]
    fn paths_outside_home_start_at_the_drive() {
        assert_eq!(
            labels("/Users/Shared/Demo", "/Users/me"),
            ["Disk", "Users", "Shared", "Demo"]
        );
        assert_eq!(labels("/", "/Users/me"), ["Disk"]);
        assert_eq!(labels("/etc", "/"), ["Disk", "etc"]);
        assert_eq!(
            labels("/Users/meadow", "/Users/me"),
            ["Disk", "Users", "meadow"]
        );
    }

    #[cfg(windows)]
    #[test]
    fn windows_drive_is_one_crumb() {
        let c = crumbs(
            Path::new(r"D:\Projects\Oryn"),
            Path::new(r"C:\Users\me"),
            "Disk",
        );
        let names: Vec<_> = c.iter().map(|(l, _)| l.as_str()).collect();
        assert_eq!(names, ["D:", "Projects", "Oryn"]);
        assert_eq!(c[0].1, PathBuf::from(r"D:\"));
    }
}
