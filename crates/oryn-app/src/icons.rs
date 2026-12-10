use std::borrow::Cow;
use std::sync::Arc;

use gpui_kit::*;

use crate::scale::px;
use oryn_core::icons::{band_color, icon_color, icon_key, type_letters};

use crate::theme::{Palette, contrast, hex};

#[cfg(test)]
pub(crate) static DRAWN: std::sync::Mutex<std::collections::BTreeSet<String>> =
    std::sync::Mutex::new(std::collections::BTreeSet::new());

pub fn icon(name: &str, size: f32, color: Hsla) -> Svg {
    #[cfg(test)]
    {
        let path = format!("icons/{name}.svg");
        assert!(
            AppAssets.load(&path).ok().flatten().is_some(),
            "{path} has no image"
        );
        DRAWN.lock().unwrap().insert(name.to_string());
    }
    svg()
        .path(SharedString::from(format!("icons/{name}.svg")))
        .flex_none()
        .size(px(size))
        .text_color(color)
}

pub fn oryn_icon(name: &str, size: f32, color: Hsla) -> Svg {
    icon(&format!("oryn/{name}"), size, color)
}

pub fn thumbnail(
    name: &str,
    is_dir: bool,
    size: f32,
    image: f32,
    ready: Option<Arc<RenderImage>>,
    p: &Palette,
) -> AnyElement {
    match ready {
        Some(ready) if !is_dir => img(ready)
            .size(px(image))
            .rounded(px(4.0))
            .object_fit(ObjectFit::Contain)
            .into_any_element(),
        _ => file_icon(name, is_dir, false, p)
            .size(px(size))
            .into_any_element(),
    }
}

pub fn place_color(icon: &str) -> u32 {
    match icon {
        "house" => 0x2563eb,
        "trash" => 0x6b7280,
        "monitor" => 0x8b5cf6,
        "file-text" => 0xd97706,
        "download" => 0x16a34a,
        "image" => 0xdb2777,
        "music" => 0xe11d48,
        "play" => 0x0891b2,
        "hard-drive" => 0x0d9488,
        "usb" => 0xea580c,
        _ => 0x64748b,
    }
}

pub fn place_tile(icon_name: &str, label: &str) -> Div {
    div()
        .debug_selector({
            let selector = format!("place-icon-{}", label.to_lowercase());
            move || selector
        })
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .size(px(22.0))
        .mx(px(-3.0))
        .rounded(px(6.0))
        .bg(hex(place_color(icon_name)))
        .child(icon(icon_name, 14.0, hex(0xffffff)))
}

pub fn band_text(band: u32) -> u32 {
    if contrast(0xffffff, band) >= contrast(0x000000, band) {
        0xffffff
    } else {
        0x000000
    }
}

const PAPER: u32 = 0xfbfbfd;
const PAPER_FOLD: u32 = 0xdfe2e8;
const PAPER_EDGE: u32 = 0x9aa0ac;

fn layer(name: &str, width: f32, height: f32, color: u32) -> Svg {
    oryn_icon(name, width, hex(color))
        .w(px(width))
        .h(px(height))
        .absolute()
        .top_0()
        .left_0()
}

fn type_sheet(name: &str, letters: String, size: f32) -> AnyElement {
    let band = band_color(name);
    let selector = format!("type-letters-{name}");
    let width = size * 0.8;
    div()
        .relative()
        .flex_none()
        .w(px(width))
        .h(px(size))
        .child(layer("sheet-body", width, size, PAPER))
        .child(layer("sheet-fold", width, size, PAPER_FOLD))
        .child(layer("sheet-edge", width, size, PAPER_EDGE))
        .child(
            div()
                .debug_selector(move || selector)
                .absolute()
                .left(px(size * 0.03))
                .right(px(size * 0.03))
                .top(px(size * 0.42))
                .h(px(size * 0.3))
                .flex()
                .items_center()
                .justify_center()
                .overflow_hidden()
                .bg(hex(band))
                .text_color(hex(band_text(band)))
                .text_size(px(size * 0.2))
                .line_height(px(size * 0.3))
                .font_weight(FontWeight::BOLD)
                .child(letters),
        )
        .into_any_element()
}

