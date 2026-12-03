use oryn_core::closed_tabs::ClosedTab;
use oryn_core::plain_error::plain_error;
use oryn_core::settings::RowHeight;
use std::cell::RefCell;
use std::collections::{HashMap, HashSet, VecDeque};
use std::future::Future;
use std::path::{MAIN_SEPARATOR, Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use futures::StreamExt as _;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::scale::px;
use oryn_core::cloud::CloudState;
use oryn_core::file_types::FileType;
use oryn_core::flat::{self, FlatFile};
use oryn_core::folder_views::{DEFAULT_ICON, FolderView, step_icon};
use oryn_core::format::{
    fmt_count, fmt_dimensions, fmt_length, fmt_size, list_date_text, rfc3339_millis, row_date_text,
};
use oryn_core::history;
use oryn_core::links::LinkState;
use oryn_core::media_columns::{MediaColumn, MediaValue};
use oryn_core::services::remote::mount;
use oryn_core::spring::{Delay, SpringTimer};
use oryn_core::type_jump::{self, TypeBuffer};
pub use oryn_core::ui::arrange::ViewMode;
use oryn_core::ui::arrange::{
    ArrangeEntry, FoldersOnTop, SortField, SortOrder, arrange, short_extension,
};
use oryn_core::ui::marking::{PickMode, RangeMarker};
use oryn_core::ui::selection::{Entry, Selection};

use crate::actions::*;
use crate::click_keys::ClickKeys;
use crate::icons::{file_icon, grid_thumbnail, icon, thumbnail};
use crate::media_store::{MediaStore, PreviewRead, read_media, read_preview};
use crate::size_store::SizeStore;
use crate::theme::{Palette, black_alpha, hex, palette, tag_color, with_alpha};
use crate::view_store::ViewStore;

const TILE_SIDE: f32 = 32.0;
const TILE_CHROME: f32 = 56.0;
const TILE_GAP: f32 = 6.0;
const GRID_PAD: f32 = 10.0;
const COLUMN_WIDTH: f32 = 240.0;
const COLUMN_ROW: f32 = 26.0;
const INSPECTOR_WIDTH: f32 = 280.0;

const PREVIEW_WIDTH: f32 = 240.0;

#[derive(Debug, Clone, PartialEq)]
pub enum Preview {
    Folder {
        name: String,
        summary: String,
        facts: Vec<(&'static str, String)>,
    },
    Several {
        count: usize,
        size: String,
    },
    File {
        name: String,
        facts: Vec<(&'static str, String)>,
        tags: Vec<String>,
        picture: bool,
        is_dir: bool,
    },
}

enum Target {
    Folder,
    Several(usize),
    File(Row),
}

struct PreviewLoad {
    path: PathBuf,
    size: Option<u64>,
    mtime_ms: i64,
    media: Option<MediaValue>,
    created: Option<String>,
    tags: Vec<String>,
}

pub(crate) fn listing_is_local(path: &Path) -> bool {
    !archive_view(path) && mount::parse(path).is_none()
}

const DATE_COL: f32 = 180.0;
const SIZE_COL: f32 = 85.0;
const FOLDER_COL: f32 = 240.0;
const NAME_MIN: f32 = 120.0;
const DIMS_COL: f32 = 100.0;
const LENGTH_COL: f32 = 70.0;
const META_MIN: f32 = 48.0;

const DATE_LABEL_MIN: f32 = 100.0;

pub(crate) fn date_head_label(width: f32) -> &'static str {
    if width >= DATE_LABEL_MIN {
        "Date modified"
    } else {
        "Date"
    }
}

fn meta_cell(width: f32) -> Div {
    div().w(px(width)).min_w(px(META_MIN)).overflow_hidden()
}
const MEDIA_PARALLEL: usize = 3;

#[cfg(not(test))]
const FLAT_THROTTLE: Duration = Duration::from_millis(150);
#[cfg(test)]
const FLAT_THROTTLE: Duration = Duration::ZERO;

fn chip_id(kind: FileType) -> &'static str {
    match kind {
        FileType::Folders => "chip-folders",
        FileType::Images => "chip-images",
        FileType::Videos => "chip-videos",
        FileType::Audio => "chip-audio",
        FileType::Documents => "chip-documents",
        FileType::Archives => "chip-archives",
        FileType::Code => "chip-code",
    }
}

fn leaf(name: &str) -> &str {
    name.rfind(MAIN_SEPARATOR).map_or(name, |i| &name[i + 1..])
}

fn folder_of(name: &str) -> &str {
    name.rfind(MAIN_SEPARATOR).map_or("", |i| &name[..i])
}

fn media_text(row: &Row, column: MediaColumn) -> String {
    match (column, row.media) {
        (MediaColumn::Dimensions, Some(MediaValue::Dimensions(w, h))) => fmt_dimensions(w, h),
        (MediaColumn::Length, Some(MediaValue::Length(span))) => fmt_length(span),
        _ => String::new(),
    }
}

fn flat_row(file: FlatFile) -> Row {
    Row {
        name: file.rel.to_string_lossy().into_owned().into(),
        is_dir: false,
        is_parent: false,
        size: Some(file.size),
        mtime: file.mtime,
        mtime_ms: file.mtime_ms,
        stamp: 0,
        incomplete: false,
        cloud: CloudState::Local,
        link: LinkState::None,
        media: None,
        hidden: false,
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Walk {
    Running,
    Done,
    Capped,
    Stopped,
}

struct Flat {
    cancel: Arc<AtomicBool>,
    task: Option<Task<()>>,
    state: Walk,
    fresh: bool,
    prior_view: ViewMode,
}

#[derive(Clone)]
pub struct Row {
    pub name: SharedString,
    pub is_dir: bool,
    pub is_parent: bool,
    pub size: Option<u64>,
    pub mtime: String,
    pub mtime_ms: i64,
    pub stamp: i128,
    pub incomplete: bool,
    pub cloud: CloudState,
    pub link: LinkState,
    pub media: Option<MediaValue>,
    pub hidden: bool,
}

impl ArrangeEntry for Row {
    fn base(&self) -> &str {
        if self.is_parent {
            ".."
        } else {
            leaf(&self.name)
        }
    }
    fn is_dir(&self) -> bool {
        self.is_dir
    }
    fn size(&self) -> u64 {
        self.size.unwrap_or(0)
    }
    fn mtime_ms(&self) -> i64 {
        self.mtime_ms
    }
    fn pixels(&self) -> Option<u64> {
        self.media.and_then(MediaValue::pixels)
    }
    fn length_ms(&self) -> Option<u64> {
        self.media.and_then(MediaValue::length_ms)
    }
}

impl Entry for Row {
    fn base(&self) -> &str {
        if self.is_parent { ".." } else { &self.name }
    }
    fn is_dir(&self) -> bool {
        self.is_dir
    }
    fn size(&self) -> u64 {
        self.size.unwrap_or(0)
    }
}

struct Spring {
    timer: SpringTimer,
    enabled: bool,
    delay: Delay,
    task: Option<Task<()>>,
    origin: Option<(PathBuf, usize)>,
}

pub enum PaneEvent {
    ContextMenu(Point<Pixels>, bool),
    SelectionMenu(Point<Pixels>),
    HeaderMenu(Point<Pixels>),
    Drop { paths: Vec<PathBuf>, dir: PathBuf },
    Opened(PathBuf),
    OpenedFile(PathBuf),
    OpenTab(PathBuf),
    Back,
    Forward,
}

#[derive(Clone)]
pub struct DragItem {
    paths: Rc<[PathBuf]>,
    name: SharedString,
    is_dir: bool,
}

impl DragItem {
    pub(crate) fn of(path: &Path, is_dir: bool) -> Self {
        Self {
            paths: Rc::from([path.to_path_buf()]),
            name: path
                .file_name()
                .unwrap_or(path.as_os_str())
                .to_string_lossy()
                .into_owned()
                .into(),
            is_dir,
        }
    }

    #[cfg(test)]
    pub(crate) fn shares_list_with(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.paths, &other.paths)
    }

    pub(crate) fn paths(&self) -> Vec<PathBuf> {
        self.paths.to_vec()
    }

    pub(crate) fn offered(&self) -> Option<ExternalDragPayload> {
        let files = oryn_core::drag_out::offerable(&self.paths);
        (!files.is_empty()).then(|| {
            ExternalDragPayload::Files(FileDragPaths::new(files.into_iter().map(|p| {
                let is_dir = p.is_dir();
                (p, is_dir)
            })))
        })
    }
}

pub(crate) struct OutgoingDrag(pub(crate) Vec<PathBuf>);

impl Global for OutgoingDrag {}

pub(crate) fn dropped_files(ext: &ExternalPaths, cx: &App) -> Vec<PathBuf> {
    cx.try_global::<OutgoingDrag>()
        .map(|own| own.0.clone())
        .unwrap_or_else(|| ext.paths().to_vec())
}

pub(crate) fn file_drop_target<T: 'static, E: InteractiveElement>(
    element: E,
    dir: PathBuf,
    cx: &mut Context<T>,
    accept: impl Fn(&mut T, Vec<PathBuf>, PathBuf, &mut Window, &mut Context<T>) + 'static,
) -> E {
    element
        .drag_over::<ExternalPaths>(|s, _, _, cx| {
            let p = palette(cx);
            s.bg(with_alpha(p.accent, 0.35))
        })
        .on_drop(cx.listener(move |this, ext: &ExternalPaths, window, cx| {
            cx.stop_propagation();
            accept(this, dropped_files(ext, cx), dir.clone(), window, cx);
        }))
}

pub struct DragPreview {
    label: SharedString,
    name: SharedString,
    is_dir: bool,
}

impl Render for DragPreview {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = palette(cx);
        div()
            .flex()
            .items_center()
            .gap(px(6.0))
            .px(px(10.0))
            .py(px(5.0))
            .rounded(px(8.0))
            .bg(p.accent)
            .text_color(p.on_accent)
            .text_size(px(12.5))
            .shadow(vec![BoxShadow {
                color: black_alpha(0.4),
                offset: point(px(0.0), px(6.0)),
                blur_radius: px(16.0),
                spread_radius: px(0.0),
                inset: false,
            }])
            .child(file_icon(&self.name, self.is_dir, true, &p))
            .child(self.label.clone())
    }
}

impl EventEmitter<PaneEvent> for FilePane {}

struct SelectedPaths {
    dir: PathBuf,
    version: u64,
    paths: Rc<[PathBuf]>,
}

struct Column {
    path: PathBuf,
    rows: Vec<Row>,
    cursor: Option<usize>,
    scroll: UniformListScrollHandle,
    selection: Selection,
    marker: RangeMarker,
}

struct MarkScope<'a> {
    rows: &'a [Row],
    selection: &'a mut Selection,
    marker: &'a mut RangeMarker,
}

type Step = fn(&mut FilePane, &mut Window, &mut Context<FilePane>);

impl Column {
    fn new(path: PathBuf, rows: Vec<Row>) -> Self {
        Self {
            path,
            rows,
            cursor: None,
            scroll: UniformListScrollHandle::new(),
            selection: Selection::default(),
            marker: RangeMarker::default(),
        }
    }

    fn selected(&self) -> Option<&Row> {
        self.cursor.and_then(|i| self.rows.get(i))
    }
}

fn archive_view(path: &Path) -> bool {
    oryn_core::vfs::is_virtual(path) || oryn_core::vfs::is_archive_file(path)
}

fn at_server_root(path: &Path) -> bool {
    mount::parse(path).is_some_and(|(_, dir)| dir == "/")
}

#[cfg(test)]
static HELD: parking_lot::Mutex<Vec<(PathBuf, futures::channel::oneshot::Receiver<()>)>> =
    parking_lot::Mutex::new(Vec::new());

#[cfg(test)]
pub fn hold_listing(path: &Path) -> futures::channel::oneshot::Sender<()> {
    let (release, gate) = futures::channel::oneshot::channel();
    HELD.lock().push((path.to_path_buf(), gate));
    release
}

#[cfg(test)]
async fn hold_back(path: &Path) {
    let gate = {
        let mut held = HELD.lock();
        held.iter()
            .position(|(p, _)| p == path)
            .map(|i| held.swap_remove(i).1)
    };
    if let Some(gate) = gate {
        let _ = gate.await;
    }
}

#[cfg(test)]
static HELD_WALKS: parking_lot::Mutex<VecDeque<futures::channel::oneshot::Receiver<()>>> =
    parking_lot::Mutex::new(VecDeque::new());

#[cfg(test)]
pub fn hold_next_walk() -> futures::channel::oneshot::Sender<()> {
    let (release, gate) = futures::channel::oneshot::channel();
    HELD_WALKS.lock().push_back(gate);
    release
}

#[cfg(test)]
async fn hold_walk() {
    let gate = HELD_WALKS.lock().pop_front();
    if let Some(gate) = gate {
        let _ = gate.await;
    }
}

fn read_listing(path: PathBuf, cx: &App) -> impl Future<Output = Result<Vec<Row>, String>> + use<> {
    let read = cx.background_spawn(async move {
        #[cfg(test)]
        hold_back(&path).await;
        read_rows(&path).map_err(|err| err.to_string())
    });
    let timeout = cx.background_executor().timer(LOAD_TIMEOUT);
    async move {
        match futures::future::select(read, timeout).await {
            futures::future::Either::Left((rows, _)) => rows,
            futures::future::Either::Right(_) => {
                Err(format!("timed out after {} s", LOAD_TIMEOUT.as_secs()))
            }
        }
    }
}

fn read_rows(path: &Path) -> anyhow::Result<Vec<Row>> {
    if archive_view(path) {
        use oryn_core::vfs::{VfsRouter, VirtualFileSystem};
        return Ok(VfsRouter::new()
            .read_dir(&path.to_string_lossy())?
            .into_iter()
            .map(|it| Row {
                hidden: oryn_core::hidden::is_hidden(&it.base, None),
                name: it.base.into(),
                is_dir: it.is_dir,
                is_parent: false,
                size: it.size,
                mtime_ms: rfc3339_millis(&it.mtime),
                stamp: 0,
                incomplete: false,
                mtime: it.mtime,
                cloud: CloudState::Local,
                link: LinkState::None,
                media: None,
            })
            .collect());
    }
    Ok(oryn_core::list_dir(path)?
        .into_iter()
        .map(|it| Row {
            name: it.name.into(),
            is_dir: it.is_dir,
            is_parent: false,
            size: it.size,
            mtime_ms: rfc3339_millis(&it.mtime),
            stamp: it.stamp,
            incomplete: false,
            mtime: it.mtime,
            cloud: it.cloud,
            link: it.link,
            media: None,
            hidden: it.hidden,
        })
        .collect())
}

pub fn materialize(path: &Path) -> Option<PathBuf> {
    if !oryn_core::vfs::is_virtual(path) {
        return Some(path.to_path_buf());
    }
    use oryn_core::vfs::{VfsRouter, VirtualFileSystem};
    let name = path.file_name()?.to_string_lossy().into_owned();
    let dst = crate::opener::temp_copy(&name)?;
    VfsRouter::new()
        .extract_to(&path.to_string_lossy(), &dst)
        .ok()?;
    Some(dst)
}

fn git_marks(dir: &Path) -> HashMap<String, char> {
    use oryn_core::tools::repo;
    use oryn_core::ui::git_status::{GitFileEntry, tag_from_entry};
    let mut out = HashMap::new();
    let Some(root) = repo::root(dir) else {
        return out;
    };
    let Ok(status) = repo::status(&root) else {
        return out;
    };
    let root = root.canonicalize().unwrap_or(root);
    let here = dir.canonicalize().unwrap_or_else(|_| dir.to_path_buf());
    let Ok(rel) = here.strip_prefix(&root) else {
        return out;
    };
    let parts: Vec<String> = rel
        .components()
        .map(|c| c.as_os_str().to_string_lossy().into_owned())
        .collect();
    let prefix = if parts.is_empty() {
        String::new()
    } else {
        format!("{}/", parts.join("/"))
    };
    for change in &status.changes {
        let Some(rest) = change.path.strip_prefix(prefix.as_str()) else {
            continue;
        };
        let base = rest.split('/').next().unwrap_or("");
        if base.is_empty() {
            continue;
        }
        let nested = rest.trim_end_matches('/') != base;
        let mark = tag_from_entry(&GitFileEntry {
            file: change.path.clone(),
            index: Some(change.staged),
            worktree: Some(change.unstaged),
        });
        let mark = if nested && mark != '?' { 'M' } else { mark };
        out.entry(base.to_string())
            .and_modify(|m| {
                if *m != mark {
                    *m = 'M'
                }
            })
            .or_insert(mark);
    }
    out
}

fn git_badge(mark: char) -> AnyElement {
    let (text, color) = match mark {
        '?' => ("U", 0x34c759),
        'A' => ("A", 0x34c759),
        'D' => ("D", 0xff453a),
        _ => ("M", 0xff9f0a),
    };
    div()
        .flex_none()
        .text_size(px(10.5))
        .font_weight(FontWeight::BOLD)
        .text_color(hex(color))
        .child(text)
        .into_any_element()
}

