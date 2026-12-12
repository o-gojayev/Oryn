use std::cell::RefCell;
use std::collections::HashSet;
use std::rc::Rc;

use gpui_kit::{App, KeyBinding, Keystroke, PlatformKeyboardMapper, actions};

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
        CalculateFolderSizes,
        ToggleFlatView,
        ToggleDimensionsColumn,
        ToggleLengthColumn,
        ToggleTypeFolders,
        ToggleTypeImages,
        ToggleTypeVideos,
        ToggleTypeAudio,
        ToggleTypeDocuments,
        ToggleTypeArchives,
        ToggleTypeCode,
        ClearTypeFilters,
        StopListing,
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
        GoBackTo,
        GoForwardTo,
        ToggleMark,
        ZoomIn,
        ZoomOut,
        ScaleUp,
        ScaleDown,
        ScaleReset,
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
        MakeLink,
        SetDate,
        ShowLinkTarget,
        CompressZip,
        CompressZipWithPassword,
        CompressAs,
        EncryptFiles,
        DecryptFiles,
        ExtractHere,
        SplitFile,
        ConvertPictures,
        JoinFiles,
        NewFolder,
        NewFolderWithSelection,
        NewFile,
        DeleteItems,
        DeletePermanently,
        RefreshPanes,
        Undo,
        Redo,
        CopyPath,
        CopyPathAs,
        CopyContents,
        CopyPathName,
        CopyPathStem,
        CopyPathParent,
        CopyPathQuoted,
        CopyPathShell,
        CopyPathPosix,
        CopyPathWindows,
        CopyPathUrl,
        CopyPathRelative,
        OpenContextMenu,
        MultiRename,
        OpenPalette,
        OpenSettings,
        MoveSectionUp,
        MoveSectionDown,
        SettingsNextFocus,
        SettingsPreviousFocus,
        ShowSearch,
        ShowReplace,
        ShowGit,
        ShowFileHistory,
        ShowCompare,
        ShowDuplicates,
        ShowEmptyFolders,
        ShowChecksums,
        ShowDiskSpace,
        ShowStats,
        ShowHome,
        ShowTrash,
        ShowTags,
        ShowSftp,
        QuickLook,
        TypeSpace,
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
        TogglePreviewPanel,
        ToggleTerminal,
        ToggleShelf,
        EjectDrive,
        RenameSavedSearch,
        EditSavedSearch,
        RemoveSavedSearch,
        AddToShelf,
        CopyShelfHere,
        MoveShelfHere,
        FocusSearch,
        CycleTray,
        PickThemeBefore,
        PickThemeAfter,
        PickRowHeightBefore,
        PickRowHeightAfter,
        PickCipherBefore,
        PickCipherAfter,
        PickBefore,
        PickAfter,
        NewTab,
        OpenInNewTab,
        ReopenClosedTab,
        CloseTab,
        CloseOtherTabs,
        CloseTabsToTheRight,
        PinTab,
        UnpinTab,
        BackToPinnedFolder,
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
        PasteAsFile,
        GoToPath,
        JumpToFolder,
        ClearFolderHistory,
        OpenMoreMenu,
    ]
);

#[derive(Clone, Debug, PartialEq, gpui_kit::Action)]
#[action(namespace = oryn, no_json)]
pub struct RunCommand(pub String);

#[derive(Clone, Debug, PartialEq, gpui_kit::Action)]
#[action(namespace = oryn, no_json)]
pub struct StopCommand(pub u64);

