use std::collections::BTreeMap;
use std::rc::Rc;
use std::sync::Mutex;

use gpui_kit::{
    Action, App, Global, KeyBinding, KeyBindingContextPredicate, Keystroke, Modifiers,
    OperatingSystem, actions,
};
use oryn_core::keymap::Keymap;

use crate::workspace::palette::COMMANDS;

actions!(
    oryn,
    [
        MoveUp,
        MoveDown,
        MoveLeft,
        MoveRight,
        SelectUp,
        SelectDown,
        SelectLeft,
        SelectRight,
        SelectPageUp,
        SelectPageDown,
        SelectHome,
        SelectEnd,
        ViewList,
        ViewGrid,
        ViewColumns,
        ResetFolderView,
        PageUp,
        PageDown,
        MoveHome,
        MoveEnd,
        OpenEntry,
        OpenWith,
        OpenInEditor,
        SetEditor,
        GoParent,
        GoBack,
        GoForward,
        ToggleMark,
        ZoomIn,
        ZoomOut,
        MarkAll,
        SelectByMask,
        DeselectByMask,
        InvertSelection,
        ClearSelection,
        SelectByExtension,
        ConfirmPrompt,
        RenameItem,
        CopyToOther,
        MoveToOther,
        DuplicateItems,
        CompressZip,
        ExtractHere,
        NewFolder,
        NewFile,
        DeleteItems,
        DeletePermanently,
        RefreshPanes,
        Undo,
        Redo,
        CopyPath,
        OpenContextMenu,
        MultiRename,
        OpenPalette,
        OpenSettings,
        ShowSearch,
        ShowReplace,
        ShowGit,
        ShowFileHistory,
        ShowCompare,
        ShowDuplicates,
        ShowChecksums,
        ShowDiskSpace,
        ShowStats,
        ShowHome,
        ShowTags,
        ShowSftp,
        QuickLook,
        EditText,
        SaveText,
        StopEditing,
        ToggleHex,
        ToggleSource,
        TogglePlayback,
        SeekForward,
        SeekBackward,
        CancelPrompt,
        SwitchPane,
        TogglePanes,
        ToggleSyncBrowsing,
        ToggleSidebar,
        ToggleTerminal,
        FocusSearch,
        CycleTray,
        NewTab,
        CloseTab,
        NextTab,
        PrevTab,
        Quit,
        AddFavorite,
        FavoriteThisFolder,
        AddBookmark,
        ToggleHidden,
        SortByName,
        SortByDate,
        SortBySize,
        ShowProperties,
        OpenInTerminal,
        SwapPanes,
        CutItems,
        CopyItems,
        PasteItems,
        GoToPath,
        OpenMoreMenu,
    ]
);

pub struct UserKeymap(pub Keymap);

impl Global for UserKeymap {}

struct Preset {
    label: &'static str,
    keys: &'static [&'static str],
    context: Option<&'static str>,
}

const COPY_PATH: &str = if cfg!(target_os = "macos") {
    "cmd-alt-c"
} else {
    "ctrl-shift-c"
};

const TOGGLE_HIDDEN: &str = if cfg!(target_os = "macos") {
    "cmd-shift-."
} else {
    "ctrl-h"
};

const PANE: Option<&str> = Some("FilePane");

macro_rules! preset {
    ($label:expr, $keys:expr, $context:expr $(,)?) => {
        Preset {
            label: $label,
            keys: $keys,
            context: $context,
        }
    };
}