pub(crate) fn spring_pulse(name: &str, accent: Hsla) -> AnyElement {
    let name = name.to_string();
    div()
        .absolute()
        .inset_0()
        .rounded(px(8.0))
        .debug_selector(move || format!("spring-pulse-{name}"))
        .with_animation(
            "spring-pulse",
            Animation::new(Duration::from_millis(500))
                .repeat()
                .with_easing(pulsating_between(0.1, 0.45)),
            move |d, t| d.bg(with_alpha(accent, t)),
        )
        .into_any_element()
}

fn cloud_badge(row: &Row, p: &Palette) -> Option<AnyElement> {
    let name = row.name.clone();
    match row.cloud {
        CloudState::Local => None,
        CloudState::Placeholder => Some(
            div()
                .debug_selector(move || format!("cloud-badge-{name}"))
                .child(icon("cloud", 13.0, p.accent))
                .into_any_element(),
        ),
        CloudState::Synced => Some(
            div()
                .debug_selector(move || format!("cloud-local-{name}"))
                .child(icon("check", 13.0, p.tone(0x34c759)))
                .into_any_element(),
        ),
    }
}

fn link_badge(row: &Row, p: &Palette) -> Option<AnyElement> {
    let name = row.name.clone();
    match row.link {
        LinkState::None => None,
        LinkState::Ok => Some(
            div()
                .debug_selector(move || format!("link-badge-{name}"))
                .child(icon("corner-up-right", 13.0, p.text_secondary))
                .into_any_element(),
        ),
        LinkState::Broken => Some(
            div()
                .debug_selector(move || format!("link-broken-{name}"))
                .child(icon("corner-up-right", 13.0, p.tone(0xff453a)))
                .into_any_element(),
        ),
    }
}

fn dimmed(color: Hsla, row: &Row) -> Hsla {
    match row.link {
        LinkState::Broken => with_alpha(color, 0.45),
        _ => color,
    }
}

fn tag_dots(tags: &[String], cx: &App) -> AnyElement {
    div()
        .flex()
        .flex_none()
        .gap(px(3.0))
        .children(
            tags.iter()
                .map(|t| div().size(px(8.0)).rounded_full().bg(hex(tag_color(t, cx)))),
        )
        .into_any_element()
}

pub struct FilePane {
    thumbs: crate::thumbs::Thumbs,
    pub path: PathBuf,
    pub pinned: Option<PathBuf>,
    queued_notice: Option<SharedString>,
    pub rows: Vec<Row>,
    all_rows: Vec<Row>,
    pub cursor: usize,
    pub selection: Selection,
    selected_cache: RefCell<Option<SelectedPaths>>,
    marker: RangeMarker,
    pub order: SortOrder,
    pub folders_on_top: FoldersOnTop,
    pub focus: FocusHandle,
    pub error: Option<SharedString>,
    pub load_time: Duration,
    pub dual: bool,
    pub sync_side: Option<usize>,
    pub view: ViewMode,
    pub icon: u16,
    pub default_view: ViewMode,
    pub notice: Option<SharedString>,
    pub show_hidden: bool,
    pub type_chips: bool,
    pub row_height: RowHeight,
    pub show_dimensions: bool,
    pub show_length: bool,
    preview_shown: bool,
    selection_bar: bool,
    bar_was_shown: bool,
    preview: Option<PreviewLoad>,
    preview_task: Option<Task<()>>,
    types: Vec<FileType>,
    grid_width: f32,
    date_head_w: f32,
    columns: Vec<Column>,
    col_ix: usize,
    col_scroll: ScrollHandle,
    filter: String,
    scroll: UniformListScrollHandle,
    back: Vec<PathBuf>,
    forward: Vec<PathBuf>,
    wanted_view: Option<ViewMode>,
    bench: Option<Bench>,
    pub git: HashMap<String, char>,
    pub tags: HashMap<String, Vec<String>>,
    git_task: Option<Task<()>>,
    pending: Option<PathBuf>,
    load_task: Option<Task<()>>,
    loading_task: Option<Task<()>>,
    refresh_task: Option<Task<()>>,
    column_task: Option<Task<()>>,
    column_chain: VecDeque<SharedString>,
    column_kept: Vec<(PathBuf, Selection)>,
    column_restore: Option<usize>,
    pub auto_sizes: bool,
    sizes_wanted: bool,
    measuring: HashMap<SharedString, i128>,
    revalidating: HashSet<SharedString>,
    unmeasurable: HashSet<SharedString>,
    size_cancel: Arc<AtomicBool>,
    size_task: Option<Task<()>>,
    media_task: Option<Task<()>>,
    media_pending: HashSet<SharedString>,
    flat: Option<Flat>,
    flat_cap: usize,
    flat_throttle: Duration,
    flat_applies: usize,
    type_buf: TypeBuffer,
    type_miss: bool,
    type_clear: Option<Task<()>>,
    type_epoch: Instant,
    spring: Spring,
}

const SIZING_PARALLEL: usize = 3;
const LOADING_DELAY: Duration = Duration::from_millis(150);
const LOAD_TIMEOUT: Duration = Duration::from_secs(20);

struct Bench {
    last: Instant,
    frames: Vec<f64>,
}

impl FilePane {
    pub fn new(path: PathBuf, cx: &mut Context<Self>) -> Self {
        let mut pane = Self {
            thumbs: crate::thumbs::Thumbs::new(
                oryn_core::services::fs_config::data_dir()
                    .ok()
                    .map(|d| oryn_core::thumbs::dir_under(&d)),
            ),
            path: PathBuf::new(),
            pinned: None,
            queued_notice: None,
            rows: Vec::new(),
            all_rows: Vec::new(),
            cursor: 0,
            selection: Selection::default(),
            selected_cache: RefCell::new(None),
            marker: RangeMarker::default(),
            order: SortOrder::default(),
            folders_on_top: FoldersOnTop::default(),
            focus: cx.focus_handle(),
            error: None,
            load_time: Duration::ZERO,
            dual: true,
            sync_side: None,
            view: ViewMode::List,
            icon: DEFAULT_ICON,
            default_view: ViewMode::List,
            notice: None,
            show_hidden: true,
            type_chips: true,
            row_height: RowHeight::Normal,
            show_dimensions: false,
            show_length: false,
            preview_shown: false,
            selection_bar: false,
            bar_was_shown: false,
            preview: None,
            preview_task: None,
            types: Vec::new(),
            grid_width: 0.0,
            date_head_w: DATE_COL,
            columns: Vec::new(),
            col_ix: 0,
            col_scroll: ScrollHandle::new(),
            filter: String::new(),
            scroll: UniformListScrollHandle::new(),
            back: Vec::new(),
            forward: Vec::new(),
            wanted_view: None,
            bench: None,
            git: HashMap::new(),
            tags: HashMap::new(),
            git_task: None,
            pending: None,
            load_task: None,
            loading_task: None,
            refresh_task: None,
            column_task: None,
            column_chain: VecDeque::new(),
            column_kept: Vec::new(),
            column_restore: None,
            auto_sizes: false,
            sizes_wanted: false,
            measuring: HashMap::new(),
            revalidating: HashSet::new(),
            unmeasurable: HashSet::new(),
            size_cancel: Arc::new(AtomicBool::new(false)),
            size_task: None,
            media_task: None,
            media_pending: HashSet::new(),
            flat: None,
            flat_cap: flat::CAP,
            flat_throttle: FLAT_THROTTLE,
            flat_applies: 0,
            type_buf: TypeBuffer::default(),
            type_miss: false,
            type_clear: None,
            type_epoch: cx.background_executor().now(),
            spring: Spring {
                timer: SpringTimer::default(),
                enabled: true,
                delay: Delay::Normal,
                task: None,
                origin: None,
            },
        };
        pane.load(path, None, cx);
        pane
    }

    pub fn in_archive(&self) -> bool {
        archive_view(&self.path)
    }

    pub fn pinnable(path: &Path) -> bool {
        !archive_view(path) && mount::parse(path).is_none()
    }

    pub fn in_remote(&self) -> bool {
        mount::parse(&self.path).is_some()
    }

    pub fn is_file_path(&self, path: &Path) -> bool {
        if self.in_remote() {
            let name = path
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default();
            let parent = path.parent();
            let rows = self
                .columns
                .iter()
                .find(|c| Some(c.path.as_path()) == parent)
                .map_or(self.rows.as_slice(), |c| c.rows.as_slice());
            return rows
                .iter()
                .any(|r| !r.is_dir && !r.is_parent && r.name.as_ref() == name);
        }
        !path.is_dir()
    }

    pub fn decorate(&mut self, cx: &mut Context<Self>) {
        let tags = oryn_core::tools::tags::Tags::load();
        self.tags = self
            .all_rows
            .iter()
            .filter(|r| !r.is_parent)
            .filter_map(|r| {
                let t = tags.of(&self.path.join(r.name.as_ref()));
                (!t.is_empty()).then(|| (r.name.to_string(), t.to_vec()))
            })
            .collect();
        if self.in_archive() {
            self.git.clear();
            self.git_task = None;
            return;
        }
        let dir = self.path.clone();
        let task = cx.background_spawn({
            let dir = dir.clone();
            async move { git_marks(&dir) }
        });
        self.git_task = Some(cx.spawn(async move |this, cx| {
            let marks = task.await;
            let _ = this.update(cx, |p, cx| {
                if p.path == dir && p.git != marks {
                    p.git = marks;
                    cx.notify();
                }
            });
        }));
    }

    fn sizing_applies(&self) -> bool {
        !self.in_archive() && !self.in_remote()
    }

    fn stop_sizing(&mut self) {
        self.size_cancel.store(true, Ordering::Relaxed);
        self.size_task = None;
        self.measuring.clear();
    }

    fn apply_cached_sizes(&mut self, cx: &App) {
        if !self.sizing_applies() {
            return;
        }
        let store = SizeStore::shared(cx);
        for row in self
            .all_rows
            .iter_mut()
            .filter(|r| r.is_dir && !r.is_parent)
        {
            row.size = store.get(&self.path.join(row.name.as_ref()), row.stamp);
            if row.size.is_some() {
                self.revalidating.insert(row.name.clone());
            } else {
                self.revalidating.remove(&row.name);
            }
        }
    }

    fn stop_media(&mut self) {
        self.media_task = None;
        self.media_pending.clear();
    }

    fn wants_media(&self, column: MediaColumn) -> bool {
        match column {
            MediaColumn::Dimensions => {
                self.show_dimensions || self.order.field == SortField::Dimensions
            }
            MediaColumn::Length => self.show_length || self.order.field == SortField::Length,
        }
    }

    fn apply_cached_media(&mut self, cx: &App) {
        if !self.sizing_applies() {
            return;
        }
        let store = MediaStore::shared(cx);
        for row in self
            .all_rows
            .iter_mut()
            .filter(|r| !r.is_dir && !r.is_parent)
        {
            row.media = row
                .size
                .and_then(|size| store.get(&self.path.join(row.name.as_ref()), size, row.mtime_ms))
                .flatten();
        }
    }

    fn read_media_missing(&mut self, cx: &mut Context<Self>) {
        if !self.sizing_applies() || self.pending.is_some() {
            return;
        }
        let store = MediaStore::shared(cx);
        let todo: Vec<(SharedString, u64, i64, MediaColumn)> = self
            .all_rows
            .iter()
            .filter(|r| !r.is_dir && !r.is_parent && r.cloud != CloudState::Placeholder)
            .filter_map(|r| {
                let column = MediaColumn::of(&r.name).filter(|c| self.wants_media(*c))?;
                let size = r.size?;
                let known = store
                    .get(&self.path.join(r.name.as_ref()), size, r.mtime_ms)
                    .is_some();
                (!known).then(|| (r.name.clone(), size, r.mtime_ms, column))
            })
            .collect();
        let names: HashSet<SharedString> = todo.iter().map(|t| t.0.clone()).collect();
        if names.is_empty() {
            return self.stop_media();
        }
        if names == self.media_pending {
            return;
        }
        self.media_pending = names;
        let dir = self.path.clone();
        let executor = cx.background_executor().clone();
        self.media_task = Some(cx.spawn(async move |this, cx| {
            let finished =
                futures::stream::iter(todo.into_iter().map(|(name, size, mtime_ms, column)| {
                    let path = dir.join(name.as_ref());
                    let store = store.clone();
                    executor.spawn(async move {
                        let value = read_media(&path, column);
                        store.put(&path, size, mtime_ms, value);
                        (name, size, mtime_ms, value)
                    })
                }))
                .buffer_unordered(MEDIA_PARALLEL)
                .ready_chunks(32);
            let mut finished = std::pin::pin!(finished);
            while let Some(batch) = finished.next().await {
                let _ = this.update(cx, |p, cx| p.finish_media(batch, cx));
            }
        }));
    }

    fn finish_media(
        &mut self,
        batch: Vec<(SharedString, u64, i64, Option<MediaValue>)>,
        cx: &mut Context<Self>,
    ) {
        for (name, size, mtime_ms, value) in batch {
            self.media_pending.remove(&name);
            for row in self
                .all_rows
                .iter_mut()
                .chain(self.rows.iter_mut())
                .filter(|r| r.name == name && r.size == Some(size) && r.mtime_ms == mtime_ms)
            {
                row.media = value;
            }
        }
        if matches!(self.order.field, SortField::Dimensions | SortField::Length) {
            let current = self.rows.get(self.cursor).map(|r| r.name.to_string());
            self.arrange_in_place(current.as_deref());
            self.reset_columns(cx);
        }
        cx.notify();
    }

    pub fn set_media_column(&mut self, column: MediaColumn, on: bool, cx: &mut Context<Self>) {
        match column {
            MediaColumn::Dimensions => self.show_dimensions = on,
            MediaColumn::Length => self.show_length = on,
        }
        let hidden_sort = match column {
            MediaColumn::Dimensions => SortField::Dimensions,
            MediaColumn::Length => SortField::Length,
        };
        if !on && self.order.field == hidden_sort {
            self.sort_by(SortField::Name, cx);
        }
        self.apply_cached_media(cx);
        self.read_media_missing(cx);
        cx.notify();
    }

    #[cfg(test)]
    pub fn media_pending(&self) -> usize {
        self.media_pending.len()
    }

    #[cfg(test)]
    pub fn media_cell(&self, name: &str, column: MediaColumn) -> String {
        let row = self.rows.iter().find(|r| r.name.as_ref() == name);
        row.map(|r| media_text(r, column)).unwrap()
    }

    pub fn is_flat(&self) -> bool {
        self.flat.is_some()
    }

    pub fn flat_note(&self) -> String {
        match self.flat.as_ref().map(|f| f.state) {
            Some(Walk::Running) => " \u{2014} Listing files\u{2026}".into(),
            Some(Walk::Capped) => format!(
                " \u{2014} Showing the first {} files.",
                fmt_count(self.flat_cap)
            ),
            Some(Walk::Stopped) => " \u{2014} Listing stopped.".into(),
            Some(Walk::Done) | None => String::new(),
        }
    }

    pub fn toggle_flat(&mut self, cx: &mut Context<Self>) {
        if self.flat.is_some() {
            return self.load(self.path.clone(), None, cx);
        }
        if self.in_archive() || self.in_remote() {
            return self.report("Flat View works on folders on this computer.".into(), cx);
        }
        self.flat = Some(Flat {
            cancel: Arc::new(AtomicBool::new(false)),
            task: None,
            state: Walk::Running,
            fresh: false,
            prior_view: self.view,
        });
        if self.view == ViewMode::Columns {
            self.set_view(ViewMode::List, cx);
        }
        self.all_rows.clear();
        self.selection = Selection::default();
        self.notice = None;
        self.filter.clear();
        self.apply_filter(None, cx);
        self.start_walk(None, false, cx);
    }

    fn stop_walk_flag(&self) {
        for flat in self.flat.iter() {
            flat.cancel.store(true, Ordering::Relaxed);
        }
    }

    fn stop_flat(&mut self) {
        self.stop_walk_flag();
        self.view = self.flat.take().map_or(self.view, |f| f.prior_view);
    }

    pub fn stop_listing(&mut self, cx: &mut Context<Self>) {
        let Some(flat) = self.flat.as_mut().filter(|f| f.state == Walk::Running) else {
            return;
        };
        flat.cancel.store(true, Ordering::Relaxed);
        flat.task = None;
        flat.state = Walk::Stopped;
        cx.notify();
    }

    fn start_walk(&mut self, keep: Option<String>, fresh: bool, cx: &mut Context<Self>) {
        let (root, hidden, cap) = (self.path.clone(), self.show_hidden, self.flat_cap);
        let cancel = Arc::new(AtomicBool::new(false));
        let (tx, mut rx) = futures::channel::mpsc::unbounded::<Vec<FlatFile>>();
        let worker = cx.background_spawn({
            let cancel = cancel.clone();
            async move {
                #[cfg(test)]
                hold_walk().await;
                flat::walk(&root, hidden, cap, &cancel, |batch| {
                    let _ = tx.unbounded_send(batch);
                })
            }
        });
        let pause = self.flat_throttle;
        let executor = cx.background_executor().clone();
        let task = cx.spawn(async move |this, cx| {
            while let Some(mut batch) = rx.next().await {
                while let Ok(more) = rx.try_recv() {
                    batch.extend(more);
                }
                let _ = this.update(cx, |p, cx| p.add_flat(batch, cx));
                executor.timer(pause).await;
            }
            let capped = worker.await;
            let _ = this.update(cx, |p, cx| p.finish_flat(capped, keep.as_deref(), cx));
        });
        let prior_view = self.flat.as_ref().map_or(self.view, |f| f.prior_view);
        self.stop_walk_flag();
        self.flat = Some(Flat {
            cancel,
            task: Some(task),
            state: Walk::Running,
            fresh,
            prior_view,
        });
        cx.notify();
    }