pub fn bind_keys(cx: &mut App) {
    cx.bind_keys([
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
        KeyBinding::new(sec("1"), ViewList, None),
        KeyBinding::new(sec("2"), ViewGrid, None),
        KeyBinding::new(sec("3"), ViewColumns, None),
        KeyBinding::new("pageup", PageUp, Some("FilePane")),
        KeyBinding::new("pagedown", PageDown, Some("FilePane")),
        KeyBinding::new("home", MoveHome, Some("FilePane")),
        KeyBinding::new("end", MoveEnd, Some("FilePane")),
        KeyBinding::new("enter", OpenEntry, Some("FilePane")),
        KeyBinding::new("backspace", GoParent, Some("FilePane")),
        KeyBinding::new("alt-up", GoParent, Some("FilePane")),
        KeyBinding::new("alt-left", GoBack, Some("FilePane")),
        KeyBinding::new("alt-right", GoForward, Some("FilePane")),
        KeyBinding::new("escape", StopListing, Some("FilePane")),
        KeyBinding::new("space", QuickLook, Some("FilePane")),
        KeyBinding::new("space", TypeSpace, Some("TypeJumping")),
        KeyBinding::new("shift-space", ToggleMark, Some("FilePane")),
        KeyBinding::new("insert", ToggleMark, Some("FilePane")),
        KeyBinding::new(sec("a"), MarkAll, Some("FilePane")),
        KeyBinding::new("alt-s", SelectByMask, Some("FilePane")),
        KeyBinding::new("alt-d", DeselectByMask, Some("FilePane")),
        KeyBinding::new("alt-i", InvertSelection, Some("FilePane")),
        KeyBinding::new("alt-a", ClearSelection, Some("FilePane")),
        KeyBinding::new("alt-e", SelectByExtension, Some("FilePane")),
        KeyBinding::new("escape", CancelPrompt, Some("Dialog")),
        KeyBinding::new("escape", CancelPrompt, Some("ConfirmDialog")),
        KeyBinding::new("up", MoveUp, Some("SettingsDialog")),
        KeyBinding::new("left", PickThemeBefore, Some("ThemeGroup")),
        KeyBinding::new("right", PickThemeAfter, Some("ThemeGroup")),
        KeyBinding::new("left", PickRowHeightBefore, Some("RowHeightGroup")),
        KeyBinding::new("right", PickRowHeightAfter, Some("RowHeightGroup")),
        KeyBinding::new("left", PickCipherBefore, Some("CipherGroup")),
        KeyBinding::new("right", PickCipherAfter, Some("CipherGroup")),
        KeyBinding::new("left", PickBefore, Some("PackGroup")),
        KeyBinding::new("right", PickAfter, Some("PackGroup")),
        KeyBinding::new("down", MoveDown, Some("SettingsDialog")),
        KeyBinding::new("pageup", PageUp, Some("SettingsDialog")),
        KeyBinding::new("pagedown", PageDown, Some("SettingsDialog")),
        KeyBinding::new("home", MoveHome, Some("SettingsDialog")),
        KeyBinding::new("end", MoveEnd, Some("SettingsDialog")),
        KeyBinding::new("up", MoveSectionUp, Some("SettingsSections")),
        KeyBinding::new("down", MoveSectionDown, Some("SettingsSections")),
        KeyBinding::new("tab", SettingsNextFocus, Some("SettingsDialog")),
        KeyBinding::new("shift-tab", SettingsPreviousFocus, Some("SettingsDialog")),
        KeyBinding::new("enter", ConfirmPrompt, Some("ConfirmDialog")),
        KeyBinding::new(sec("backspace"), DeleteItems, Some("FilePane")),
        KeyBinding::new("f2", RenameItem, Some("FilePane")),
        KeyBinding::new("f5", CopyToOther, Some("FilePane")),
        KeyBinding::new("shift-f5", DuplicateItems, Some("FilePane")),
        KeyBinding::new("f6", MoveToOther, Some("FilePane")),
        KeyBinding::new("f7", NewFolder, Some("FilePane")),
        KeyBinding::new(GROUP_KEY, NewFolderWithSelection, Some("FilePane")),
        KeyBinding::new("shift-f7", NewFile, Some("FilePane")),
        KeyBinding::new("f8", DeleteItems, Some("FilePane")),
        KeyBinding::new("f4", OpenInEditor, Some("FilePane")),
        KeyBinding::new("delete", DeleteItems, Some("FilePane")),
        KeyBinding::new("shift-f8", DeletePermanently, Some("FilePane")),
        KeyBinding::new("shift-delete", DeletePermanently, Some("FilePane")),
        KeyBinding::new(sec("r"), RefreshPanes, None),
        KeyBinding::new(sec("z"), Undo, Some("FilePane")),
        KeyBinding::new(sec("shift-z"), Redo, Some("FilePane")),
        KeyBinding::new("shift-f10", OpenContextMenu, Some("FilePane")),
        KeyBinding::new("up", MoveUp, Some("ContextMenu")),
        KeyBinding::new("down", MoveDown, Some("ContextMenu")),
        KeyBinding::new("enter", ConfirmPrompt, Some("ContextMenu")),
        KeyBinding::new("escape", CancelPrompt, Some("ContextMenu")),
        KeyBinding::new(sec("m"), MultiRename, Some("FilePane")),
        KeyBinding::new(
            if cfg!(target_os = "macos") {
                "cmd-alt-c"
            } else {
                "ctrl-shift-c"
            },
            CopyPath,
            Some("FilePane"),
        ),
        KeyBinding::new("tab", SwitchPane, Some("FilePane")),
        KeyBinding::new(sec("f"), FocusSearch, None),
        KeyBinding::new(sec("b"), ToggleSidebar, None),
        KeyBinding::new("f9", ToggleTerminal, None),
        KeyBinding::new(sec("p"), OpenPalette, None),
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
        KeyBinding::new(sec("shift-f"), ShowSearch, None),
        KeyBinding::new(sec("shift-h"), ShowReplace, None),
        KeyBinding::new(sec("shift-g"), ShowGit, None),
        KeyBinding::new(sec("shift-l"), ShowFileHistory, None),
        KeyBinding::new(sec("shift-d"), ShowCompare, None),
        KeyBinding::new(sec("shift-u"), ShowDuplicates, None),
        KeyBinding::new(sec("shift-k"), ShowChecksums, None),
        KeyBinding::new(sec("shift-s"), ShowDiskSpace, None),
        KeyBinding::new(sec("shift-y"), ShowStats, None),
        KeyBinding::new(sec("shift-r"), ShowSftp, None),
        KeyBinding::new(sec("shift-p"), OpenPalette, None),
        KeyBinding::new(sec("t"), NewTab, None),
        KeyBinding::new(sec("shift-t"), ReopenClosedTab, None),
        KeyBinding::new(sec("w"), CloseTab, None),
        KeyBinding::new("ctrl-tab", NextTab, None),
        KeyBinding::new("ctrl-shift-tab", PrevTab, None),
        KeyBinding::new(sec("q"), Quit, None),
        KeyBinding::new(sec("d"), AddFavorite, Some("FilePane")),
        KeyBinding::new(sec("shift-b"), AddBookmark, Some("FilePane")),
        KeyBinding::new(
            if cfg!(target_os = "macos") {
                "cmd-shift-."
            } else {
                "ctrl-h"
            },
            ToggleHidden,
            None,
        ),
        KeyBinding::new("alt-enter", ShowProperties, Some("FilePane")),
        KeyBinding::new(sec("i"), ShowProperties, Some("FilePane")),
        KeyBinding::new(sec("u"), SwapPanes, None),
        KeyBinding::new(sec("x"), CutItems, Some("FilePane")),
        KeyBinding::new(sec("c"), CopyItems, Some("FilePane")),
        KeyBinding::new(sec("v"), PasteItems, Some("FilePane")),
        KeyBinding::new(sec("l"), GoToPath, None),
        KeyBinding::new(sec("shift-e"), ToggleShelf, None),
        KeyBinding::new(sec("j"), JumpToFolder, None),
        KeyBinding::new(sec("+"), ScaleUp, None),
        KeyBinding::new(sec("0"), ScaleReset, None),
    ]);
    cx.bind_keys(PUNCTUATION.map(|(modifier, key, make)| make(join(modifier, key))));
    sync_layout_keys(cx, &Bound::default());
}