const PRESETS: &[Preset] = &[
    preset!("Open", &["enter"], PANE),
    preset!("Open in Editor", &["f4"], PANE),
    preset!("Copy to Other Pane", &["f5"], PANE),
    preset!("Move to Other Pane", &["f6"], PANE),
    preset!("Duplicate", &["shift-f5"], PANE),
    preset!("Rename", &["f2"], PANE),
    preset!("Batch Rename", &["secondary-m"], PANE),
    preset!("New Folder", &["f7"], PANE),
    preset!("New File", &["shift-f7"], PANE),
    preset!(
        "Move to Trash",
        &["f8", "secondary-backspace", "delete"],
        PANE,
    ),
    preset!("Delete Permanently", &["shift-delete", "shift-f8"], PANE),
    preset!("Copy Path", &[COPY_PATH], PANE),
    preset!("Refresh", &["secondary-r"], None),
    preset!("Undo", &["secondary-z"], PANE),
    preset!("Redo", &["secondary-shift-z"], PANE),
    preset!("Select by Mask", &["alt-s"], PANE),
    preset!("Deselect by Mask", &["alt-d"], PANE),
    preset!("Invert Selection", &["alt-i"], PANE),
    preset!("Deselect All", &["alt-a"], PANE),
    preset!("Select by Extension", &["alt-e"], PANE),
    preset!("List View", &["secondary-1"], None),
    preset!("Grid View", &["secondary-2"], None),
    preset!("Column View", &["secondary-3"], None),
    preset!("New Tab", &["secondary-t"], None),
    preset!("Close Tab", &["secondary-w"], None),
    preset!("Dual or Single Pane", &["secondary-\\"], None),
    preset!("Show or Hide Sidebar", &["secondary-b"], None),
    preset!("Toggle Terminal", &["ctrl-`", "f9"], None),
    preset!("Filter Files", &["secondary-f"], None),
    preset!("Search Files", &["secondary-shift-f"], None),
    preset!("Find and Replace in Files", &["secondary-shift-h"], None),
    preset!("Git", &["secondary-shift-g"], None),
    preset!("File History", &["secondary-shift-l"], None),
    preset!("Compare and Sync Folders", &["secondary-shift-d"], None),
    preset!("Find Duplicates", &["secondary-shift-u"], None),
    preset!("Checksums", &["secondary-shift-k"], None),
    preset!("Disk Space", &["secondary-shift-s"], None),
    preset!("System Stats", &["secondary-shift-y"], None),
    preset!("SFTP", &["secondary-shift-r"], None),
    preset!("Settings", &["secondary-,"], None),
    preset!("Add to Favourites", &["secondary-d"], PANE),
    preset!("Add Bookmark\u{2026}", &["secondary-shift-b"], PANE),
    preset!("Show or Hide Hidden Files", &[TOGGLE_HIDDEN], None),
    preset!("Properties", &["alt-enter", "secondary-i"], PANE),
    preset!("Swap Panes", &["secondary-u"], None),
    preset!("Cut", &["secondary-x"], PANE),
    preset!("Copy", &["secondary-c"], PANE),
    preset!("Paste", &["secondary-v"], PANE),
    preset!("Go to Folder", &["secondary-l"], None),
];

fn preset_of(label: &str) -> (&'static [&'static str], Option<&'static str>) {
    PRESETS
        .iter()
        .find(|p| p.label == label)
        .map_or((&[], None), |p| (p.keys, p.context))
}

pub fn keys_of(label: &str, keymap: &Keymap) -> Vec<String> {
    keymap.get(label).map_or_else(
        || preset_of(label).0.iter().map(|k| k.to_string()).collect(),
        <[String]>::to_vec,
    )
}

pub fn apply_keymap(cx: &mut App, keymap: &Keymap) {
    let commands: Vec<KeyBinding> = COMMANDS
        .iter()
        .flat_map(|&(_, label, make)| {
            let context = preset_of(label).1;
            let predicate = context
                .and_then(|c| KeyBindingContextPredicate::parse(c).ok())
                .map(Rc::new);
            let cx: &App = cx;
            keys_of(label, keymap)
                .into_iter()
                .filter_map(move |keys| {
                    KeyBinding::load(&keys, make(), predicate.clone(), false, None, cx).ok()
                })
                .collect::<Vec<_>>()
        })
        .collect();
    let library: Vec<KeyBinding> = cx
        .key_bindings()
        .borrow()
        .bindings()
        .filter(|b| !b.action().name().starts_with("oryn::"))
        .cloned()
        .collect();
    cx.clear_key_bindings();
    cx.bind_keys(library);
    cx.bind_keys(fixed());
    cx.bind_keys(commands);
}

fn strokes(keys: &str, os: OperatingSystem) -> Vec<(Modifiers, String)> {
    keys.split_whitespace()
        .filter_map(|k| Keystroke::parse_with_os(k, os).ok())
        .map(|k| (k.modifiers, k.key))
        .collect()
}

fn overlap(a: Option<&str>, b: Option<&str>) -> bool {
    a == b || a.is_none() || b.is_none()
}

pub fn same_keys(a: &str, b: &str, os: OperatingSystem) -> bool {
    strokes(a, os) == strokes(b, os)
}

pub fn clash_of(
    label: &str,
    chord: &str,
    keymap: &Keymap,
    os: OperatingSystem,
) -> Option<&'static str> {
    let context = preset_of(label).1;
    COMMANDS
        .iter()
        .map(|c| c.1)
        .filter(|other| *other != label && overlap(context, preset_of(other).1))
        .find(|other| {
            keys_of(other, keymap)
                .iter()
                .any(|k| same_keys(k, chord, os))
        })
}