    fn add_flat(&mut self, batch: Vec<FlatFile>, cx: &mut Context<Self>) {
        if self
            .flat
            .as_mut()
            .is_some_and(|f| std::mem::take(&mut f.fresh))
        {
            self.all_rows.clear();
        }
        self.flat_applies += 1;
        self.all_rows.extend(batch.into_iter().map(flat_row));
        self.apply_cached_media(cx);
        let current = self.rows.get(self.cursor).map(|r| r.name.to_string());
        self.apply_filter(current.as_deref(), cx);
        self.read_media_missing(cx);
        cx.notify();
    }

    fn finish_flat(&mut self, capped: bool, keep: Option<&str>, cx: &mut Context<Self>) {
        for flat in self.flat.iter_mut() {
            flat.state = if capped { Walk::Capped } else { Walk::Done };
            if std::mem::take(&mut flat.fresh) {
                self.all_rows.clear();
            }
        }
        self.selection.retain(&self.all_rows);
        let current = keep
            .map(str::to_string)
            .or_else(|| self.rows.get(self.cursor).map(|r| r.name.to_string()));
        self.apply_filter(current.as_deref(), cx);
        cx.notify();
    }

    #[cfg(test)]
    pub fn set_flat_throttle_for_test(&mut self, pause: Duration) {
        self.flat_throttle = pause;
    }

    #[cfg(test)]
    pub fn flat_applies(&self) -> usize {
        self.flat_applies
    }

    #[cfg(test)]
    pub fn folder_text(&self, ix: usize) -> String {
        folder_of(&self.rows[ix].name).to_string()
    }

    #[cfg(test)]
    pub fn flat_cancel_flag(&self) -> Option<Arc<AtomicBool>> {
        self.flat.as_ref().map(|f| f.cancel.clone())
    }

    #[cfg(test)]
    pub fn set_flat_cap_for_test(&mut self, cap: usize) {
        self.flat_cap = cap;
    }

    pub fn calculate_sizes(&mut self, cx: &mut Context<Self>) {
        self.sizes_wanted = true;
        self.measure_missing(cx);
    }

    pub fn set_auto_sizes(&mut self, on: bool, cx: &mut Context<Self>) {
        self.auto_sizes = on;
        self.measure_missing(cx);
    }

    fn measure_missing(&mut self, cx: &mut Context<Self>) {
        if !self.sizing_applies() || self.pending.is_some() {
            return;
        }
        let wanted = self.auto_sizes || self.sizes_wanted;
        let still_current = |name: &SharedString, stamp: i128| {
            self.all_rows
                .iter()
                .any(|r| r.is_dir && r.name == *name && r.stamp == stamp)
        };
        if self
            .measuring
            .iter()
            .any(|(name, stamp)| !still_current(name, *stamp))
        {
            self.stop_sizing();
        }
        let todo: Vec<(SharedString, i128)> = self
            .all_rows
            .iter()
            .filter(|r| r.is_dir && !r.is_parent && !self.unmeasurable.contains(&r.name))
            .filter(|r| (wanted && r.size.is_none()) || self.revalidating.contains(&r.name))
            .map(|r| (r.name.clone(), r.stamp))
            .collect();
        if todo
            .iter()
            .all(|(name, stamp)| self.measuring.get(name) == Some(stamp))
        {
            return;
        }
        self.stop_sizing();
        let cancel = Arc::new(AtomicBool::new(false));
        self.size_cancel = cancel.clone();
        self.measuring = todo.iter().cloned().collect();
        let store = SizeStore::shared(cx);
        let dir = self.path.clone();
        let executor = cx.background_executor().clone();
        self.size_task = Some(cx.spawn(async move |this, cx| {
            let finished = futures::stream::iter(todo.into_iter().map(|(name, stamp)| {
                let folder = dir.join(name.as_ref());
                let (cancel, store) = (cancel.clone(), store.clone());
                executor.spawn(async move {
                    #[cfg(test)]
                    crate::size_store::hold_back(&folder).await;
                    let outcome = oryn_core::services::fs_size::folder_size(&folder, &cancel).map(
                        |summary| {
                            if !summary.incomplete {
                                store.put(&folder, summary.bytes, stamp);
                            }
                            (summary.bytes, summary.incomplete)
                        },
                    );
                    (name, stamp, outcome)
                })
            }))
            .buffer_unordered(SIZING_PARALLEL);
            let mut finished = std::pin::pin!(finished);
            while let Some((name, stamp, outcome)) = finished.next().await {
                let _ = this.update(cx, |p, cx| p.finish_size(&name, stamp, outcome, cx));
            }
        }));
        cx.notify();
    }

    pub(crate) fn finish_size(
        &mut self,
        name: &SharedString,
        stamp: i128,
        outcome: Option<(u64, bool)>,
        cx: &mut Context<Self>,
    ) {
        if self.measuring.get(name) == Some(&stamp) {
            self.measuring.remove(name);
            self.revalidating.remove(name);
            if let Some((bytes, incomplete)) = outcome {
                for row in self
                    .all_rows
                    .iter_mut()
                    .chain(self.rows.iter_mut())
                    .filter(|r| r.is_dir && r.name == *name && r.stamp == stamp)
                {
                    row.size = Some(bytes);
                    row.incomplete = incomplete;
                }
            } else {
                self.unmeasurable.insert(name.clone());
            }
            if self.order.field == SortField::Size {
                let current = self.rows.get(self.cursor).map(|r| r.name.to_string());
                self.arrange_in_place(current.as_deref());
                self.reset_columns(cx);
            }
            cx.notify();
        }
    }

    #[cfg(test)]
    pub fn size_text(&self, name: &str) -> String {
        let row = self.rows.iter().find(|r| r.name.as_ref() == name);
        row.map(|r| self.size_cell(r)).unwrap()
    }

    #[cfg(test)]
    pub fn size_cancel_flag(&self) -> Arc<AtomicBool> {
        self.size_cancel.clone()
    }

    fn size_cell(&self, row: &Row) -> String {
        if row.is_parent {
            String::new()
        } else if row.is_dir && row.size.is_none() && self.measuring.contains_key(&row.name) {
            "\u{2026}".to_string()
        } else if row.incomplete {
            format!("\u{2265} {}", fmt_size(row.size))
        } else {
            fmt_size(row.size)
        }
    }

    pub fn start_bench(&mut self, cx: &mut Context<Self>) {
        self.bench = Some(Bench {
            last: Instant::now(),
            frames: Vec::new(),
        });
        cx.notify();
    }

    pub fn load(&mut self, path: PathBuf, focus_name: Option<&str>, cx: &mut Context<Self>) {
        self.clear_type(cx);
        self.stop_flat();
        self.pending = Some(path.clone());
        let started = Instant::now();
        let focus = focus_name.map(str::to_string);
        self.refresh_task = None;
        self.column_task = None;
        self.stop_restore();
        self.stop_sizing();
        self.stop_media();
        self.unmeasurable.clear();
        let read = read_listing(path.clone(), cx);
        let loading_delay = cx.background_executor().timer(LOADING_DELAY);
        self.loading_task = Some(cx.spawn(async move |this, cx| {
            loading_delay.await;
            let _ = this.update(cx, |p, cx| {
                p.notice = Some("Loading…".into());
                cx.notify();
            });
        }));
        self.load_task = Some(cx.spawn(async move |this, cx| {
            let outcome = read.await;
            let _ = this.update(cx, |p, cx| {
                p.finish_load(path, focus.as_deref(), outcome, started, cx);
            });
        }));
        cx.notify();
    }

    fn finish_load(
        &mut self,
        path: PathBuf,
        focus_name: Option<&str>,
        outcome: Result<Vec<Row>, String>,
        started: Instant,
        cx: &mut Context<Self>,
    ) {
        self.pending = None;
        let wanted_view = self.wanted_view.take();
        self.loading_task = None;
        if self.notice.as_deref() == Some("Loading…") {
            self.notice = None;
        }
        match outcome {
            Ok(mut items) => {
                if !self.show_hidden {
                    items.retain(|r| !r.hidden);
                }
                let mut rows = Vec::with_capacity(items.len() + 1);
                if path.parent().is_some() && !at_server_root(&path) {
                    rows.push(Row {
                        name: "..".into(),
                        is_dir: true,
                        is_parent: true,
                        size: None,
                        mtime: String::new(),
                        mtime_ms: 0,
                        stamp: 0,
                        incomplete: false,
                        cloud: CloudState::Local,
                        link: LinkState::None,
                        media: None,
                        hidden: false,
                    });
                }
                rows.extend(items);
                self.all_rows = rows;
                let entering = self.path != path;
                if entering {
                    self.git.clear();
                }
                self.path = path;
                if entering {
                    self.sizes_wanted = false;
                    cx.emit(PaneEvent::Opened(self.path.clone()));
                    self.apply_folder_view(cx);
                }
                if let Some(view) = wanted_view {
                    self.set_view(view, cx);
                }
                self.error = None;
                self.filter.clear();
                self.selection = Selection::default();
                self.notice = self.queued_notice.take();
                self.apply_cached_sizes(cx);
                self.apply_cached_media(cx);
                self.apply_filter(focus_name, cx);
                self.decorate(cx);
                self.measure_missing(cx);
                self.read_media_missing(cx);
            }
            Err(err) => {
                self.error = Some(plain_error(&format!("Can't open this folder: {err}")).into());
            }
        }
        self.load_time = started.elapsed();
        cx.notify();
    }

    #[cfg(test)]
    pub fn is_loading(&self) -> bool {
        self.pending.is_some() || self.column_restore.is_some()
    }

    fn settled_path(&self) -> Option<PathBuf> {
        self.pending.is_none().then(|| self.path.clone())
    }

    pub(crate) fn destination(&self) -> &Path {
        self.pending.as_deref().unwrap_or(&self.path)
    }

    fn arrange_in_place(&mut self, keep: Option<&str>) {
        let anchor = self
            .marker
            .anchor()
            .and_then(|i| self.rows.get(i))
            .map(|r| r.name.clone());
        self.arrange_rows(keep);
        let anchor = anchor.and_then(|n| self.rows.iter().position(|r| r.name == n));
        self.marker.move_anchor(anchor);
    }

    fn apply_filter(&mut self, focus_name: Option<&str>, cx: &mut Context<Self>) {
        self.arrange_rows(focus_name);
        self.marker.reset();
        self.scroll
            .scroll_to_item(self.scroll_target(), ScrollStrategy::Center);
        self.reset_columns(cx);
    }

    fn arrange_rows(&mut self, focus_name: Option<&str>) {
        let order = arrange(
            &self.all_rows,
            &self.filter,
            self.order,
            self.folders_on_top,
            &self.types,
        );
        self.rows = order
            .into_iter()
            .map(|i| self.all_rows[i].clone())
            .collect();
        self.cursor = focus_name
            .and_then(|n| self.rows.iter().position(|r| r.name.as_ref() == n))
            .unwrap_or(0);
    }

    pub fn toggle_type(&mut self, kind: FileType, cx: &mut Context<Self>) {
        match self.types.iter().position(|t| *t == kind) {
            Some(ix) => {
                self.types.remove(ix);
            }
            None => self.types.push(kind),
        }
        self.apply_filter(None, cx);
        cx.notify();
    }

    pub fn clear_types(&mut self, cx: &mut Context<Self>) {
        self.types.clear();
        self.apply_filter(None, cx);
        cx.notify();
    }

    pub fn set_row_height(&mut self, height: RowHeight, cx: &mut Context<Self>) {
        self.row_height = height;
        self.scroll
            .scroll_to_item(self.scroll_target(), ScrollStrategy::Nearest);
        cx.notify();
    }

    pub fn set_type_chips(&mut self, on: bool, cx: &mut Context<Self>) {
        self.type_chips = on;
        if !on {
            self.clear_types(cx);
        }
        cx.notify();
    }

    pub fn type_filter_total(&self) -> Option<usize> {
        (!self.types.is_empty()).then(|| self.all_rows.iter().filter(|r| !r.is_parent).count())
    }

    fn type_chip(
        &self,
        id: &'static str,
        label: &'static str,
        on: bool,
        p: &Palette,
        cx: &mut Context<Self>,
        toggle: impl Fn(&mut Self, &mut Context<Self>) + 'static,
    ) -> Stateful<Div> {
        div()
            .id(id)
            .debug_selector(move || id.into())
            .role(Role::Button)
            .aria_label(label)
            .aria_toggled(if on { Toggled::True } else { Toggled::False })
            .px(px(9.0))
            .py(px(2.0))
            .rounded(px(10.0))
            .text_size(px(11.0))
            .cursor_pointer()
            .border_1()
            .border_color(if on { p.accent } else { p.divider })
            .text_color(if on { p.on_accent } else { p.text_muted })
            .when(on, |d| d.bg(p.accent))
            .when(!on, |d| d.hover(|s| s.bg(p.ink(0.08))))
            .on_click(cx.listener(move |this, _, window, cx| {
                toggle(this, cx);
                window.focus(&this.focus, cx);
            }))
            .child(label)
    }

    fn render_type_chips(&self, p: &Palette, cx: &mut Context<Self>) -> impl IntoElement {
        let mut chips = vec![self.type_chip(
            "chip-all",
            "All",
            self.types.is_empty(),
            p,
            cx,
            |this, cx| this.clear_types(cx),
        )];
        for kind in FileType::ALL {
            chips.push(self.type_chip(
                chip_id(kind),
                kind.label(),
                self.types.contains(&kind),
                p,
                cx,
                move |this, cx| this.toggle_type(kind, cx),
            ));
        }
        div()
            .flex()
            .flex_none()
            .items_center()
            .gap(px(6.0))
            .h(px(30.0))
            .px(px(16.0))
            .border_b_1()
            .border_color(p.divider)
            .children(chips)
    }

    pub fn set_view(&mut self, view: ViewMode, cx: &mut Context<Self>) {
        if self.view != view {
            self.view = view;
            self.marker.reset();
            self.reset_columns(cx);
        }
    }

    pub fn change_view(&mut self, view: ViewMode, cx: &mut Context<Self>) {
        self.set_view(view, cx);
        self.remember_folder_view(cx);
    }

    pub fn zoom(&mut self, steps: i32, cx: &mut Context<Self>) {
        let icon = step_icon(self.icon, steps);
        if self.view != ViewMode::Grid || icon == self.icon {
            return;
        }
        self.icon = icon;
        self.remember_folder_view(cx);
        cx.notify();
    }

    fn zoom_in(&mut self, _: &ZoomIn, _: &mut Window, cx: &mut Context<Self>) {
        self.zoom(1, cx);
    }

    fn zoom_out(&mut self, _: &ZoomOut, _: &mut Window, cx: &mut Context<Self>) {
        self.zoom(-1, cx);
    }

    fn tile_min(&self) -> f32 {
        f32::from(self.icon) + TILE_SIDE
    }

    fn tile_height(&self) -> f32 {
        f32::from(self.icon) + TILE_CHROME
    }

    fn remember_folder_view(&self, cx: &mut Context<Self>) {
        let state = FolderView {
            view: self.view,
            order: self.order,
            icon: Some(self.icon),
        };
        ViewStore::remember(cx, &self.path, state);
    }

    fn apply_folder_view(&mut self, cx: &mut Context<Self>) {
        let state = ViewStore::saved(cx, &self.path).unwrap_or(FolderView {
            view: self.default_view,
            order: SortOrder::default(),
            icon: None,
        });
        self.view = state.view;
        self.icon = state.icon.unwrap_or(DEFAULT_ICON);
        self.order = state.order;
        self.marker.reset();
    }

    pub fn reset_folder_view(&mut self, cx: &mut Context<Self>) {
        ViewStore::forget(cx, &self.path);
        self.apply_folder_view(cx);
        let current = self.rows.get(self.cursor).map(|r| r.name.to_string());
        self.apply_filter(current.as_deref(), cx);
        cx.notify();
    }

    fn arranged(&self, rows: Vec<Row>) -> Vec<Row> {
        let order = arrange(&rows, "", self.order, self.folders_on_top, &[]);
        let mut slots: Vec<Option<Row>> = rows.into_iter().map(Some).collect();
        order.into_iter().filter_map(|i| slots[i].take()).collect()
    }

    fn reset_columns(&mut self, cx: &mut Context<Self>) {
        self.column_task = None;
        self.stop_restore();
        if self.view != ViewMode::Columns {
            self.columns.clear();
            self.col_ix = 0;
            return;
        }
        let same_root = self.columns.first().is_some_and(|c| c.path == self.path);
        let chain: Vec<SharedString> = if same_root {
            self.columns
                .iter()
                .map_while(|c| c.selected().map(|r| r.name.clone()))
                .collect()
        } else {
            self.rows
                .get(self.cursor)
                .filter(|r| !r.is_parent)
                .map(|r| vec![r.name.clone()])
                .unwrap_or_default()
        };
        let keep_ix = if same_root { self.col_ix } else { 0 };
        self.column_kept = std::mem::take(&mut self.columns)
            .into_iter()
            .filter(|_| same_root)
            .map(|c| (c.path, c.selection))
            .collect();
        let root: Vec<Row> = self.rows.iter().filter(|r| !r.is_parent).cloned().collect();
        self.columns = vec![Column::new(self.path.clone(), root)];
        self.column_chain = chain.into();
        self.column_restore = Some(keep_ix);
        self.continue_columns(cx);
    }