fn two_tone_folder(name: &str, size: f32, p: &Palette) -> AnyElement {
    let selector = format!("grid-folder-{name}");
    let height = size * 20.0 / 24.0;
    let (front, back) = if p.dark {
        (
            Hsla {
                l: (p.accent.l + 0.12).min(1.0),
                ..p.accent
            },
            p.accent,
        )
    } else {
        (p.accent_text, p.accent_text)
    };
    div()
        .debug_selector(move || selector)
        .relative()
        .flex_none()
        .size(px(size))
        .child(
            oryn_icon("folder-back", size, back)
                .w(px(size))
                .h(px(height))
                .absolute()
                .top(px((size - height) / 2.0))
                .left_0(),
        )
        .child(
            oryn_icon("folder-front", size, front)
                .w(px(size))
                .h(px(height))
                .absolute()
                .top(px((size - height) / 2.0))
                .left_0(),
        )
        .into_any_element()
}

pub fn grid_thumbnail(
    name: &str,
    is_dir: bool,
    size: f32,
    image: f32,
    ready: Option<Arc<RenderImage>>,
    p: &Palette,
) -> AnyElement {
    match type_letters(name) {
        Some(letters) if !is_dir && ready.is_none() => type_sheet(name, letters, size),
        _ if is_dir && icon_key(name, true) == "folder" => two_tone_folder(name, size, p),
        _ => thumbnail(name, is_dir, size, image, ready, p),
    }
}

pub fn file_icon(name: &str, is_dir: bool, on_accent: bool, p: &Palette) -> Svg {
    let key = icon_key(name, is_dir);
    let color = if on_accent {
        p.on_accent
    } else if key == "folder" {
        p.accent_text
    } else {
        icon_color(key).map(|c| p.icon(c)).unwrap_or(p.text_muted)
    };
    oryn_icon(&format!("file-{key}"), 16.0, color)
}

gpui_kit::assets::icon_assets!(
    LucideIcons,
    [
        Folder,
        House,
        Monitor,
        Download,
        HardDrive,
        FileText,
        Terminal,
        ChevronRight,
        X,
        FolderOpen,
        FolderInput,
        Copy,
        CopyPlus,
        Pencil,
        TextCursorInput,
        Clipboard,
        Trash,
        ArchiveX,
        FileArchive,
        FileLock,
        FileKey,
        PackageOpen,
        FolderPlus,
        FilePlus,
        ListChecks,
        RefreshCw,
        RotateCcw,
        FolderClock,
        Search,
        GitBranch,
        GitCompare,
        Hash,
        Tag,
        Server,
        Settings,
        Command,
        Eye,
        Info,
        FolderSync,
        Files,
        Replace,
        ChartPie,
        Clock,
        Image,
        FileCode,
        Keyboard,
        Palette,
        CornerDownLeft,
        Star,
        StarOff,
        Scissors,
        ScissorsLineDashed,
        Combine,
        ClipboardPaste,
        ArrowLeftRight,
        EyeOff,
        ArrowUpDown,
        SquareTerminal,
        Check,
        Cloud,
        CornerUpRight,
        Link,
        Music,
        Play,
        Pause,
        Pin,
        PinOff,
        FolderTree,
        FolderX,
        Activity,
        AppWindow,
        Bookmark,
        Eject,
        FileClock,
        FileDown,
        FilePen,
        FileCog,
        Usb,
        PanelLeft,
        PanelTop
    ]
);

#[derive(rust_embed::RustEmbed)]
#[folder = "assets"]
#[include = "icons/oryn/*.svg"]
struct OrynIcons;

pub struct AppAssets;

impl AssetSource for AppAssets {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        if let Some(file) = OrynIcons::get(path) {
            return Ok(Some(file.data));
        }
        if let Some(data) = LucideIcons.load(path)? {
            return Ok(Some(data));
        }
        gpui_kit::assets::Assets.load(path)
    }

    fn list(&self, path: &str) -> Result<Vec<SharedString>> {
        let mut v: Vec<SharedString> = OrynIcons::iter()
            .filter(|n| n.starts_with(path))
            .map(|n| SharedString::from(n.to_string()))
            .collect();
        v.extend(LucideIcons.list(path)?);
        v.extend(gpui_kit::assets::Assets.list(path)?);
        Ok(v)
    }
}