pub fn show_keys(keys: &str, os: OperatingSystem) -> String {
    keys.split_whitespace()
        .map(|k| show_stroke(k, os))
        .collect::<Vec<_>>()
        .join(" ")
}

fn show_stroke(keys: &str, os: OperatingSystem) -> String {
    let Ok(stroke) = Keystroke::parse_with_os(keys, os) else {
        return keys.to_string();
    };
    let m = stroke.modifiers;
    let platform = match os {
        OperatingSystem::Mac => "Cmd",
        OperatingSystem::Windows => "Win",
        _ => "Super",
    };
    let key = match stroke.key.as_str() {
        "delete" => "Del".to_string(),
        k if k.chars().count() == 1 => k.to_uppercase(),
        k => {
            let mut chars = k.chars();
            chars.next().map_or_else(String::new, |first| {
                first.to_uppercase().chain(chars).collect()
            })
        }
    };
    [
        (m.platform, platform),
        (m.control, "Ctrl"),
        (m.alt, "Alt"),
        (m.shift, "Shift"),
        (m.function, "Fn"),
    ]
    .into_iter()
    .filter(|(on, _)| *on)
    .map(|(_, name)| name.to_string())
    .chain([key])
    .collect::<Vec<_>>()
    .join("+")
}

pub fn shortcut(label: &str, keymap: &Keymap, os: OperatingSystem) -> String {
    keys_of(label, keymap)
        .first()
        .map_or_else(String::new, |k| show_keys(k, os))
}

pub fn shortcut_now(label: &str, cx: &App) -> String {
    shortcut(label, &cx.global::<UserKeymap>().0, cx.platform_info().os)
}

pub fn shortcut_of_action(action: &dyn Action, keymap: &Keymap, os: OperatingSystem) -> String {
    COMMANDS
        .iter()
        .find(|c| c.2().partial_eq(action))
        .map_or_else(String::new, |c| shortcut(c.1, keymap, os))
}

fn fixed() -> Vec<KeyBinding> {
    vec![
        KeyBinding::new("up", MoveUp, Some("FilePane")),
        KeyBinding::new("down", MoveDown, Some("FilePane")),
        KeyBinding::new("left", MoveLeft, Some("FilePane")),
        KeyBinding::new("right", MoveRight, Some("FilePane")),
        KeyBinding::new("shift-up", SelectUp, Some("FilePane")),
        KeyBinding::new("shift-down", SelectDown, Some("FilePane")),
        KeyBinding::new("shift-left", SelectLeft, Some("FilePane")),
        KeyBinding::new("shift-right", SelectRight, Some("FilePane")),
        KeyBinding::new("shift-pageup", SelectPageUp, Some("FilePane")),
        KeyBinding::new("shift-pagedown", SelectPageDown, Some("FilePane")),
        KeyBinding::new("shift-home", SelectHome, Some("FilePane")),
        KeyBinding::new("shift-end", SelectEnd, Some("FilePane")),
        KeyBinding::new("pageup", PageUp, Some("FilePane")),
        KeyBinding::new("pagedown", PageDown, Some("FilePane")),
        KeyBinding::new("home", MoveHome, Some("FilePane")),
        KeyBinding::new("end", MoveEnd, Some("FilePane")),
        KeyBinding::new("backspace", GoParent, Some("FilePane")),
        KeyBinding::new("alt-up", GoParent, Some("FilePane")),
        KeyBinding::new("alt-left", GoBack, Some("FilePane")),
        KeyBinding::new("alt-right", GoForward, Some("FilePane")),
        KeyBinding::new("space", QuickLook, Some("FilePane")),
        KeyBinding::new("shift-space", ToggleMark, Some("FilePane")),
        KeyBinding::new(sec("="), ZoomIn, Some("FilePane")),
        KeyBinding::new(sec("-"), ZoomOut, Some("FilePane")),
        KeyBinding::new("insert", ToggleMark, Some("FilePane")),
        KeyBinding::new(sec("a"), MarkAll, Some("FilePane")),
        KeyBinding::new("escape", CancelPrompt, Some("Dialog")),
        KeyBinding::new("escape", CancelPrompt, Some("ConfirmDialog")),
        KeyBinding::new("enter", ConfirmPrompt, Some("ConfirmDialog")),
        KeyBinding::new("shift-f10", OpenContextMenu, Some("FilePane")),
        KeyBinding::new("up", MoveUp, Some("ContextMenu")),
        KeyBinding::new("down", MoveDown, Some("ContextMenu")),
        KeyBinding::new("enter", ConfirmPrompt, Some("ContextMenu")),
        KeyBinding::new("escape", CancelPrompt, Some("ContextMenu")),
        KeyBinding::new("tab", SwitchPane, Some("FilePane")),
        KeyBinding::new(sec("p"), OpenPalette, None),
        KeyBinding::new(sec("shift-p"), OpenPalette, None),
        KeyBinding::new("f3", QuickLook, Some("FilePane")),
        KeyBinding::new(sec("y"), QuickLook, Some("FilePane")),
        KeyBinding::new("f3", QuickLook, Some("QuickView")),
        KeyBinding::new("space", QuickLook, Some("QuickView")),
        KeyBinding::new("escape", CancelPrompt, Some("QuickView")),
        KeyBinding::new("up", MoveUp, Some("QuickView")),
        KeyBinding::new("down", MoveDown, Some("QuickView")),
        KeyBinding::new("left", MoveUp, Some("QuickView")),
        KeyBinding::new("right", MoveDown, Some("QuickView")),
        KeyBinding::new("tab", ToggleHex, Some("QuickView")),
        KeyBinding::new("r", ToggleSource, Some("QuickView")),
        KeyBinding::new("e", EditText, Some("QuickView")),
        KeyBinding::new(sec("s"), SaveText, Some("QuickViewEdit")),
        KeyBinding::new("escape", StopEditing, Some("QuickViewEdit")),
        KeyBinding::new("f3", QuickLook, Some("QuickViewEdit")),
        KeyBinding::new("enter", TogglePlayback, Some("QuickView")),
        KeyBinding::new("shift-right", SeekForward, Some("QuickView")),
        KeyBinding::new("shift-left", SeekBackward, Some("QuickView")),
        KeyBinding::new("ctrl-tab", NextTab, None),
        KeyBinding::new("ctrl-shift-tab", PrevTab, None),
        KeyBinding::new(sec("q"), Quit, None),
    ]
}