    fn stop_restore(&mut self) {
        self.column_restore = None;
        self.column_chain.clear();
        self.column_kept.clear();
    }

    fn continue_columns(&mut self, cx: &mut Context<Self>) {
        if self.column_restore.is_none() {
            return;
        }
        let ci = self.columns.len() - 1;
        let found = self
            .column_chain
            .pop_front()
            .and_then(|name| self.columns[ci].rows.iter().position(|r| r.name == name));
        if let Some(ix) = found {
            let col = &mut self.columns[ci];
            col.cursor = Some(ix);
            col.scroll.scroll_to_item(ix, ScrollStrategy::Center);
            if self.expand_from(ci, cx) {
                return;
            }
        }
        self.end_restore();
    }

    fn end_restore(&mut self) {
        let want = self.column_restore.unwrap_or(self.col_ix);
        self.stop_restore();
        self.col_ix = want.min(self.columns.len() - 1);
    }

    fn push_column(&mut self, path: PathBuf, mut rows: Vec<Row>, cx: &mut Context<Self>) {
        if !self.show_hidden {
            rows.retain(|r| !r.hidden);
        }
        let mut col = Column::new(path, self.arranged(rows));
        if let Some((_, sel)) = self.column_kept.iter().find(|(p, _)| *p == col.path) {
            col.selection = sel.clone();
            col.selection.retain(&col.rows);
        }
        self.columns.push(col);
        if self.column_restore.is_none() {
            self.col_scroll.scroll_to_item(self.columns.len() - 1);
        }
        self.continue_columns(cx);
        cx.notify();
    }

    fn expand_from(&mut self, ci: usize, cx: &mut Context<Self>) -> bool {
        self.columns.truncate(ci + 1);
        self.column_task = None;
        let col = &self.columns[ci];
        let Some(row) = col.selected().filter(|r| r.is_dir) else {
            return false;
        };
        let child = col.path.join(row.name.as_ref());
        let read = read_listing(child.clone(), cx);
        self.column_task = Some(cx.spawn(async move |this, cx| {
            let outcome = read.await;
            let _ = this.update(cx, |p, cx| match outcome {
                Ok(rows) => p.push_column(child, rows, cx),
                Err(err) => {
                    p.end_restore();
                    p.report(format!("Can't open this folder: {err}"), cx);
                }
            });
        }));
        true
    }

    fn col_select(&mut self, ci: usize, ri: usize, cx: &mut Context<Self>) {
        let Some(col) = self.columns.get_mut(ci) else {
            return;
        };
        if col.rows.is_empty() {
            return;
        }
        let ri = ri.min(col.rows.len() - 1);
        col.cursor = Some(ri);
        col.scroll.scroll_to_item(ri, ScrollStrategy::Nearest);
        let name = col.rows[ri].name.clone();
        self.col_ix = ci;
        self.stop_restore();
        self.expand_from(ci, cx);
        if ci == 0
            && let Some(ix) = self
                .rows
                .iter()
                .position(|r| !r.is_parent && r.name == name)
        {
            self.cursor = ix;
        }
        let last = self.columns.len() - 1;
        let tail = if self.columns[last].selected().is_some_and(|r| !r.is_dir) {
            last + 1
        } else {
            last
        };
        self.col_scroll.scroll_to_item(tail);
        cx.notify();
    }

    fn col_current(&self) -> Option<usize> {
        self.columns.get(self.col_ix).and_then(|c| c.cursor)
    }

    fn col_len(&self) -> usize {
        self.columns.get(self.col_ix).map_or(0, |c| c.rows.len())
    }

    fn col_step(&mut self, delta: isize, cx: &mut Context<Self>) {
        let next = match self.col_current() {
            None => 0,
            Some(cur) => cur.saturating_add_signed(delta),
        };
        self.col_select(self.col_ix, next, cx);
    }

    fn col_left(&mut self, cx: &mut Context<Self>) {
        if self.col_ix == 0 {
            self.go_parent(cx);
            return;
        }
        self.col_ix -= 1;
        self.column_task = None;
        self.stop_restore();
        self.columns.truncate(self.col_ix + 2);
        if let Some(child) = self.columns.get_mut(self.col_ix + 1) {
            child.cursor = None;
        }
        cx.notify();
    }

    fn col_right(&mut self, cx: &mut Context<Self>) {
        let has_child = self
            .columns
            .get(self.col_ix)
            .and_then(Column::selected)
            .is_some_and(|r| r.is_dir);
        if has_child
            && self
                .columns
                .get(self.col_ix + 1)
                .is_some_and(|c| !c.rows.is_empty())
        {
            self.col_select(self.col_ix + 1, 0, cx);
        }
    }

    fn col_open(&mut self, cx: &mut Context<Self>) {
        let Some(col) = self.columns.get(self.col_ix) else {
            return;
        };
        let Some(row) = col.selected() else {
            return;
        };
        let target = col.path.join(row.name.as_ref());
        if row.is_dir {
            self.navigate(target, cx);
        } else {
            self.open_file(target, cx);
        }
    }

    pub fn open_file(&mut self, target: PathBuf, cx: &mut Context<Self>) {
        if oryn_core::vfs::is_archive_file(&target) {
            return self.navigate(target, cx);
        }
        let name = target
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        if !oryn_core::vfs::is_virtual(&target) {
            cx.emit(PaneEvent::OpenedFile(target.clone()));
            return self.finish_open(Some(target), &name, cx);
        }
        self.report(format!("Extracting \u{201c}{name}\u{201d}\u{2026}"), cx);
        let task = cx.background_spawn(async move { materialize(&target) });
        cx.spawn(async move |this, cx| {
            let path = task.await;
            let _ = this.update(cx, |p, cx| p.finish_open(path, &name, cx));
        })
        .detach();
    }

    fn finish_open(&mut self, path: Option<PathBuf>, name: &str, cx: &mut Context<Self>) {
        match path {
            Some(path) => {
                crate::opener::open(&path);
                self.report(format!("Opened \u{201c}{name}\u{201d}."), cx);
            }
            None => self.report(format!("Couldn't open \u{201c}{name}\u{201d}."), cx),
        }
    }

    pub fn set_folders_on_top(&mut self, folders: FoldersOnTop, cx: &mut Context<Self>) {
        if self.folders_on_top == folders {
            return;
        }
        self.folders_on_top = folders;
        let current = self.rows.get(self.cursor).map(|r| r.name.to_string());
        self.apply_filter(current.as_deref(), cx);
        cx.notify();
    }

    pub fn sort_by(&mut self, field: SortField, cx: &mut Context<Self>) {
        self.order = self.order.toggled(field);
        self.remember_folder_view(cx);
        self.apply_cached_media(cx);
        let current = self.rows.get(self.cursor).map(|r| r.name.to_string());
        self.apply_filter(current.as_deref(), cx);
        self.read_media_missing(cx);
        cx.notify();
    }

    pub fn op_dir(&self) -> PathBuf {
        self.op_dir_ref().to_path_buf()
    }

    fn op_dir_ref(&self) -> &Path {
        if self.view == ViewMode::Columns
            && let Some(col) = self.columns.get(self.col_ix)
        {
            return &col.path;
        }
        &self.path
    }

    pub fn cursor_entry(&self) -> Option<(String, bool)> {
        if self.view == ViewMode::Columns
            && let Some(col) = self.columns.get(self.col_ix)
        {
            return col.selected().map(|r| (r.name.to_string(), r.is_dir));
        }
        self.rows
            .get(self.cursor)
            .filter(|r| !r.is_parent)
            .map(|r| (r.name.to_string(), r.is_dir))
    }

    pub fn cursor_link(&self) -> LinkState {
        if self.view == ViewMode::Columns
            && let Some(col) = self.columns.get(self.col_ix)
        {
            return col.selected().map_or(LinkState::None, |r| r.link);
        }
        self.rows
            .get(self.cursor)
            .filter(|r| !r.is_parent)
            .map_or(LinkState::None, |r| r.link)
    }

    fn marks(&self) -> (&[Row], &Selection) {
        if self.view == ViewMode::Columns
            && self.col_ix > 0
            && let Some(col) = self.columns.get(self.col_ix)
        {
            return (&col.rows, &col.selection);
        }
        (&self.all_rows, &self.selection)
    }

    fn marks_mut(&mut self) -> (&[Row], &mut Selection) {
        let ci = self.col_ix;
        let in_columns = self.view == ViewMode::Columns && ci > 0;
        match self.columns.get_mut(ci) {
            Some(col) if in_columns => (&col.rows, &mut col.selection),
            _ => (&self.rows, &mut self.selection),
        }
    }