const SECONDARY: &str = if cfg!(target_os = "macos") {
    "cmd"
} else {
    "ctrl"
};

const SECONDARY_ALT: &str = if cfg!(target_os = "macos") {
    "cmd-alt"
} else {
    "ctrl-alt"
};

type MakeBinding = fn(&'static str) -> KeyBinding;

const PUNCTUATION: [(&str, &str, MakeBinding); 7] = [
    (SECONDARY, ",", |k| KeyBinding::new(k, OpenSettings, None)),
    (SECONDARY, "\\", |k| KeyBinding::new(k, TogglePanes, None)),
    ("ctrl", "`", |k| KeyBinding::new(k, ToggleTerminal, None)),
    (SECONDARY, "=", |k| KeyBinding::new(k, ScaleUp, None)),
    (SECONDARY, "-", |k| KeyBinding::new(k, ScaleDown, None)),
    (SECONDARY_ALT, "=", |k| {
        KeyBinding::new(k, ZoomIn, Some("FilePane"))
    }),
    (SECONDARY_ALT, "-", |k| {
        KeyBinding::new(k, ZoomOut, Some("FilePane"))
    }),
];

type Bound = Rc<RefCell<HashSet<String>>>;

fn join(modifier: &str, key: &str) -> &'static str {
    Box::leak(format!("{modifier}-{key}").into_boxed_str())
}

fn sync_layout_keys(cx: &mut App, bound: &Bound) {
    let mapper = cx.keyboard_mapper().clone();
    let typed = |key| typed_key(mapper.as_ref(), key);
    add_layout_keys(cx, &typed, bound, cfg!(windows));
}

pub(crate) fn typed_key(mapper: &dyn PlatformKeyboardMapper, key: &'static str) -> String {
    mapper
        .map_key_equivalent(Keystroke::parse(key).unwrap(), true)
        .inner()
        .key
        .clone()
}

pub(crate) fn add_layout_keys(
    cx: &mut App,
    typed_key: &dyn Fn(&'static str) -> String,
    bound: &Bound,
    enabled: bool,
) {
    let mut bound = bound.borrow_mut();
    let fresh = PUNCTUATION.map(|(modifier, key, make)| {
        let typed = typed_key(join(modifier, key));
        let taken = typed.chars().all(|c| c.is_ascii_alphanumeric())
            || PUNCTUATION.iter().any(|(_, other, _)| *other == typed);
        (enabled && !taken && bound.insert(format!("{modifier}-{typed}")))
            .then(|| make(join(modifier, &typed)))
    });
    cx.bind_keys(fresh.into_iter().flatten());
}

pub(crate) const GROUP_KEY: &str = ["ctrl-alt-n", "cmd-ctrl-n"][cfg!(target_os = "macos") as usize];
pub(crate) const GROUP_HINT: &str =
    ["Ctrl+Alt+N", "Cmd+Ctrl+N"][cfg!(target_os = "macos") as usize];
pub(crate) const GROUP_MENU_HINT: &str =
    ["Ctrl+Alt+N", "\u{2303}\u{2318}N"][cfg!(target_os = "macos") as usize];

pub(crate) fn sec(rest: &str) -> &'static str {
    let prefix = if cfg!(target_os = "macos") {
        "cmd"
    } else {
        "ctrl"
    };
    Box::leak(format!("{prefix}-{rest}").into_boxed_str())
}