fn sec(rest: &str) -> &'static str {
    static SEEN: Mutex<BTreeMap<String, &'static str>> = Mutex::new(BTreeMap::new());
    let prefix = if cfg!(target_os = "macos") {
        "cmd"
    } else {
        "ctrl"
    };
    let keys = format!("{prefix}-{rest}");
    let mut seen = SEEN.lock().unwrap();
    seen.entry(keys.clone())
        .or_insert_with(|| Box::leak(keys.into_boxed_str()))
}

#[cfg(test)]
mod tests {
    use super::*;

    const LINUX: OperatingSystem = OperatingSystem::Linux;
    const MAC: OperatingSystem = OperatingSystem::Mac;

    fn custom(command: &str, keys: &[&str]) -> Keymap {
        let mut keymap = Keymap::default();
        keymap.set(command, keys.iter().map(|k| k.to_string()).collect());
        keymap
    }

    #[gpui_kit::test]
    fn applying_a_keymap_replaces_only_the_bindings_of_this_app(cx: &mut gpui_kit::TestAppContext) {
        let count = |cx: &mut gpui_kit::TestAppContext| {
            cx.update(|cx| {
                let map = cx.key_bindings();
                let map = map.borrow();
                let ours = map
                    .bindings()
                    .filter(|b| b.action().name().starts_with("oryn::"))
                    .count();
                (map.bindings().len() - ours, ours)
            })
        };
        cx.update(|cx| crate::install_globals(cx, 0));
        let (library, ours) = count(cx);
        assert!(library > 0 && ours > 0);
        cx.update(|cx| apply_keymap(cx, &custom("Copy to Other Pane", &["alt-k"])));
        assert_eq!(count(cx), (library, ours));
        cx.update(|cx| apply_keymap(cx, &custom("Copy to Other Pane", &[])));
        assert_eq!(count(cx), (library, ours - 1));
        cx.update(|cx| apply_keymap(cx, &Keymap::default()));
        assert_eq!(count(cx), (library, ours));
    }

    #[test]
    fn every_preset_names_a_palette_command_once() {
        let labels: Vec<&str> = COMMANDS.iter().map(|c| c.1).collect();
        for (at, preset) in PRESETS.iter().enumerate() {
            assert!(labels.contains(&preset.label), "{}", preset.label);
            assert!(PRESETS[..at].iter().all(|p| p.label != preset.label));
        }
        for (at, label) in labels.iter().enumerate() {
            assert!(!labels[..at].contains(label), "{label} is listed twice");
        }
    }