    fn scope(&mut self) -> Option<MarkScope<'_>> {
        if self.view != ViewMode::Columns {
            return Some(MarkScope {
                rows: &self.rows,
                selection: &mut self.selection,
                marker: &mut self.marker,
            });
        }
        let ci = self.col_ix;
        let col = self.columns.get_mut(ci)?;
        let (selection, marker) = if ci == 0 {
            (&mut self.selection, &mut self.marker)
        } else {
            (&mut col.selection, &mut col.marker)
        };
        Some(MarkScope {
            rows: &col.rows,
            selection,
            marker,
        })
    }

    fn active_cursor(&self) -> usize {
        if self.view == ViewMode::Columns {
            return self.col_current().unwrap_or(0);
        }
        self.cursor
    }

    fn pick(&mut self, from: usize, target: usize, mode: PickMode) {
        if let Some(scope) = self.scope() {
            scope
                .marker
                .pick(scope.selection, scope.rows, from, target, mode);
        }
    }

    fn reset_anchor(&mut self) {
        if let Some(scope) = self.scope() {
            scope.marker.reset();
        }
    }

    pub fn marked_mix(&self) -> (bool, bool) {
        let (rows, selection) = self.marks();
        let mut marked = rows
            .iter()
            .filter(|r| !r.is_parent && selection.contains(r.name.as_ref()))
            .peekable();
        let all_dirs = marked.peek().is_some();
        marked.fold((all_dirs, false), |(dirs, links), r| {
            (dirs && r.is_dir, links || r.link != LinkState::None)
        })
    }

    pub fn has_marks(&self) -> bool {
        !self.marks().1.is_empty()
    }

    fn marked_in(&self, dir: &Path, name: &str) -> bool {
        self.op_dir_ref() == dir && self.marks().1.contains(name)
    }

    fn column_marked(&self, ci: usize, name: &str) -> bool {
        if ci == 0 {
            return self.selection.contains(name);
        }
        self.columns
            .get(ci)
            .is_some_and(|c| c.selection.contains(name))
    }

    pub fn click_row(&mut self, ix: usize, modifiers: Modifiers, cx: &mut Context<Self>) {
        let mode = PickMode::from_keys(&ClickKeys::new(modifiers));
        self.pick(self.cursor, ix, mode);
        self.set_cursor(ix, cx);
    }

    pub fn click_column(
        &mut self,
        ci: usize,
        ri: usize,
        modifiers: Modifiers,
        cx: &mut Context<Self>,
    ) {
        if ci >= self.columns.len() {
            return;
        }
        if ci != self.col_ix {
            self.col_ix = ci;
            self.reset_anchor();
        }
        let mode = PickMode::from_keys(&ClickKeys::new(modifiers));
        self.pick(self.active_cursor(), ri, mode);
        self.col_select(ci, ri, cx);
    }

    fn selected_paths(&self) -> Option<Rc<[PathBuf]>> {
        let (_, selection) = self.marks();
        if selection.is_empty() {
            return None;
        }
        let dir = self.op_dir_ref();
        let version = selection.version();
        let mut cache = self.selected_cache.borrow_mut();
        if let Some(hit) = cache.as_ref()
            && hit.dir == dir
            && hit.version == version
        {
            return Some(hit.paths.clone());
        }
        let mut names: Vec<&str> = selection.names().collect();
        names.sort_unstable();
        let paths: Rc<[PathBuf]> = names.into_iter().map(|n| dir.join(n)).collect();
        *cache = Some(SelectedPaths {
            dir: dir.to_path_buf(),
            version,
            paths: paths.clone(),
        });
        Some(paths)
    }

    pub fn targets(&self) -> Vec<PathBuf> {
        if let Some(paths) = self.selected_paths() {
            return paths.to_vec();
        }
        let dir = self.op_dir();
        self.cursor_entry()
            .map(|(n, _)| vec![dir.join(n)])
            .unwrap_or_default()
    }

    pub fn refresh(&mut self, focus: Option<&str>, cx: &mut Context<Self>) {
        if self.pending.is_some() {
            return;
        }
        if self.flat.is_some() {
            let keep = focus
                .map(str::to_string)
                .or_else(|| self.rows.get(self.cursor).map(|r| r.name.to_string()));
            return self.start_walk(keep, true, cx);
        }
        let focus = focus.map(str::to_string);
        SizeStore::invalidate(cx, &self.path);
        let read = read_listing(self.path.clone(), cx);
        self.refresh_task = Some(cx.spawn(async move |this, cx| {
            let outcome = read.await;
            let _ = this.update(cx, |p, cx| p.finish_refresh(focus.as_deref(), outcome, cx));
        }));
    }

    fn finish_refresh(
        &mut self,
        focus: Option<&str>,
        outcome: Result<Vec<Row>, String>,
        cx: &mut Context<Self>,
    ) {
        match outcome {
            Ok(mut items) => {
                let keep = focus
                    .map(str::to_string)
                    .or_else(|| self.rows.get(self.cursor).map(|r| r.name.to_string()));
                if !self.show_hidden {
                    items.retain(|r| !r.hidden);
                }
                let mut rows = Vec::with_capacity(items.len() + 1);
                if let Some(parent) = self.all_rows.first().filter(|r| r.is_parent) {
                    rows.push(parent.clone());
                }
                rows.extend(items);
                self.all_rows = rows;
                self.error = None;
                if self
                    .preview
                    .as_ref()
                    .is_some_and(|l| l.size.is_none() && l.mtime_ms == 0)
                {
                    self.preview = None;
                    self.preview_task = None;
                }
                self.apply_cached_sizes(cx);
                self.apply_cached_media(cx);
                self.selection.retain(&self.all_rows);
                self.marker.retain(&self.all_rows);
                let old = self.cursor;
                self.arrange_in_place(keep.as_deref());
                let found = keep
                    .as_deref()
                    .is_some_and(|k| self.rows.iter().any(|r| r.name.as_ref() == k));
                if !found && !self.rows.is_empty() {
                    self.cursor = old.min(self.rows.len() - 1);
                    self.scroll
                        .scroll_to_item(self.scroll_target(), ScrollStrategy::Nearest);
                } else if focus.is_some() {
                    self.scroll
                        .scroll_to_item(self.scroll_target(), ScrollStrategy::Center);
                }
                self.reset_columns(cx);
            }
            Err(err) => {
                self.error = Some(plain_error(&format!("Can't open this folder: {err}")).into())
            }
        }
        self.decorate(cx);
        self.measure_missing(cx);
        self.read_media_missing(cx);
        cx.notify();
    }

    pub fn clear_marks(&mut self) {
        self.selection.clear();
        self.marker.reset();
        for col in &mut self.columns {
            col.selection.clear();
            col.marker.reset();
        }
    }

    pub(crate) fn drag_item(&self, dir: PathBuf, row: &Row) -> DragItem {
        let paths = self
            .marked_in(&dir, &row.name)
            .then(|| self.selected_paths())
            .flatten()
            .unwrap_or_else(|| Rc::from([dir.join(row.name.as_ref())]));
        DragItem {
            paths,
            name: row.name.clone(),
            is_dir: row.is_dir,
        }
    }

    pub(crate) fn drag_preview(
        item: &DragItem,
        _: Point<Pixels>,
        _: &mut Window,
        cx: &mut App,
    ) -> Entity<DragPreview> {
        let n = item.paths.len();
        let label: SharedString = if n > 1 {
            format!("{n} items").into()
        } else {
            item.name.clone()
        };
        cx.new(|_| DragPreview {
            label,
            name: item.name.clone(),
            is_dir: item.is_dir,
        })
    }

    pub fn set_spring(&mut self, enabled: bool, delay: Delay, cx: &mut Context<Self>) {
        self.spring.enabled = enabled;
        self.spring.delay = delay;
        if !enabled {
            self.spring_end(cx);
        }
    }

    pub fn spring_target(&self) -> Option<&Path> {
        self.spring.timer.target()
    }

    pub(crate) fn spring_move(&mut self, dir: &Path, inside: bool, cx: &mut Context<Self>) {
        if !inside {
            if self.spring.timer.leave(dir) {
                self.spring.task = None;
                cx.notify();
            }
            return;
        }
        if !self.spring.enabled || !self.spring.timer.hover(dir) {
            return;
        }
        let wait = self.spring.delay.duration();
        self.spring.task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(wait).await;
            this.update(cx, |this, cx| this.spring_open(cx)).ok();
        }));
        cx.notify();
    }

    fn spring_open(&mut self, cx: &mut Context<Self>) {
        self.spring.task = None;
        if let Some(dir) = self.spring.timer.take()
            && cx.has_active_drag()
        {
            let from = (self.destination().to_path_buf(), self.back.len());
            self.spring.origin.get_or_insert(from);
            self.navigate(dir, cx);
        }
        cx.notify();
    }

    pub fn spring_end(&mut self, cx: &mut Context<Self>) {
        self.spring.timer.clear();
        self.spring.task = None;
        self.spring.origin = None;
        cx.notify();
    }

    pub fn spring_cancel(&mut self, cx: &mut Context<Self>) {
        let origin = self.spring.origin.take();
        self.spring_end(cx);
        if let Some((path, depth)) = origin {
            self.back.truncate(depth);
            self.forward.clear();
            self.load(path, None, cx);
        }
    }

    fn drop_files(&mut self, ext: &ExternalPaths, cx: &mut Context<Self>) {
        let dir = self.op_dir();
        let paths = dropped_files(ext, cx);
        cx.emit(PaneEvent::Drop { paths, dir });
    }

    fn emit_drop(&mut self, paths: Vec<PathBuf>, dir: PathBuf, cx: &mut Context<Self>) {
        cx.emit(PaneEvent::Drop { paths, dir });
    }

    fn drop_into(&mut self, dir: PathBuf, item: &DragItem, cx: &mut Context<Self>) {
        let paths: Vec<PathBuf> = item.paths().into_iter().filter(|p| p != &dir).collect();
        if !paths.is_empty() {
            cx.emit(PaneEvent::Drop { paths, dir });
        }
    }

    fn context_row(
        &mut self,
        ix: usize,
        pos: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        window.focus(&self.focus, cx);
        if !self.is_marked(ix) {
            self.set_cursor(ix, cx);
        }
        let on_item = self.rows.get(ix).is_some_and(|r| !r.is_parent);
        cx.emit(PaneEvent::ContextMenu(pos, on_item));
    }

    pub fn report_after_load(&mut self, text: String) {
        self.queued_notice = Some(plain_error(&text).into());
    }

    pub fn report(&mut self, text: String, cx: &mut Context<Self>) {
        self.notice = Some(plain_error(&text).into());
        cx.notify();
    }

    pub fn apply_mask(&mut self, mask: &str, selecting: bool, cx: &mut Context<Self>) {
        let (rows, selection) = self.marks_mut();
        let text = selection.apply_mask(rows, mask, selecting);
        self.reset_anchor();
        self.report(text, cx);
    }

    fn invert_selection(&mut self, _: &InvertSelection, _: &mut Window, cx: &mut Context<Self>) {
        let (rows, selection) = self.marks_mut();
        let text = selection.invert(rows);
        self.reset_anchor();
        self.report(text, cx);
    }

    fn clear_selection(&mut self, _: &ClearSelection, _: &mut Window, cx: &mut Context<Self>) {
        let text = self.marks_mut().1.clear();
        self.reset_anchor();
        self.report(text, cx);
    }

    fn select_by_extension(
        &mut self,
        _: &SelectByExtension,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let cursor = self.cursor_row().cloned();
        let (rows, selection) = self.marks_mut();
        let text = selection
            .select_by_extension(rows, cursor.as_ref())
            .unwrap_or_else(|| "Put the cursor on a file first.".to_string());
        self.reset_anchor();
        self.report(text, cx);
    }

    pub fn is_marked(&self, ix: usize) -> bool {
        self.rows
            .get(ix)
            .is_some_and(|r| !r.is_parent && self.selection.contains(&r.name))
    }

    pub fn set_filter(&mut self, text: &str, cx: &mut Context<Self>) {
        if self.filter == text {
            return;
        }
        self.filter = text.to_string();
        self.apply_filter(None, cx);
        cx.notify();
    }

    pub fn navigate(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        if path == self.destination() {
            return;
        }
        let here = self.settled_path();
        self.back.extend(here);
        self.forward.clear();
        self.load(path, None, cx);
    }

    pub fn reveal(&mut self, path: &Path, cx: &mut Context<Self>) {
        let (Some(dir), Some(name)) = (path.parent(), path.file_name()) else {
            return;
        };
        let name = name.to_string_lossy().into_owned();
        if dir == self.path {
            self.refresh(Some(&name), cx);
            return;
        }
        let here = self.settled_path();
        self.back.extend(here);
        self.forward.clear();
        self.load(dir.to_path_buf(), Some(&name), cx);
    }

    pub fn closed_snapshot(&self, side: u8, index: usize) -> ClosedTab {
        ClosedTab {
            side,
            index,
            path: self.path.clone(),
            back: self.back.clone(),
            forward: self.forward.clone(),
            view: self.view.name().into(),
            cursor_name: self.cursor_entry().map(|(name, _)| name),
        }
    }

    pub fn restore_closed(&mut self, tab: &ClosedTab, path: PathBuf, cx: &mut Context<Self>) {
        self.back = tab.back.clone();
        self.forward = tab.forward.clone();
        self.wanted_view = Some(ViewMode::from_name(&tab.view));
        self.load(path, tab.cursor_name.as_deref(), cx);
    }

    pub fn can_go_back(&self) -> bool {
        !self.back.is_empty()
    }

    pub fn can_go_forward(&self) -> bool {
        !self.forward.is_empty()
    }

    pub fn back_list(&self) -> Vec<PathBuf> {
        history::nearest(&self.back)
    }

    pub fn forward_list(&self) -> Vec<PathBuf> {
        history::nearest(&self.forward)
    }

    pub fn go_back(&mut self, cx: &mut Context<Self>) {
        self.go_back_steps(1, cx);
    }

    pub fn go_forward(&mut self, cx: &mut Context<Self>) {
        self.go_forward_steps(1, cx);
    }

    pub fn go_back_steps(&mut self, count: usize, cx: &mut Context<Self>) {
        let here = self.settled_path();
        if let Some(target) = history::step(&mut self.back, &mut self.forward, here, count) {
            self.load(target, None, cx);
        }
    }

    pub fn go_forward_steps(&mut self, count: usize, cx: &mut Context<Self>) {
        let here = self.settled_path();
        if let Some(target) = history::step(&mut self.forward, &mut self.back, here, count) {
            self.load(target, None, cx);
        }
    }

    pub fn title(&self) -> SharedString {
        Self::title_of(&self.path)
    }

    pub fn title_of(path: &Path) -> SharedString {
        if let Some((id, dir)) = mount::parse(path)
            && dir == "/"
        {
            return mount::name(&id).unwrap_or(id).into();
        }
        path.file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_else(|| path.to_string_lossy().to_string())
            .into()
    }

    fn cursor_row(&self) -> Option<&Row> {
        if self.view == ViewMode::Columns {
            return self.columns.get(self.col_ix).and_then(Column::selected);
        }
        self.rows.get(self.cursor)
    }

    pub fn marked_summary(&self) -> (usize, u64) {
        let (rows, selection) = self.marks();
        let sum = selection.summary(rows);
        (sum.sel_count, sum.sel_bytes)
    }

    pub fn totals(&self) -> (usize, u64) {
        self.rows
            .iter()
            .filter(|r| !r.is_parent)
            .fold((0, 0), |(n, s), r| (n + 1, s + r.size.unwrap_or(0)))
    }

    fn set_cursor(&mut self, ix: usize, cx: &mut Context<Self>) {
        if self.rows.is_empty() {
            return;
        }
        self.cursor = ix.min(self.rows.len() - 1);
        self.scroll
            .scroll_to_item(self.scroll_target(), ScrollStrategy::Nearest);
        cx.notify();
    }

    fn page_rows(&self, window: &Window) -> usize {
        let row = if self.view == ViewMode::List {
            self.row_height.pixels()
        } else {
            RowHeight::Normal.pixels()
        };
        ((crate::scale::logical(window.viewport_size().height.as_f32()) - 260.0) / row).max(5.0)
            as usize
    }

    fn grid_cols(&self) -> usize {
        let inner = (self.grid_width - GRID_PAD * 2.0 + TILE_GAP).max(0.0);
        ((inner / (self.tile_min() + TILE_GAP)).floor() as usize).max(1)
    }

    fn vertical_step(&self) -> usize {
        if self.view == ViewMode::Grid {
            self.grid_cols()
        } else {
            1
        }
    }

    fn scroll_target(&self) -> usize {
        if self.view == ViewMode::Grid {
            self.cursor / self.grid_cols()
        } else {
            self.cursor
        }
    }

    pub fn cursor_file(&self) -> Option<PathBuf> {
        let (name, is_dir) = self.cursor_entry()?;
        (!is_dir).then(|| self.op_dir().join(name))
    }

    pub fn step_file(&mut self, delta: isize, cx: &mut Context<Self>) -> Option<PathBuf> {
        if self.view == ViewMode::Columns {
            self.col_step(delta, cx);
        } else {
            let mut i = self.cursor as isize;
            loop {
                i += delta;
                let row = self.rows.get(usize::try_from(i).ok()?)?;
                if !row.is_parent && !row.is_dir {
                    break;
                }
            }
            self.set_cursor(i as usize, cx);
        }
        self.cursor_file()
    }

    fn clear_type(&mut self, cx: &mut Context<Self>) {
        self.type_buf.clear();
        self.type_miss = false;
        self.type_clear = None;
        cx.notify();
    }

    fn type_char(&mut self, c: char, cx: &mut Context<Self>) {
        let now = cx
            .background_executor()
            .now()
            .duration_since(self.type_epoch)
            .as_millis() as u64;
        let typed = self.type_buf.push(c, now);
        let columns = self.view == ViewMode::Columns;
        let (list, current) = match self.columns.get(self.col_ix).filter(|_| columns) {
            Some(col) => (&col.rows, col.cursor),
            None => (&self.rows, Some(self.cursor)),
        };
        let rows: Vec<usize> = (0..list.len()).filter(|&ix| !list[ix].is_parent).collect();
        let names: Vec<&str> = rows.iter().map(|&ix| list[ix].name.as_ref()).collect();
        let at = rows.iter().position(|&ix| Some(ix) == current).unwrap_or(0);
        let hit = type_jump::jump(&names, &typed, at).map(|k| rows[k]);
        self.type_miss = hit.is_none();
        if let Some(ix) = hit {
            if columns {
                self.col_select(self.col_ix, ix, cx);
            } else {
                self.set_cursor(ix, cx);
            }
            self.reset_anchor();
        }
        self.type_clear = Some(cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(type_jump::RESET_MS))
                .await;
            this.update(cx, |pane, cx| pane.clear_type(cx)).ok();
        }));
        cx.notify();
    }

    fn on_type_key(&mut self, ev: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        let m = ev.keystroke.modifiers;
        if m.control || m.platform || m.alt {
            return;
        }
        let typed = ev
            .keystroke
            .key_char
            .as_deref()
            .and_then(|s| s.chars().next())
            .filter(|c| !c.is_control() && *c != ' ');
        if let Some(c) = typed {
            self.type_char(c, cx);
        }
    }

    fn type_space(&mut self, _: &TypeSpace, _: &mut Window, cx: &mut Context<Self>) {
        self.type_char(' ', cx);
    }

    fn render_type_badge(&self, p: &Palette) -> impl IntoElement {
        let miss = self.type_miss;
        div()
            .absolute()
            .bottom(px(10.0))
            .left(px(14.0))
            .debug_selector(move || {
                (if miss {
                    "type-jump-miss"
                } else {
                    "type-jump-badge"
                })
                .into()
            })
            .px(px(9.0))
            .py(px(3.0))
            .rounded(px(8.0))
            .bg(p.control)
            .border_1()
            .border_color(if miss {
                hex(0xff453a)
            } else {
                p.control_border
            })
            .text_size(px(12.0))
            .text_color(if miss {
                p.tone(0xff453a)
            } else {
                p.text_strong
            })
            .child(SharedString::from(self.type_buf.text().to_string()))
    }

    fn walk(&mut self, step: Step, extend: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.clear_type(cx);
        if !extend {
            step(self, window, cx);
            self.reset_anchor();
            return;
        }
        let from = self.active_cursor();
        step(self, window, cx);
        let target = self.active_cursor();
        self.pick(from, target, PickMode::Extend);
        self.notice = None;
        cx.notify();
    }

    fn step_up(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        if self.view == ViewMode::Columns {
            return self.col_step(-1, cx);
        }
        let step = self.vertical_step();
        if self.cursor >= step {
            self.set_cursor(self.cursor - step, cx);
        }
    }

    fn step_down(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        if self.view == ViewMode::Columns {
            return self.col_step(1, cx);
        }
        let step = self.vertical_step();
        if self.cursor + step < self.rows.len() {
            self.set_cursor(self.cursor + step, cx);
        }
    }

    fn step_left(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        match self.view {
            ViewMode::Grid => self.set_cursor(self.cursor.saturating_sub(1), cx),
            ViewMode::Columns => self.col_left(cx),
            ViewMode::List => {}
        }
    }

    fn step_right(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        match self.view {
            ViewMode::Grid => self.set_cursor(self.cursor + 1, cx),
            ViewMode::Columns => self.col_right(cx),
            ViewMode::List => {}
        }
    }

    fn step_page_up(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let n = self.page_rows(window);
        if self.view == ViewMode::Columns {
            return self.col_step(-(n as isize), cx);
        }
        self.set_cursor(self.cursor.saturating_sub(n), cx);
    }

    fn step_page_down(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let n = self.page_rows(window);
        if self.view == ViewMode::Columns {
            return self.col_step(n as isize, cx);
        }
        self.set_cursor(self.cursor + n, cx);
    }

    fn step_home(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        if self.view == ViewMode::Columns {
            return self.col_select(self.col_ix, 0, cx);
        }
        self.set_cursor(0, cx);
    }

    fn step_end(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        if self.view == ViewMode::Columns {
            return self.col_select(self.col_ix, self.col_len(), cx);
        }
        self.set_cursor(usize::MAX, cx);
    }

    fn move_up(&mut self, _: &MoveUp, w: &mut Window, cx: &mut Context<Self>) {
        self.walk(Self::step_up, false, w, cx);
    }

    fn move_down(&mut self, _: &MoveDown, w: &mut Window, cx: &mut Context<Self>) {
        self.walk(Self::step_down, false, w, cx);
    }

    fn move_left(&mut self, _: &MoveLeft, w: &mut Window, cx: &mut Context<Self>) {
        self.walk(Self::step_left, false, w, cx);
    }

    fn move_right(&mut self, _: &MoveRight, w: &mut Window, cx: &mut Context<Self>) {
        self.walk(Self::step_right, false, w, cx);
    }

    fn page_up(&mut self, _: &PageUp, w: &mut Window, cx: &mut Context<Self>) {
        self.walk(Self::step_page_up, false, w, cx);
    }

    fn page_down(&mut self, _: &PageDown, w: &mut Window, cx: &mut Context<Self>) {
        self.walk(Self::step_page_down, false, w, cx);
    }

    fn home(&mut self, _: &MoveHome, w: &mut Window, cx: &mut Context<Self>) {
        self.walk(Self::step_home, false, w, cx);
    }

    fn end(&mut self, _: &MoveEnd, w: &mut Window, cx: &mut Context<Self>) {
        self.walk(Self::step_end, false, w, cx);
    }

    fn select_up(&mut self, _: &SelectUp, w: &mut Window, cx: &mut Context<Self>) {
        self.walk(Self::step_up, true, w, cx);
    }

    fn select_down(&mut self, _: &SelectDown, w: &mut Window, cx: &mut Context<Self>) {
        self.walk(Self::step_down, true, w, cx);
    }

    fn select_left(&mut self, _: &SelectLeft, w: &mut Window, cx: &mut Context<Self>) {
        if self.view == ViewMode::Grid {
            self.walk(Self::step_left, true, w, cx);
        }
    }

    fn select_right(&mut self, _: &SelectRight, w: &mut Window, cx: &mut Context<Self>) {
        if self.view == ViewMode::Grid {
            self.walk(Self::step_right, true, w, cx);
        }
    }

    fn select_page_up(&mut self, _: &SelectPageUp, w: &mut Window, cx: &mut Context<Self>) {
        self.walk(Self::step_page_up, true, w, cx);
    }

    fn select_page_down(&mut self, _: &SelectPageDown, w: &mut Window, cx: &mut Context<Self>) {
        self.walk(Self::step_page_down, true, w, cx);
    }

    fn select_home(&mut self, _: &SelectHome, w: &mut Window, cx: &mut Context<Self>) {
        self.walk(Self::step_home, true, w, cx);
    }

    fn select_end(&mut self, _: &SelectEnd, w: &mut Window, cx: &mut Context<Self>) {
        self.walk(Self::step_end, true, w, cx);
    }

    fn toggle_mark(&mut self, _: &ToggleMark, w: &mut Window, cx: &mut Context<Self>) {
        let at = self.active_cursor();
        if let Some(scope) = self.scope() {
            scope.selection.toggle_at(scope.rows, at);
        }
        self.notice = None;
        self.walk(Self::step_down, false, w, cx);
        cx.notify();
    }

    fn mark_all(&mut self, _: &MarkAll, _: &mut Window, cx: &mut Context<Self>) {
        let (rows, selection) = self.marks_mut();
        let sum = selection.summary(rows);
        if sum.sel_count == sum.total_files + sum.total_dirs {
            selection.deselect_all(rows);
        } else {
            selection.select_all(rows);
        }
        self.reset_anchor();
        cx.notify();
    }

    fn open_entry(&mut self, _: &OpenEntry, _: &mut Window, cx: &mut Context<Self>) {
        if self.view == ViewMode::Columns {
            return self.col_open(cx);
        }
        self.open_at(self.cursor, cx);
    }

    fn open_at(&mut self, ix: usize, cx: &mut Context<Self>) {
        let Some(row) = self.rows.get(ix).cloned() else {
            return;
        };
        let target = self.path.join(row.name.as_ref());
        if row.is_parent {
            self.go_parent(cx);
        } else if row.is_dir {
            self.navigate(target, cx);
        } else {
            self.open_file(target, cx);
        }
    }

    pub fn parent_path(&self) -> Option<PathBuf> {
        if at_server_root(self.destination()) {
            return None;
        }
        self.destination().parent().map(Path::to_path_buf)
    }

    pub fn go_parent(&mut self, cx: &mut Context<Self>) {
        let Some(parent) = self.parent_path() else {
            return;
        };
        let from = self.title().to_string();
        let here = self.settled_path();
        self.back.extend(here);
        self.forward.clear();
        self.load(parent, Some(&from), cx);
    }

    fn open_in_tab(&self, ix: usize, cx: &mut Context<Self>) {
        if let Some(row) = self.rows.get(ix) {
            self.emit_tab(row, &self.path, cx);
        }
    }

    fn open_column_in_tab(&self, ci: usize, ri: usize, cx: &mut Context<Self>) {
        let col = self.columns.get(ci);
        if let Some((col, row)) = col.and_then(|col| Some((col, col.rows.get(ri)?))) {
            self.emit_tab(row, &col.path, cx);
        }
    }

    #[cfg(test)]
    pub fn lose_rows_for_test(&mut self) {
        self.rows.clear();
        self.columns.clear();
    }

    fn emit_tab(&self, row: &Row, dir: &Path, cx: &mut Context<Self>) {
        let target = if row.is_parent {
            self.parent_path()
        } else if row.is_dir {
            Some(dir.join(row.name.as_ref()))
        } else {
            None
        };
        if let Some(path) = target {
            cx.emit(PaneEvent::OpenTab(path));
        }
    }

    pub fn folder_targets(&self) -> Vec<PathBuf> {
        let dir = self.op_dir();
        let (_, selection) = self.marks();
        if selection.is_empty() {
            return self
                .cursor_entry()
                .filter(|(_, is_dir)| *is_dir)
                .map(|(name, _)| vec![dir.join(name)])
                .unwrap_or_default();
        }
        self.shown_rows()
            .iter()
            .filter(|r| r.is_dir && !r.is_parent && selection.contains(r.name.as_ref()))
            .map(|r| dir.join(r.name.as_ref()))
            .collect()
    }

    fn shown_rows(&self) -> &[Row] {
        match self.columns.get(self.col_ix) {
            Some(col) if self.view == ViewMode::Columns && self.col_ix > 0 => &col.rows,
            _ => &self.rows,
        }
    }

    fn header_cell(
        &self,
        id: &'static str,
        label: &'static str,
        field: SortField,
        p: &Palette,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let active = self.order.field == field;
        let arrow = if self.order.ascending {
            "\u{25b4}"
        } else {
            "\u{25be}"
        };
        div()
            .id(id)
            .debug_selector(move || id.into())
            .role(Role::Button)
            .aria_label(format!("Sort by {}", label.to_lowercase()))
            .flex()
            .items_center()
            .gap(px(4.0))
            .min_w_0()
            .cursor_pointer()
            .when(active, |d| d.text_color(p.text_secondary))
            .hover(|s| s.text_color(p.text_strong))
            .on_click(cx.listener(move |this, _, window, cx| {
                this.sort_by(field, cx);
                window.focus(&this.focus, cx);
            }))
            .child(
                div()
                    .debug_selector(move || format!("label-{id}"))
                    .min_w_0()
                    .truncate()
                    .child(label),
            )
            .when(active, |d| {
                d.child(
                    div()
                        .debug_selector(move || format!("arrow-{id}"))
                        .flex_none()
                        .text_size(px(9.0))
                        .child(arrow),
                )
            })
    }

    fn render_header(&self, p: &Palette, cx: &mut Context<Self>) -> impl IntoElement {
        let this = cx.entity().downgrade();
        div()
            .flex()
            .flex_none()
            .items_center()
            .gap(px(12.0))
            .h(px(31.0))
            .px(px(16.0))
            .border_b_1()
            .border_color(p.divider)
            .text_size(px(11.5))
            .font_weight(FontWeight::MEDIUM)
            .text_color(p.text_muted)
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(|this, ev: &MouseDownEvent, window, cx| {
                    cx.stop_propagation();
                    window.focus(&this.focus, cx);
                    cx.emit(PaneEvent::HeaderMenu(ev.position));
                }),
            )
            .child(
                div()
                    .debug_selector(|| "head-name".into())
                    .flex_1()
                    .min_w(px(NAME_MIN))
                    .child(self.header_cell("sort-name", "Name", SortField::Name, p, cx)),
            )
            .when(self.is_flat(), |d| {
                d.child(
                    meta_cell(FOLDER_COL)
                        .id("flat-folder-head")
                        .debug_selector(|| "flat-folder-head".into())
                        .child("Folder"),
                )
            })
            .when(self.show_dimensions, |d| {
                d.child(
                    meta_cell(DIMS_COL)
                        .debug_selector(|| "head-dims".into())
                        .flex()
                        .justify_end()
                        .child(self.header_cell(
                            "sort-dims",
                            "Dimensions",
                            SortField::Dimensions,
                            p,
                            cx,
                        )),
                )
            })
            .when(self.show_length, |d| {
                d.child(
                    meta_cell(LENGTH_COL)
                        .debug_selector(|| "head-length".into())
                        .flex()
                        .justify_end()
                        .child(self.header_cell("sort-length", "Length", SortField::Length, p, cx)),
                )
            })
            .child(
                meta_cell(DATE_COL)
                    .relative()
                    .debug_selector(|| "head-date".into())
                    .flex()
                    .justify_end()
                    .child(
                        canvas(
                            move |bounds, _, cx| {
                                let w = crate::scale::logical(bounds.size.width.as_f32());
                                let _ = this.update(cx, |pane, cx| {
                                    if (pane.date_head_w - w).abs() > 0.5 {
                                        pane.date_head_w = w;
                                        cx.notify();
                                    }
                                });
                            },
                            |_, _, _, _| {},
                        )
                        .absolute()
                        .size_full(),
                    )
                    .child(self.header_cell(
                        "sort-date",
                        date_head_label(self.date_head_w),
                        SortField::Date,
                        p,
                        cx,
                    )),
            )
            .child(
                div()
                    .debug_selector(|| "head-size".into())
                    .w(px(SIZE_COL))
                    .flex_none()
                    .flex()
                    .justify_end()
                    .child(self.header_cell("sort-size", "Size", SortField::Size, p, cx)),
            )
    }

    fn thumb_key(&self, row: &Row, dir: &Path, edge: u32) -> Option<oryn_core::thumbs::Key> {
        (!row.is_dir && !row.is_parent && row.cloud != CloudState::Placeholder)
            .then(|| {
                crate::thumbs::key_for(&dir.join(row.name.as_ref()), row.size, row.mtime_ms, edge)
            })
            .flatten()
    }

    fn ready_thumb(
        &self,
        row: &Row,
        dir: &Path,
        edge: u32,
    ) -> Option<std::sync::Arc<gpui_kit::RenderImage>> {
        self.thumb_key(row, dir, edge)
            .and_then(|k| self.thumbs.ready(&k))
    }

    fn grid_edge(&self) -> u32 {
        crate::thumbs::grid_edge(self.icon)
    }

    fn want_grid_thumbs(
        &mut self,
        lines: std::ops::Range<usize>,
        cols: usize,
        cx: &mut Context<Self>,
    ) {
        let mut keys: Vec<_> = lines
            .flat_map(|line| line * cols..((line + 1) * cols).min(self.rows.len()))
            .filter_map(|ix| self.thumb_key(&self.rows[ix], &self.path, self.grid_edge()))
            .collect();
        keys.extend(self.panel_thumb_key());
        self.thumbs.want(keys);
        self.start_thumbs(cx);
    }

    fn panel_thumb_key(&self) -> Option<oryn_core::thumbs::Key> {
        let Target::File(row) = self.preview_target() else {
            return None;
        };
        let dir = self.cursor_dir();
        (self.preview_shown && listing_is_local(dir))
            .then(|| self.thumb_key(&row, dir, crate::thumbs::INSPECTOR_EDGE))
            .flatten()
    }

    #[cfg(test)]
    pub(crate) fn panel_thumb_ready(&self) -> bool {
        self.panel_thumb_key()
            .is_some_and(|k| self.thumbs.ready(&k).is_some())
    }

    fn want_inspector_thumb(&mut self, cx: &mut Context<Self>) {
        let keys: Vec<_> = self
            .columns
            .last()
            .and_then(|c| {
                c.selected()
                    .and_then(|r| self.thumb_key(r, &c.path, crate::thumbs::INSPECTOR_EDGE))
            })
            .into_iter()
            .chain(self.panel_thumb_key())
            .collect();
        self.thumbs.want(keys);
        self.start_thumbs(cx);
    }

    fn start_thumbs(&mut self, cx: &mut Context<Self>) {
        while let Some(key) = self.thumbs.next() {
            let dir = self.thumbs.dir().map(Path::to_path_buf);
            let job = key.clone();
            cx.spawn(async move |this, cx| {
                let loaded = cx
                    .background_spawn(async move { crate::thumbs::load(&job, dir.as_deref()) })
                    .await;
                this.update(cx, |pane, cx| {
                    pane.thumbs.finish(key, loaded);
                    pane.start_thumbs(cx);
                    cx.notify();
                })
                .ok();
            })
            .detach();
        }
    }

    #[cfg(test)]
    pub fn thumb_pixel(&self, path: &Path) -> Option<[u8; 4]> {
        self.thumbs.pixel(path)
    }

    fn render_tile(
        &self,
        ix: usize,
        width: f32,
        active: bool,
        p: &Palette,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let row = &self.rows[ix];
        let marked = self.is_marked(ix);
        let is_cursor = ix == self.cursor;
        div()
            .id(ix)
            .debug_selector(|| format!("row-{}", row.name))
            .role(Role::ListItem)
            .aria_label(SharedString::from(if row.is_parent {
                "Parent folder".to_string()
            } else {
                row.name.to_string()
            }))
            .aria_selected(marked || is_cursor)
            .flex()
            .flex_col()
            .flex_none()
            .items_center()
            .justify_center()
            .gap(px(6.0))
            .w(px(width))
            .h(px(self.tile_height()))
            .px(px(6.0))
            .pt(px(10.0))
            .pb(px(8.0))
            .rounded(px(10.0))
            .border_1()
            .border_color(black_alpha(0.0))
            .when(marked && is_cursor, |d| d.bg(with_alpha(p.accent, 0.34)))
            .when(marked && !is_cursor, |d| d.bg(p.accent_soft))
            .when(is_cursor && active, |d| {
                d.border_color(with_alpha(p.accent, 0.6))
            })
            .when(!marked && is_cursor && active, |d| d.bg(p.ink(0.08)))
            .when(!marked && is_cursor && !active, |d| d.bg(p.ink(0.05)))
            .when(!marked && !is_cursor, |d| d.hover(|s| s.bg(p.ink(0.06))))
            .on_click(cx.listener(move |this, ev: &ClickEvent, window, cx| {
                window.focus(&this.focus, cx);
                this.click_row(ix, ev.modifiers(), cx);
                if ev.click_count() >= 2 {
                    this.open_at(ix, cx);
                }
            }))
            .on_aux_click(cx.listener(move |this, ev: &ClickEvent, _, cx| {
                if ev.is_middle_click() {
                    this.open_in_tab(ix, cx);
                }
            }))
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |this, ev: &MouseDownEvent, window, cx| {
                    cx.stop_propagation();
                    this.context_row(ix, ev.position, window, cx);
                }),
            )
            .when(!row.is_parent, |d| {
                d.on_drag(self.drag_item(self.path.clone(), row), Self::drag_preview)
                    .external_drag_payload(|item: &DragItem, _, _| item.offered())
            })
            .when(row.is_dir && !row.is_parent, |d| {
                let dir = self.path.join(row.name.as_ref());
                let armed = self.spring_target() == Some(dir.as_path());
                let watch = dir.clone();
                let into = dir.clone();
                let d = file_drop_target(d, into, cx, |pane, paths, dir, _, cx| {
                    pane.emit_drop(paths, dir, cx)
                });
                d.drag_over::<DragItem>(|s, _, _, cx| {
                    let p = palette(cx);
                    s.bg(with_alpha(p.accent, 0.35))
                })
                .on_drag_move::<DragItem>(cx.listener(
                    move |this, ev: &DragMoveEvent<DragItem>, _, cx| {
                        let inside = ev.bounds.contains(&ev.event.position);
                        this.spring_move(&watch, inside, cx);
                    },
                ))
                .on_drop(cx.listener(move |this, item: &DragItem, _, cx| {
                    cx.stop_propagation();
                    this.drop_into(dir.clone(), item, cx);
                }))
                .when(armed, |d| d.child(spring_pulse(&row.name, p.accent)))
            })
            .relative()
            .children(cloud_badge(row, p).map(|badge| {
                div()
                    .absolute()
                    .top(px(6.0))
                    .right(px(6.0))
                    .child(badge)
                    .into_any_element()
            }))
            .children(link_badge(row, p).map(|badge| {
                div()
                    .absolute()
                    .top(px(6.0))
                    .left(px(6.0))
                    .child(badge)
                    .into_any_element()
            }))
            .child(grid_thumbnail(
                &row.name,
                row.is_dir || row.is_parent,
                f32::from(self.icon) * 0.8,
                f32::from(self.icon),
                self.ready_thumb(row, &self.path, self.grid_edge()),
                p,
            ))
            .child(
                div()
                    .w_full()
                    .max_w(px(self.tile_min() - 6.0))
                    .flex_none()
                    .h(px(30.0))
                    .overflow_hidden()
                    .text_center()
                    .text_size(px(11.0))
                    .line_height(px(14.3))
                    .text_color(dimmed(if marked { p.text_strong } else { p.text }, row))
                    .child(row.name.clone()),
            )
    }

    fn render_grid(&self, cx: &mut Context<Self>) -> AnyElement {
        let cols = self.grid_cols();
        let count = self.rows.len();
        let lines = count.div_ceil(cols);
        let width = crate::scale::logical(self.grid_width);
        let tile_w = ((width - GRID_PAD * 2.0 - TILE_GAP * (cols as f32 - 1.0)) / cols as f32)
            .max(self.tile_min());
        let this = cx.entity().downgrade();
        let zoom = this.clone();
        div()
            .relative()
            .flex_1()
            .min_h_0()
            .child(
                canvas(
                    move |bounds, _, cx| {
                        let w = bounds.size.width.as_f32();
                        if let Some(this) = this.upgrade() {
                            this.update(cx, |pane, cx| {
                                if (pane.grid_width - w).abs() > 0.5 {
                                    pane.grid_width = w;
                                    cx.notify();
                                }
                            });
                        }
                    },
                    move |bounds, _, window, _| {
                        let zoom = zoom.clone();
                        window.on_mouse_event(move |ev: &ScrollEvent, phase, window, cx| {
                            if !phase.capture()
                                || !ev.modifiers.secondary(cx)
                                || !bounds.contains(&ev.position)
                            {
                                return;
                            }
                            let up = ev.delta.pixel_delta(window.line_height()).y.as_f32();
                            zoom.update(cx, |pane, cx| {
                                pane.zoom(if up > 0.0 { 1 } else { -1 }, cx)
                            })
                            .ok();
                            cx.stop_propagation();
                        });
                    },
                )
                .absolute()
                .size_full(),
            )
            .child(
                uniform_list(
                    "tiles",
                    lines,
                    cx.processor(move |this, range: std::ops::Range<usize>, window, cx| {
                        let p = palette(cx);
                        let active = this.focus.contains_focused(window, cx);
                        this.want_grid_thumbs(range.clone(), cols, cx);
                        range
                            .map(|line| {
                                let start = line * cols;
                                let end = (start + cols).min(this.rows.len());
                                div()
                                    .flex()
                                    .gap(px(TILE_GAP))
                                    .px(px(GRID_PAD))
                                    .pb(px(TILE_GAP))
                                    .children(
                                        (start..end)
                                            .map(|ix| this.render_tile(ix, tile_w, active, &p, cx)),
                                    )
                            })
                            .collect::<Vec<_>>()
                    }),
                )
                .track_scroll(&self.scroll)
                .pt(px(GRID_PAD))
                .size_full(),
            )
            .into_any_element()
    }

    fn render_column_row(
        &self,
        ci: usize,
        ri: usize,
        active: bool,
        p: &Palette,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let col = &self.columns[ci];
        let row = &col.rows[ri];
        let selected = col.cursor == Some(ri);
        let marked = self.column_marked(ci, &row.name);
        let lit = marked || (selected && active && ci == self.col_ix);
        let strong = lit && (marked || !self.has_marks() || ci != self.col_ix);
        let item = div()
            .id(ri)
            .debug_selector(|| format!("col-{ci}-{}", row.name))
            .role(Role::ListItem)
            .aria_label(row.name.clone())
            .aria_selected(selected || marked)
            .flex()
            .items_center()
            .gap(px(6.0))
            .w_full()
            .h(px(COLUMN_ROW))
            .mb(px(1.0))
            .px(px(10.0))
            .rounded(px(6.0))
            .when(strong, |d| d.bg(p.accent_soft))
            .when(lit && !strong, |d| {
                d.bg(p.ink(0.08))
                    .border_1()
                    .border_color(with_alpha(p.accent, 0.6))
            })
            .when(selected && !lit, |d| d.bg(p.ink(0.08)))
            .when(!selected && !lit, |d| d.hover(|s| s.bg(p.ink(0.04))))
            .on_click(cx.listener(move |this, ev: &ClickEvent, window, cx| {
                window.focus(&this.focus, cx);
                this.click_column(ci, ri, ev.modifiers(), cx);
                if ev.click_count() >= 2 {
                    this.col_open(cx);
                }
            }))
            .on_aux_click(cx.listener(move |this, ev: &ClickEvent, _, cx| {
                if ev.is_middle_click() {
                    this.open_column_in_tab(ci, ri, cx);
                }
            }))
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |this, ev: &MouseDownEvent, window, cx| {
                    cx.stop_propagation();
                    window.focus(&this.focus, cx);
                    this.col_select(ci, ri, cx);
                    cx.emit(PaneEvent::ContextMenu(ev.position, true));
                }),
            )
            .on_drag(self.drag_item(col.path.clone(), row), Self::drag_preview)
            .external_drag_payload(|item: &DragItem, _, _| item.offered())
            .child(file_icon(&row.name, row.is_dir, false, p))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_size(px(12.5))
                    .text_color(dimmed(
                        if strong || selected {
                            p.text_strong
                        } else {
                            p.text
                        },
                        row,
                    ))
                    .child(row.name.clone()),
            )
            .children(cloud_badge(row, p))
            .children(link_badge(row, p))
            .when(row.is_dir, |d| {
                d.child(
                    div()
                        .flex_none()
                        .text_size(px(14.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(if strong {
                            p.text_secondary
                        } else {
                            p.text_muted
                        })
                        .child("\u{203a}"),
                )
            });
        if !row.is_dir {
            return item;
        }
        Self::column_drop_target(item, col.path.join(row.name.as_ref()), cx)
    }

    fn column_drop_target(
        element: Stateful<Div>,
        dir: PathBuf,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        file_drop_target(element, dir.clone(), cx, |pane, paths, dir, _, cx| {
            pane.emit_drop(paths, dir, cx)
        })
        .drag_over::<DragItem>(|s, _, _, cx| {
            let p = palette(cx);
            s.bg(with_alpha(p.accent, 0.35))
        })
        .on_drop(cx.listener(move |this, item: &DragItem, _, cx| {
            cx.stop_propagation();
            this.drop_into(dir.clone(), item, cx);
        }))
    }

    fn render_column(
        &self,
        ci: usize,
        active: bool,
        p: &Palette,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let col = &self.columns[ci];
        let body: AnyElement = if col.rows.is_empty() {
            div()
                .flex()
                .justify_center()
                .p(px(8.0))
                .text_size(px(12.0))
                .italic()
                .text_color(p.text_muted)
                .child("Empty Folder")
                .into_any_element()
        } else {
            uniform_list(
                ("column", ci),
                col.rows.len(),
                cx.processor(move |this, range: std::ops::Range<usize>, window, cx| {
                    let p = palette(cx);
                    let active = this.focus.contains_focused(window, cx);
                    let len = this.columns.get(ci).map_or(0, |c| c.rows.len());
                    range
                        .filter(|ri| *ri < len)
                        .map(|ri| this.render_column_row(ci, ri, active, &p, cx))
                        .collect::<Vec<_>>()
                }),
            )
            .track_scroll(&col.scroll)
            .size_full()
            .into_any_element()
        };
        let wrap = div()
            .id(("column-wrap", ci))
            .debug_selector(|| format!("column-{ci}"))
            .role(Role::List)
            .aria_label(SharedString::from(
                col.path
                    .file_name()
                    .map(|n| n.to_string_lossy().to_string())
                    .unwrap_or_else(|| col.path.display().to_string()),
            ))
            .flex_none()
            .w(px(COLUMN_WIDTH))
            .h_full()
            .p(px(4.0))
            .border_r_1()
            .border_color(p.divider)
            .when(active && ci == self.col_ix, |d| d.bg(p.ink(0.015)))
            .child(body);
        Self::column_drop_target(wrap, col.path.clone(), cx).into_any_element()
    }

    fn render_inspector(&self, dir: &Path, row: &Row, p: &Palette) -> AnyElement {
        let meta = |label: &'static str, value: String, sel: &'static str| {
            div()
                .flex()
                .justify_between()
                .gap(px(8.0))
                .child(div().flex_none().text_color(p.text_muted).child(label))
                .child(
                    div()
                        .min_w_0()
                        .truncate()
                        .text_color(p.text_secondary)
                        .debug_selector(move || sel.into())
                        .child(value),
                )
        };
        let kind = match short_extension(&row.name, false).as_str() {
            "" | "\u{2014}" => "File".to_string(),
            ext => ext.to_uppercase(),
        };
        div()
            .id("inspector")
            .debug_selector(|| "inspector".into())
            .flex_none()
            .w(px(INSPECTOR_WIDTH))
            .max_w(relative(1.0))
            .h_full()
            .flex()
            .flex_col()
            .items_center()
            .py(px(24.0))
            .px(px(16.0))
            .bg(black_alpha(0.08))
            .border_r_1()
            .border_color(p.divider)
            .child(
                div()
                    .min_w(px(56.0))
                    .min_h(px(56.0))
                    .mb(px(8.0))
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(thumbnail(
                        &row.name,
                        false,
                        48.0,
                        120.0,
                        self.ready_thumb(row, dir, crate::thumbs::INSPECTOR_EDGE),
                        p,
                    )),
            )
            .child(
                div()
                    .w_full()
                    .overflow_hidden()
                    .mb(px(16.0))
                    .text_center()
                    .text_size(px(13.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .line_height(px(17.0))
                    .text_color(p.text_strong)
                    .debug_selector(|| "inspector-name".into())
                    .child(row.name.clone()),
            )
            .child(
                div()
                    .w_full()
                    .flex()
                    .flex_col()
                    .gap(px(8.0))
                    .p(px(12.0))
                    .rounded(px(6.0))
                    .bg(p.ink(0.04))
                    .border_1()
                    .border_color(p.ink(0.06))
                    .text_size(px(11.5))
                    .child(meta("Kind", kind, "inspector-kind"))
                    .child(meta("Size", fmt_size(row.size), "inspector-size"))
                    .child(meta(
                        "Modified",
                        row_date_text(&row.mtime),
                        "inspector-modified",
                    )),
            )
            .into_any_element()
    }

    fn cursor_dir(&self) -> &Path {
        self.columns
            .get(self.col_ix)
            .filter(|_| self.view == ViewMode::Columns)
            .map_or(&self.path, |c| &c.path)
    }

    fn folder_name(&self) -> String {
        let dir = self.cursor_dir();
        let name = dir.file_name().unwrap_or(dir.as_os_str());
        name.to_string_lossy().into_owned()
    }

    fn folder_totals(&self) -> usize {
        let rows = match self.columns.get(self.col_ix) {
            Some(col) if self.view == ViewMode::Columns && self.col_ix > 0 => &col.rows,
            _ => &self.rows,
        };
        rows.iter().filter(|r| !r.is_parent).count()
    }

    fn preview_target(&self) -> Target {
        let (rows, selection) = self.marks();
        let cursor = self.cursor_row().filter(|r| !r.is_parent);
        let row = match selection.len() {
            0 => cursor,
            1 => cursor
                .filter(|r| selection.contains(&r.name))
                .or_else(|| rows.iter().find(|r| selection.contains(&r.name))),
            count => return Target::Several(count),
        };
        row.cloned().map_or(Target::Folder, Target::File)
    }

    pub fn preview_facts(&self) -> Preview {
        match self.preview_target() {
            Target::Several(count) => Preview::Several {
                count,
                size: fmt_size(Some(self.marked_summary().1)),
            },
            Target::File(row) => self.file_preview(row),
            Target::Folder => self.folder_preview(),
        }
    }

    fn loaded(&self, path: &Path, size: Option<u64>, mtime_ms: i64) -> Option<&PreviewLoad> {
        self.preview
            .as_ref()
            .filter(|p| p.path == path && p.size == size && p.mtime_ms == mtime_ms)
    }

    fn file_preview(&self, row: Row) -> Preview {
        let dir = self.cursor_dir();
        let path = dir.join(row.name.as_ref());
        let loaded = self.loaded(&path, row.size, row.mtime_ms);
        let kind = if row.is_dir {
            "Folder".to_string()
        } else {
            match short_extension(&row.name, false).as_str() {
                "" | "\u{2014}" => "File".to_string(),
                ext => ext.to_uppercase(),
            }
        };
        let mut facts = vec![("Kind", kind), ("Size", fmt_size(row.size))];
        let mut shown = row.clone();
        shown.media = loaded.and_then(|l| l.media);
        let dims = media_text(&shown, MediaColumn::Dimensions);
        if !dims.is_empty() {
            facts.push(("Dimensions", dims));
        }
        facts.push(("Modified", row_date_text(&row.mtime)));
        if let Some(created) = loaded.and_then(|l| l.created.as_deref()) {
            facts.push(("Created", row_date_text(created)));
        }
        let picture = listing_is_local(dir)
            && self
                .thumb_key(&row, dir, crate::thumbs::INSPECTOR_EDGE)
                .is_some();
        Preview::File {
            name: row.name.to_string(),
            facts,
            tags: if dir == self.path {
                self.tags.get(row.name.as_ref())
            } else {
                loaded.map(|l| &l.tags)
            }
            .cloned()
            .unwrap_or_default(),
            picture,
            is_dir: row.is_dir,
        }
    }

    fn folder_preview(&self) -> Preview {
        let mut facts = Vec::new();
        if let Some(created) = self
            .loaded(self.cursor_dir(), None, 0)
            .and_then(|l| l.created.as_deref())
        {
            facts.push(("Created", row_date_text(created)));
        }
        Preview::Folder {
            name: self.folder_name(),
            summary: oryn_core::format::plural(self.folder_totals(), "item"),
            facts,
        }
    }

    pub(crate) fn set_selection_bar(&mut self, bar: bool, cx: &mut Context<Self>) {
        if self.selection_bar != bar {
            self.selection_bar = bar;
            cx.notify();
        }
    }

    fn bar_button(
        &self,
        id: &'static str,
        aria: &'static str,
        glyph: AnyElement,
        cx: &mut Context<Self>,
        act: impl Fn(&mut Self, &ClickEvent, &mut Window, &mut Context<Self>) + 'static,
    ) -> impl IntoElement {
        let p = palette(cx);
        div()
            .id(id)
            .debug_selector(|| id.into())
            .role(Role::Button)
            .aria_label(aria)
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .size(px(24.0))
            .rounded(px(6.0))
            .tooltip(crate::tooltip::tip(aria))
            .cursor_pointer()
            .hover(|s| s.bg(p.ink(0.09)))
            .on_click(cx.listener(move |this, ev, w, cx| {
                cx.stop_propagation();
                act(this, ev, w, cx)
            }))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(glyph)
    }

    fn render_selection_bar(&self, p: &Palette, cx: &mut Context<Self>) -> AnyElement {
        let (count, bytes) = self.marked_summary();
        let tone = p.text_secondary;
        let run = |action: Box<dyn Action>| {
            move |this: &mut Self, _: &ClickEvent, w: &mut Window, cx: &mut Context<Self>| {
                w.focus(&this.focus, cx);
                w.dispatch_action(action.boxed_clone(), cx);
            }
        };
        div()
            .flex()
            .flex_none()
            .justify_center()
            .py(px(8.0))
            .px(px(8.0))
            .child(
                div()
                    .id("selection-bar")
                    .debug_selector(|| "selection-bar".into())
                    .role(Role::Toolbar)
                    .aria_label("Selection actions")
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .min_w_0()
                    .overflow_hidden()
                    .px(px(10.0))
                    .py(px(4.0))
                    .rounded_full()
                    .bg(p.control)
                    .border_1()
                    .border_color(p.control_border)
                    .child(
                        div()
                            .flex_none()
                            .whitespace_nowrap()
                            .text_size(px(12.5))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(p.text_strong)
                            .child(format!("{count} selected")),
                    )
                    .when(bytes > 0, |d| {
                        d.child(
                            div()
                                .debug_selector(|| "selection-size".into())
                                .min_w_0()
                                .overflow_hidden()
                                .whitespace_nowrap()
                                .text_size(px(12.5))
                                .text_color(p.text_muted)
                                .child(fmt_size(Some(bytes))),
                        )
                    })
                    .child(
                        div()
                            .flex()
                            .flex_none()
                            .items_center()
                            .gap(px(2.0))
                            .child(self.bar_button(
                                "selection-cut",
                                "Cut",
                                icon("scissors", 14.0, tone).into_any_element(),
                                cx,
                                run(Box::new(CutItems)),
                            ))
                            .child(self.bar_button(
                                "selection-copy",
                                "Copy",
                                icon("copy", 14.0, tone).into_any_element(),
                                cx,
                                run(Box::new(CopyItems)),
                            ))
                            .child(self.bar_button(
                                "selection-paste",
                                "Paste",
                                icon("clipboard-paste", 14.0, tone).into_any_element(),
                                cx,
                                run(Box::new(PasteItems)),
                            ))
                            .child(self.bar_button(
                                "selection-delete",
                                "Delete",
                                icon("trash", 14.0, tone).into_any_element(),
                                cx,
                                run(Box::new(DeleteItems)),
                            ))
                            .child(self.bar_button(
                                "selection-more",
                                "More options",
                                crate::icons::oryn_icon("more", 14.0, tone).into_any_element(),
                                cx,
                                |this, ev, w, cx| {
                                    w.focus(&this.focus, cx);
                                    cx.emit(PaneEvent::SelectionMenu(ev.position()));
                                },
                            )),
                    ),
            )
            .into_any_element()
    }

    #[cfg(test)]
    pub(crate) fn preview_path(&self) -> Option<PathBuf> {
        self.preview.as_ref().map(|p| p.path.clone())
    }

    #[cfg(test)]
    pub(crate) fn preview_is_idle(&self) -> bool {
        self.preview.is_none() && self.preview_task.is_none()
    }

    pub(crate) fn set_preview_shown(&mut self, on: bool, cx: &mut Context<Self>) {
        if self.preview_shown == on {
            return;
        }
        self.preview_shown = on;
        if on {
            self.want_preview(cx);
        } else {
            self.preview = None;
            self.preview_task = None;
        }
    }

    pub fn want_preview(&mut self, cx: &mut Context<Self>) {
        if !self.preview_shown {
            return;
        }
        let (path, size, mtime_ms, row, wants_dims, plain, dir) = match self.preview_target() {
            Target::Several(_) => return,
            Target::Folder => {
                let path = self.cursor_dir().to_path_buf();
                let plain = listing_is_local(&path);
                (path.clone(), None, 0, None, false, plain, path)
            }
            Target::File(row) => {
                let dir = self.cursor_dir().to_path_buf();
                let plain = listing_is_local(&dir);
                let wants_dims = plain
                    && row.cloud != CloudState::Placeholder
                    && MediaColumn::of(&row.name) == Some(MediaColumn::Dimensions);
                let path = dir.join(row.name.as_ref());
                (
                    path,
                    row.size,
                    row.mtime_ms,
                    Some(row),
                    wants_dims,
                    plain,
                    dir,
                )
            }
        };
        if self.loaded(&path, size, mtime_ms).is_some() {
            return;
        }
        let store = MediaStore::shared(cx);
        let cached = size
            .filter(|_| wants_dims)
            .and_then(|size| store.get(&path, size, mtime_ms));
        self.preview = Some(PreviewLoad {
            path: path.clone(),
            size,
            mtime_ms,
            media: cached.flatten(),
            created: None,
            tags: Vec::new(),
        });
        let with_tags = row.is_some() && dir != self.path;
        self.preview_task = None;
        if let Some(row) = row.as_ref().filter(|_| plain) {
            let keys = self
                .thumb_key(row, &dir, crate::thumbs::INSPECTOR_EDGE)
                .into_iter()
                .collect();
            self.thumbs.want(keys);
            self.start_thumbs(cx);
        }
        if !plain {
            return;
        }
        let dims_key = size
            .filter(|_| wants_dims && cached.is_none())
            .map(|size| (size, mtime_ms));
        self.preview_task = Some(cx.spawn(async move |this, cx| {
            let read = cx
                .background_spawn({
                    let path = path.clone();
                    async move { read_preview(&path, dims_key, with_tags, &store) }
                })
                .await;
            let _ = this.update(cx, |p, cx| p.finish_preview(&path, read, cx));
        }));
    }

    pub(crate) fn finish_preview(
        &mut self,
        path: &Path,
        read: PreviewRead,
        cx: &mut Context<Self>,
    ) {
        if let Some(load) = self.preview.as_mut().filter(|p| p.path == path) {
            load.media = read.media.or(load.media);
            load.created = read.created;
            load.tags = read.tags;
            cx.notify();
        }
    }

    pub fn render_preview_panel(&self, p: &Palette, cx: &App) -> AnyElement {
        let rows = |facts: Vec<(&'static str, String)>| {
            div()
                .flex()
                .flex_col()
                .gap(px(8.0))
                .text_size(px(11.5))
                .children(facts.into_iter().map(|(label, value)| {
                    div()
                        .flex()
                        .justify_between()
                        .gap(px(8.0))
                        .child(div().flex_none().text_color(p.text_muted).child(label))
                        .child(
                            div()
                                .min_w_0()
                                .truncate()
                                .text_color(p.text_secondary)
                                .child(value),
                        )
                }))
        };
        let body = match self.preview_facts() {
            Preview::Several { count, size } => div()
                .flex()
                .flex_col()
                .gap(px(6.0))
                .child(
                    div()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(p.text_strong)
                        .child(format!("{} selected", fmt_count(count))),
                )
                .child(
                    div()
                        .text_size(px(12.0))
                        .text_color(p.text_muted)
                        .child(size),
                ),
            Preview::Folder {
                name,
                summary,
                facts,
            } => div()
                .flex()
                .flex_col()
                .gap(px(12.0))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(6.0))
                        .child(
                            div()
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(p.text_strong)
                                .child(name),
                        )
                        .child(
                            div()
                                .text_size(px(12.0))
                                .text_color(p.text_muted)
                                .child(summary),
                        ),
                )
                .child(rows(facts)),
            Preview::File {
                name,
                facts,
                tags,
                picture,
                is_dir,
            } => {
                let ready = match self.preview_target() {
                    Target::File(row) if picture => {
                        self.ready_thumb(&row, self.cursor_dir(), crate::thumbs::INSPECTOR_EDGE)
                    }
                    _ => None,
                };
                div()
                    .flex()
                    .flex_col()
                    .gap(px(12.0))
                    .child(
                        div()
                            .w_full()
                            .min_h(px(64.0))
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(thumbnail(&name, is_dir, 64.0, 208.0, ready, p)),
                    )
                    .child(
                        div()
                            .w_full()
                            .overflow_hidden()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(p.text_strong)
                            .child(name),
                    )
                    .child(rows(facts))
                    .when(!tags.is_empty(), |d| {
                        d.child(
                            div()
                                .flex()
                                .flex_wrap()
                                .gap(px(8.0))
                                .text_size(px(11.5))
                                .children(tags.into_iter().map(|t| {
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap(px(5.0))
                                        .text_color(p.text_secondary)
                                        .child(
                                            div()
                                                .size(px(8.0))
                                                .rounded_full()
                                                .bg(hex(tag_color(&t, cx))),
                                        )
                                        .child(t)
                                })),
                        )
                    })
            }
        };
        div()
            .id("preview-panel")
            .debug_selector(|| "preview-panel".into())
            .role(Role::Group)
            .aria_label("Preview")
            .flex_none()
            .w(px(PREVIEW_WIDTH))
            .h_full()
            .min_h_0()
            .overflow_y_scroll()
            .p(px(16.0))
            .border_l_1()
            .border_color(p.divider)
            .text_color(p.text)
            .child(body)
            .into_any_element()
    }

    fn render_columns(&self, active: bool, p: &Palette, cx: &mut Context<Self>) -> AnyElement {
        let inspector = self.columns.last().and_then(|c| {
            c.selected()
                .filter(|r| !r.is_dir)
                .map(|r| self.render_inspector(&c.path, r, p))
        });
        div()
            .id("columns")
            .debug_selector(|| "columns".into())
            .flex()
            .flex_row()
            .flex_1()
            .min_h_0()
            .overflow_x_scroll()
            .track_scroll(&self.col_scroll)
            .children((0..self.columns.len()).map(|ci| self.render_column(ci, active, p, cx)))
            .children(inspector)
            .into_any_element()
    }

    fn render_row(
        &self,
        ix: usize,
        active: bool,
        p: &Palette,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let row = &self.rows[ix];
        let marked = self.is_marked(ix);
        let is_cursor = ix == self.cursor;
        let (name_color, meta_color) = if marked || is_cursor {
            (p.text_strong, p.text_secondary)
        } else {
            (p.text, p.text_secondary)
        };
        let date = if row.is_parent {
            String::new()
        } else {
            list_date_text(&row.mtime)
        };
        let size = self.size_cell(row);
        let label = if row.is_parent {
            "Parent folder".to_string()
        } else if row.is_dir {
            format!("Folder {}, modified {}", row.name, date)
        } else {
            format!("{}, {}, modified {}", row.name, size, date)
        };

        div()
            .id(ix)
            .debug_selector(|| format!("row-{}", row.name))
            .role(Role::Row)
            .aria_label(SharedString::from(label))
            .aria_selected(marked || is_cursor)
            .flex()
            .items_center()
            .gap(px(12.0))
            .w_full()
            .h(px(self.row_height.pixels()))
            .px(px(16.0))
            .rounded(px(6.0))
            .when(marked && is_cursor, |d| d.bg(with_alpha(p.accent, 0.34)))
            .when(marked && !is_cursor, |d| d.bg(p.accent_soft))
            .when(!marked && is_cursor && active, |d| d.bg(p.ink(0.08)))
            .when(!marked && is_cursor && !active, |d| d.bg(p.ink(0.04)))
            .when(!marked && !is_cursor, |d| d.hover(|s| s.bg(p.ink(0.04))))
            .on_click(cx.listener(move |this, ev: &ClickEvent, window, cx| {
                window.focus(&this.focus, cx);
                this.click_row(ix, ev.modifiers(), cx);
                if ev.click_count() >= 2 {
                    this.open_at(ix, cx);
                }
            }))
            .on_aux_click(cx.listener(move |this, ev: &ClickEvent, _, cx| {
                if ev.is_middle_click() {
                    this.open_in_tab(ix, cx);
                }
            }))
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |this, ev: &MouseDownEvent, window, cx| {
                    cx.stop_propagation();
                    this.context_row(ix, ev.position, window, cx);
                }),
            )
            .when(!row.is_parent, |d| {
                d.on_drag(self.drag_item(self.path.clone(), row), Self::drag_preview)
                    .external_drag_payload(|item: &DragItem, _, _| item.offered())
            })
            .when(row.is_dir && !row.is_parent, |d| {
                let dir = self.path.join(row.name.as_ref());
                let armed = self.spring_target() == Some(dir.as_path());
                let watch = dir.clone();
                let into = dir.clone();
                let d = file_drop_target(d, into, cx, |pane, paths, dir, _, cx| {
                    pane.emit_drop(paths, dir, cx)
                });
                d.drag_over::<DragItem>(|s, _, _, cx| {
                    let p = palette(cx);
                    s.bg(with_alpha(p.accent, 0.35))
                })
                .on_drag_move::<DragItem>(cx.listener(
                    move |this, ev: &DragMoveEvent<DragItem>, _, cx| {
                        let inside = ev.bounds.contains(&ev.event.position);
                        this.spring_move(&watch, inside, cx);
                    },
                ))
                .on_drop(cx.listener(move |this, item: &DragItem, _, cx| {
                    cx.stop_propagation();
                    this.drop_into(dir.clone(), item, cx);
                }))
                .when(armed, |d| d.child(spring_pulse(&row.name, p.accent)))
            })
            .child(
                div()
                    .debug_selector(|| format!("name-cell-{}", row.name))
                    .flex()
                    .flex_1()
                    .min_w(px(NAME_MIN))
                    .items_center()
                    .gap(px(8.0))
                    .text_size(px(13.0))
                    .text_color(dimmed(name_color, row))
                    .child(file_icon(&row.name, row.is_dir, false, p))
                    .child(
                        div()
                            .truncate()
                            .child(SharedString::from(leaf(&row.name).to_string())),
                    )
                    .children(cloud_badge(row, p))
                    .children(link_badge(row, p))
                    .children(self.tags.get(row.name.as_ref()).map(|t| tag_dots(t, cx)))
                    .children(self.git.get(row.name.as_ref()).map(|m| git_badge(*m))),
            )
            .when(self.is_flat(), |d| {
                d.child(
                    meta_cell(FOLDER_COL)
                        .debug_selector(|| format!("flat-folder-{ix}"))
                        .truncate()
                        .text_size(px(12.0))
                        .text_color(meta_color)
                        .child(SharedString::from(folder_of(&row.name).to_string())),
                )
            })
            .when(self.show_dimensions, |d| {
                d.child(
                    meta_cell(DIMS_COL)
                        .debug_selector(|| format!("col-dims-{}", row.name))
                        .truncate()
                        .text_right()
                        .text_size(px(12.0))
                        .text_color(meta_color)
                        .child(media_text(row, MediaColumn::Dimensions)),
                )
            })
            .when(self.show_length, |d| {
                d.child(
                    meta_cell(LENGTH_COL)
                        .debug_selector(|| format!("col-length-{}", row.name))
                        .truncate()
                        .text_right()
                        .text_size(px(12.0))
                        .text_color(meta_color)
                        .child(media_text(row, MediaColumn::Length)),
                )
            })
            .child(
                meta_cell(DATE_COL)
                    .debug_selector(|| format!("cell-date-{}", row.name))
                    .truncate()
                    .text_right()
                    .text_size(px(12.0))
                    .text_color(meta_color)
                    .child(date),
            )
            .child(
                div()
                    .debug_selector(|| format!("cell-size-{}", row.name))
                    .w(px(SIZE_COL))
                    .flex_none()
                    .text_right()
                    .text_size(px(12.0))
                    .text_color(meta_color)
                    .when(row.is_dir && self.measuring.contains_key(&row.name), |d| {
                        d.debug_selector(|| format!("size-pending-{}", row.name))
                    })
                    .child(size),
            )
    }

    fn bench_tick(&mut self, window: &mut Window) {
        let Some(bench) = self.bench.as_mut() else {
            return;
        };
        let now = Instant::now();
        bench
            .frames
            .push(now.duration_since(bench.last).as_secs_f64() * 1000.0);
        bench.last = now;
        if self.cursor + 1 >= self.rows.len() || bench.frames.len() >= 600 {
            let mut f = bench.frames.split_off(1);
            f.sort_by(|a, b| a.total_cmp(b));
            let avg = f.iter().sum::<f64>() / f.len().max(1) as f64;
            let p95 = f.get(f.len() * 95 / 100).copied().unwrap_or(0.0);
            println!(
                "bench rows={} load_ms={:.1} frames={} avg_frame_ms={:.2} p95_frame_ms={:.2}",
                self.rows.len(),
                self.load_time.as_secs_f64() * 1000.0,
                f.len(),
                avg,
                p95
            );
            self.bench = None;
            return;
        }
        self.cursor = (self.cursor + 173).min(self.rows.len() - 1);
        self.scroll
            .scroll_to_item(self.scroll_target(), ScrollStrategy::Center);
        window.request_animation_frame();
    }
}

impl Render for FilePane {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.bench_tick(window);
        self.want_preview(cx);
        if self.view == ViewMode::Columns {
            self.want_inspector_thumb(cx);
        }
        let p = palette(cx);
        let active = self.focus.contains_focused(window, cx);
        let highlight = active && self.dual;
        let count = self.rows.len();
        let bar = self.selection_bar && self.has_marks();
        if bar && !self.bar_was_shown {
            self.scroll
                .scroll_to_item(self.scroll_target(), ScrollStrategy::Nearest);
        }
        self.bar_was_shown = bar;
        let message = |text: SharedString| {
            div()
                .flex_1()
                .flex()
                .items_center()
                .justify_center()
                .text_size(px(13.0))
                .text_color(p.text_muted)
                .child(text)
                .into_any_element()
        };
        let body: AnyElement = if let Some(err) = &self.error {
            message(err.clone())
        } else if count <= 1 && !self.filter.is_empty() {
            message(format!("Nothing here matches \u{201c}{}\u{201d}", self.filter).into())
        } else if count <= 1 && !self.types.is_empty() {
            message("Nothing here matches the type filter".into())
        } else if count == 0 {
            message("This folder is empty".into())
        } else if self.view == ViewMode::Grid {
            self.render_grid(cx)
        } else if self.view == ViewMode::Columns {
            self.render_columns(active, &p, cx)
        } else {
            uniform_list(
                "rows",
                count,
                cx.processor(move |this, range: std::ops::Range<usize>, window, cx| {
                    let p = palette(cx);
                    let active = this.focus.contains_focused(window, cx);
                    range
                        .map(|ix| this.render_row(ix, active, &p, cx))
                        .collect::<Vec<_>>()
                }),
            )
            .track_scroll(&self.scroll)
            .flex_1()
            .into_any_element()
        };