    #[test]
    fn a_command_uses_its_preset_until_an_override_replaces_all_of_it() {
        let none = Keymap::default();
        assert_eq!(keys_of("Copy to Other Pane", &none), ["f5"]);
        assert_eq!(
            keys_of("Move to Trash", &none),
            ["f8", "secondary-backspace", "delete"]
        );
        assert!(keys_of("Compress to ZIP", &none).is_empty());
        assert!(keys_of("No such command", &none).is_empty());
        let moved = custom("Copy to Other Pane", &["alt-k"]);
        assert_eq!(keys_of("Copy to Other Pane", &moved), ["alt-k"]);
        let freed = custom("Copy to Other Pane", &[]);
        assert!(keys_of("Copy to Other Pane", &freed).is_empty());
    }

    #[test]
    fn keys_read_the_same_whatever_way_they_are_spelled() {
        assert!(same_keys("secondary-k", "ctrl-k", LINUX));
        assert!(same_keys("secondary-k", "cmd-k", MAC));
        assert!(!same_keys("secondary-k", "ctrl-k", MAC));
        assert!(same_keys("shift-ctrl-k", "ctrl-shift-k", LINUX));
        assert!(!same_keys("ctrl-k", "ctrl-shift-k", LINUX));
        assert!(same_keys("g g", "g g", LINUX));
        assert!(!same_keys("g g", "g", LINUX));
    }

    #[test]
    fn a_clash_names_the_other_command_that_has_the_keys() {
        let none = Keymap::default();
        assert_eq!(
            clash_of("Copy to Other Pane", "f6", &none, LINUX),
            Some("Move to Other Pane")
        );
        assert_eq!(
            clash_of("Rename", "ctrl-backspace", &none, LINUX),
            Some("Move to Trash")
        );
        assert_eq!(clash_of("Copy to Other Pane", "f5", &none, LINUX), None);
        assert_eq!(clash_of("Copy to Other Pane", "alt-k", &none, LINUX), None);
        let moved = custom("Move to Other Pane", &["alt-k"]);
        assert_eq!(clash_of("Copy to Other Pane", "f6", &moved, LINUX), None);
        assert_eq!(
            clash_of("Copy to Other Pane", "alt-k", &moved, LINUX),
            Some("Move to Other Pane")
        );
    }

    #[test]
    fn contexts_overlap_when_equal_or_when_either_is_global() {
        assert!(overlap(Some("FilePane"), Some("FilePane")));
        assert!(overlap(Some("FilePane"), None));
        assert!(overlap(None, Some("FilePane")));
        assert!(overlap(None, None));
        assert!(!overlap(Some("FilePane"), Some("QuickView")));
    }

    #[test]
    fn keys_are_shown_with_the_names_of_the_platform() {
        assert_eq!(show_keys("secondary-shift-l", LINUX), "Ctrl+Shift+L");
        assert_eq!(show_keys("secondary-shift-l", MAC), "Cmd+Shift+L");
        assert_eq!(
            show_keys("secondary-shift-l", OperatingSystem::Windows),
            "Ctrl+Shift+L"
        );
        assert_eq!(show_keys("win-e", OperatingSystem::Windows), "Win+E");
        assert_eq!(show_keys("super-e", LINUX), "Super+E");
        assert_eq!(show_keys("cmd-alt-c", MAC), "Cmd+Alt+C");
        assert_eq!(show_keys("ctrl-`", MAC), "Ctrl+`");
        assert_eq!(show_keys("f5", MAC), "F5");
        assert_eq!(show_keys("alt-enter", LINUX), "Alt+Enter");
        assert_eq!(show_keys("shift-delete", LINUX), "Shift+Del");
        assert_eq!(show_keys("fn-f5", LINUX), "Fn+F5");
        assert_eq!(show_keys("g g", LINUX), "G G");
        assert_eq!(show_keys("ctrl-", LINUX), "Ctrl+");
        assert_eq!(show_keys("a-b", LINUX), "a-b");
        assert_eq!(show_keys("", LINUX), "");
    }

    #[test]
    fn a_shortcut_is_the_first_key_of_the_command_or_nothing() {
        let none = Keymap::default();
        assert_eq!(shortcut("Move to Trash", &none, LINUX), "F8");
        assert_eq!(shortcut("Compress to ZIP", &none, LINUX), "");
        let moved = custom("Rename", &["alt-r", "f2"]);
        assert_eq!(shortcut("Rename", &moved, LINUX), "Alt+R");
        assert_eq!(shortcut_of_action(&RenameItem, &moved, LINUX), "Alt+R");
        assert_eq!(shortcut_of_action(&CompressZip, &none, LINUX), "");
        assert_eq!(shortcut_of_action(&FavoriteThisFolder, &none, LINUX), "");
    }
}