        div()
            .id("pane")
            .key_context(if self.type_buf.is_empty() {
                "FilePane"
            } else {
                "FilePane TypeJumping"
            })
            .track_focus(&self.focus)
            .role(Role::List)
            .aria_label(SharedString::from(format!(
                "Files in {}",
                self.path.display()
            )))
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(|this, ev: &MouseDownEvent, window, cx| {
                    window.focus(&this.focus, cx);
                    cx.emit(PaneEvent::ContextMenu(ev.position, false));
                }),
            )
            .on_mouse_down(
                MouseButton::Navigate(NavigationDirection::Back),
                cx.listener(|_, _: &MouseDownEvent, _, cx| {
                    cx.stop_propagation();
                    cx.emit(PaneEvent::Back);
                }),
            )
            .on_mouse_down(
                MouseButton::Navigate(NavigationDirection::Forward),
                cx.listener(|_, _: &MouseDownEvent, _, cx| {
                    cx.stop_propagation();
                    cx.emit(PaneEvent::Forward);
                }),
            )
            .drag_over::<DragItem>(|s, _, _, cx| {
                let p = palette(cx);
                s.border_color(p.accent)
            })
            .drag_over::<ExternalPaths>(|s, _, _, cx| {
                let p = palette(cx);
                s.border_color(p.accent)
            })
            .on_drop(cx.listener(|this, item: &DragItem, _, cx| {
                let dir = this.op_dir();
                this.drop_into(dir, item, cx);
            }))
            .on_drop(cx.listener(|this, ext: &ExternalPaths, _, cx| {
                this.drop_files(ext, cx);
            }))
            .on_action(cx.listener(Self::move_up))
            .on_action(cx.listener(Self::move_down))
            .on_action(cx.listener(Self::move_left))
            .on_action(cx.listener(Self::move_right))
            .on_action(cx.listener(Self::page_up))
            .on_action(cx.listener(Self::page_down))
            .on_action(cx.listener(Self::home))
            .on_action(cx.listener(Self::end))
            .on_action(cx.listener(Self::select_up))
            .on_action(cx.listener(Self::select_down))
            .on_action(cx.listener(Self::select_left))
            .on_action(cx.listener(Self::select_right))
            .on_action(cx.listener(Self::select_page_up))
            .on_action(cx.listener(Self::select_page_down))
            .on_action(cx.listener(Self::select_home))
            .on_action(cx.listener(Self::select_end))
            .on_action(cx.listener(Self::toggle_mark))
            .on_action(cx.listener(Self::zoom_in))
            .on_action(cx.listener(Self::zoom_out))
            .on_action(cx.listener(Self::mark_all))
            .on_action(cx.listener(Self::invert_selection))
            .on_action(cx.listener(Self::clear_selection))
            .on_action(cx.listener(Self::select_by_extension))
            .on_action(cx.listener(Self::open_entry))
            .on_action(cx.listener(|this, _: &StopListing, _, cx| {
                this.clear_type(cx);
                this.stop_listing(cx)
            }))
            .on_action(cx.listener(Self::type_space))
            .on_key_down(cx.listener(Self::on_type_key))
            .on_action(cx.listener(|this, _: &GoParent, _, cx| this.go_parent(cx)))
            .on_action(cx.listener(|this, _: &GoBack, _, cx| this.go_back(cx)))
            .on_action(cx.listener(|this, _: &GoForward, _, cx| this.go_forward(cx)))
            .relative()
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .h_full()
            .bg(p.card)
            .rounded(px(10.0))
            .border_1()
            .overflow_hidden()
            .when(highlight, |d| d.border_color(with_alpha(p.accent, 0.55)))
            .when(!highlight, |d| d.border_color(p.card_border))
            .when(self.dual && !active, |d| d.opacity(0.92))
            .when(self.type_chips, |d| d.child(self.render_type_chips(&p, cx)))
            .when(self.view == ViewMode::List, |d| {
                d.child(self.render_header(&p, cx))
            })
            .child(body)
            .when(bar, |d| d.child(self.render_selection_bar(&p, cx)))
            .when(!self.type_buf.is_empty(), |d| {
                d.child(self.render_type_badge(&p))
            })
            .when_some(self.sync_side, |d, side| {
                d.child(
                    div()
                        .absolute()
                        .top(px(5.0))
                        .right(px(12.0))
                        .debug_selector(move || format!("sync-badge-{side}"))
                        .px(px(7.0))
                        .py(px(1.0))
                        .rounded(px(8.0))
                        .bg(p.accent_soft)
                        .border_1()
                        .border_color(with_alpha(p.accent, 0.4))
                        .text_size(px(10.5))
                        .text_color(p.text_strong)
                        .child("Synced"),
                )
            })
    }
}
