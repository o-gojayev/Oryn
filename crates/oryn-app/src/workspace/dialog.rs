use std::path::{Path, PathBuf};

use zeroize::Zeroizing;

use gpui_kit::base::FocusTrapElement as _;
use gpui_kit::component::input::Input;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::scale::px;
use oryn_core::batch::{self, BatchKind};
use oryn_core::clash::{self, Clash, Facts, Preview, Side};
use oryn_core::compare::{CompareFilesIn, compare_files};
use oryn_core::format::{fmt_size, time_text};
use oryn_core::job_queue::JobId;
use oryn_core::plain_error::plain_error;
use oryn_core::saved_searches::SavedSearch;
use oryn_core::services::archive_format::Packing;
use oryn_core::services::fs_transfer::OverwritePolicy;
use oryn_core::services::remote::{mount, transfer};
use oryn_core::services::zip_lock::{self, Cipher, Locked, ZipLock};
use oryn_core::set_date;
use oryn_core::split_join;
use oryn_core::tools::launch::{Os, open_with_command, remember, split_command};
use oryn_core::tools::repo::{DiffLine, LineKind, parse_diff};
use oryn_core::ui::rename::{numbered_name, validate_name};
use oryn_core::update::Release;

use oryn_core::trash_view::TrashEntry;
use oryn_core::undo::Change;

use super::Workspace;
use super::permissions::{self, PermEdit};
use super::picture_batch::{PictureClash, PictureForm};
use super::seal::{SealWork, Unsealed};
use crate::actions::*;
use crate::pane::FilePane;
use crate::theme::{DANGER, DANGER_HOVER, Palette, black_alpha, hex, with_alpha};

const VERIFY_LOCAL_ONLY: &str = "Verify works only between folders on this computer.";

pub enum Dialog {
    Mask {
        selecting: bool,
    },
    NewFolder {
        dir: PathBuf,
    },
    NewFile {
        dir: PathBuf,
    },
    Rename {
        dir: PathBuf,
        old: String,
    },
    Transfer {
        kind: BatchKind,
        sources: Vec<PathBuf>,
        conflicts: Option<Conflicts>,
        verify: bool,
    },
    TransferRename {
        kind: BatchKind,
        sources: Vec<PathBuf>,
        dest: PathBuf,
        source: PathBuf,
        verify: bool,
    },
    Download {
        kind: BatchKind,
        sources: Vec<PathBuf>,
        dest: String,
        dropped: bool,
        bytes: u64,
    },
    Delete {
        sources: Vec<PathBuf>,
        permanent: bool,
    },
    GoTo,
    Info {
        path: PathBuf,
        rows: Vec<(&'static str, String)>,
        editable: bool,
    },
    Permissions(PermEdit),
    Update {
        release: Release,
        stage: UpdateStage,
    },
    OpenWith {
        path: PathBuf,
        recent: Vec<String>,
    },
    SetEditor,
    AddBookmark {
        dir: PathBuf,
        item: Option<String>,
    },
    RenameBookmark {
        index: usize,
    },
    SetDate {
        sources: Vec<PathBuf>,
    },
    Split {
        source: PathBuf,
        dest: PathBuf,
        len: u64,
    },
    JoinClash {
        first: PathBuf,
        dest: PathBuf,
    },
    Pictures(PictureForm),
    PictureClash(PictureClash),
    SaveSearch {
        search: SavedSearch,
    },
    RenameSearch {
        index: usize,
    },
    KeyClash {
        command: String,
        other: String,
        stroke: String,
    },
    TrashClash {
        entries: Vec<TrashEntry>,
        names: Vec<String>,
    },
    TrashPurge {
        entries: Vec<TrashEntry>,
        all: bool,
    },
    Quit {
        jobs: usize,
    },
    ZipPassword {
        sources: Vec<PathBuf>,
        dir: PathBuf,
        cipher: Cipher,
    },
    Compress {
        sources: Vec<PathBuf>,
        dir: PathBuf,
        packing: Packing,
        focus: Vec<FocusHandle>,
    },
    Unlock {
        locked: Locked,
        then: Unlocked,
    },
    Seal {
        sources: Vec<PathBuf>,
        dir: PathBuf,
        keys: bool,
    },
    Unseal {
        sealed: Vec<PathBuf>,
        dir: PathBuf,
        then: Unsealed,
        passphrase: bool,
    },
    SealClash {
        work: SealWork,
        names: Vec<String>,
    },
}

pub enum Unlocked {
    Browse(Entity<FilePane>, PathBuf),
    Open(Entity<FilePane>, PathBuf),
    Preview(PathBuf),
    Extract(Vec<PathBuf>, PathBuf),
    Retry(JobId),
}

pub struct Conflicts {
    pub dir: PathBuf,
    pub clashes: Vec<Clash>,
    pub pair: Option<(PathBuf, PathBuf)>,
    pub diff: Option<Vec<DiffLine>>,
}

const CLASH_ROWS: usize = 20;
const GOTO_ROWS: usize = 8;

impl Conflicts {
    fn new(dir: PathBuf, sources: &[PathBuf], clashes: Vec<Clash>) -> Self {
        let pair = match clashes.as_slice() {
            [only] if !only.existing.is_dir && !only.incoming.is_dir => sources
                .iter()
                .find(|s| {
                    s.file_name()
                        .is_some_and(|n| n.to_string_lossy() == only.name)
                })
                .filter(|_| mount::parse(&dir).is_none())
                .map(|source| (dir.join(&only.name), source.clone())),
            _ => None,
        };
        Self {
            dir,
            clashes,
            pair,
            diff: None,
        }
    }

    fn diff_lines(&self) -> Option<Vec<DiffLine>> {
        let (existing, incoming) = self.pair.as_ref()?;
        let note = |text: String| {
            vec![DiffLine {
                kind: LineKind::Meta,
                old: None,
                new: None,
                text,
            }]
        };
        Some(
            match compare_files(CompareFilesIn {
                left_path: existing.to_string_lossy().into_owned(),
                right_path: incoming.to_string_lossy().into_owned(),
            }) {
                Ok(out) => match out["diff"].as_str().unwrap_or_default() {
                    "" => note("The two files have the same content.".into()),
                    text => parse_diff(text),
                },
                Err(e) => note(e),
            },
        )
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UpdateStage {
    Offer,
    Manual(&'static str),
    Working,
    Failed,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Choice {
    Confirm,
    Verify,
    Overwrite,
    KeepBoth,
    Rename,
    Skip,
    ReplaceIfNewer,
    Compare,
    Browse,
    Recent(usize),
    QuitNow,
    Lock(Cipher),
    Pack(Packing),
    Keys(bool),
    Permissions,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Tone {
    Primary,
    Danger,
    Plain,
}

fn names(sources: &[PathBuf]) -> String {
    let shown: Vec<String> = sources
        .iter()
        .take(3)
        .map(|s| {
            s.file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default()
        })
        .collect();
    let more = sources.len().saturating_sub(shown.len());
    let mut text = shown.join(", ");
    if more > 0 {
        text.push_str(&format!(" and {more} more"));
    }
    text
}

pub(super) fn names_text(list: &[String]) -> String {
    names(&list.iter().map(PathBuf::from).collect::<Vec<_>>())
}

fn rename_suggestion(dest: &Path, source: &Path) -> String {
    let name = source
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let is_dir = source.symlink_metadata().is_ok_and(|m| m.is_dir());
    numbered_name(&name, is_dir, |n| exists_in(dest, n))
}

fn exists_in(dir: &Path, name: &str) -> bool {
    match mount::parse(dir) {
        Some((id, remote)) => {
            transfer::conflicts(&id, &remote, &[name.to_string()]).is_ok_and(|c| !c.is_empty())
        }
        None => dir.join(name).symlink_metadata().is_ok(),
    }
}

pub(super) fn count(n: usize) -> String {
    if n == 1 {
        "1 item".into()
    } else {
        format!("{n} items")
    }
}

impl Dialog {
    pub(super) fn title(&self) -> String {
        match self {
            Dialog::Mask { selecting: true } => "Select by mask".into(),
            Dialog::Mask { selecting: false } => "Deselect by mask".into(),
            Dialog::SetDate { .. } => "Set Modified Date".into(),
            Dialog::Split { source, .. } => {
                format!(
                    "Split \u{201c}{}\u{201d}",
                    names(std::slice::from_ref(source))
                )
            }
            Dialog::Pictures(_) | Dialog::PictureClash(_) => "Resize and Convert Pictures".into(),
            Dialog::NewFolder { .. } => "New folder".into(),
            Dialog::NewFile { .. } => "New file".into(),
            Dialog::Rename { old, .. } => format!("Rename \u{201c}{old}\u{201d}"),
            Dialog::Transfer {
                conflicts: Some(Conflicts { clashes: c, .. }),
                ..
            } => format!(
                "{} already exist{}",
                count(c.len()),
                if c.len() == 1 { "s" } else { "" }
            ),
            Dialog::TransferRename { source, .. } => format!(
                "Rename \u{201c}{}\u{201d}",
                names(std::slice::from_ref(source))
            ),
            Dialog::Transfer { kind, sources, .. } => format!(
                "{} {}",
                if *kind == BatchKind::Copy {
                    "Copy"
                } else {
                    "Move"
                },
                count(sources.len())
            ),
            Dialog::Download { bytes, .. } => {
                format!("Download {} from the cloud?", fmt_size(Some(*bytes)))
            }
            Dialog::Delete {
                sources,
                permanent: false,
            } => format!("Move {} to the Trash?", count(sources.len())),
            Dialog::Delete {
                sources,
                permanent: true,
            } => format!("Delete {} permanently?", count(sources.len())),
            Dialog::GoTo => "Go to folder".into(),
            Dialog::Permissions(edit) => edit.title(),
            Dialog::Info { path, .. } => path
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| path.display().to_string()),
            Dialog::Update {
                release,
                stage: UpdateStage::Working,
            } => format!("Updating to Oryn {}\u{2026}", release.version),
            Dialog::Update { release, .. } => format!("Oryn {} is available", release.version),
            Dialog::OpenWith { path, .. } => {
                format!(
                    "Open \u{201c}{}\u{201d} with",
                    names(std::slice::from_ref(path))
                )
            }
            Dialog::SetEditor => "Editor".into(),
            Dialog::AddBookmark { .. } => "Add Bookmark".into(),
            Dialog::RenameBookmark { .. } => "Rename Bookmark".into(),
            Dialog::SaveSearch { .. } => "Save Search".into(),
            Dialog::RenameSearch { .. } => "Rename Saved Search".into(),
            Dialog::TrashClash { .. } => "Restore".into(),
            Dialog::JoinClash { .. } => "Join Files".into(),
            Dialog::KeyClash { stroke, .. } => {
                format!("{} is already in use", oryn_core::keymap::pretty(stroke))
            }
            Dialog::TrashPurge { all: true, .. } => "Empty Trash".into(),
            Dialog::TrashPurge { all: false, .. } => "Delete Permanently".into(),
            Dialog::Quit { jobs } => format!(
                "Quit with {jobs} unfinished job{}?",
                if *jobs == 1 { "" } else { "s" }
            ),
            Dialog::ZipPassword { .. } => "Compress with password".into(),
            Dialog::Compress { .. } => "Compress As".into(),
            Dialog::Seal { sources, .. } => format!("Encrypt {}", names(sources)),
            Dialog::Unseal { sealed, .. } => format!("Decrypt {}", names(sealed)),
            Dialog::SealClash { names, .. } => format!(
                "{} already exist{}",
                count(names.len()),
                if names.len() == 1 { "s" } else { "" }
            ),
            Dialog::Unlock { locked, .. } => format!(
                "Password for \u{201c}{}\u{201d}",
                locked
                    .entry
                    .clone()
                    .unwrap_or_else(|| names(std::slice::from_ref(&locked.archive)))
            ),
        }
    }

    #[cfg(test)]
    pub fn kind(&self) -> &'static str {
        match self {
            Dialog::Mask { .. } => "mask",
            Dialog::SetDate { .. } => "set-date",
            Dialog::Split { .. } => "split",
            Dialog::JoinClash { .. } => "join-clash",
            Dialog::Pictures(_) => "pictures",
            Dialog::PictureClash(_) => "picture-clash",
            Dialog::NewFolder { .. } => "new-folder",
            Dialog::NewFile { .. } => "new-file",
            Dialog::Rename { .. } => "rename",
            Dialog::Transfer { .. } => "transfer",
            Dialog::TransferRename { .. } => "transfer-rename",
            Dialog::Download { .. } => "download",
            Dialog::Delete { .. } => "delete",
            Dialog::GoTo => "goto",
            Dialog::Info { .. } => "info",
            Dialog::Permissions(_) => "permissions",
            Dialog::Update { .. } => "update",
            Dialog::OpenWith { .. } => "open-with",
            Dialog::SetEditor => "set-editor",
            Dialog::AddBookmark { .. } => "add-bookmark",
            Dialog::RenameBookmark { .. } => "rename-bookmark",
            Dialog::SaveSearch { .. } => "save-search",
            Dialog::RenameSearch { .. } => "rename-search",
            Dialog::TrashClash { .. } => "trash-clash",
            Dialog::KeyClash { .. } => "key-clash",
            Dialog::TrashPurge { .. } => "trash-purge",
            Dialog::Quit { .. } => "quit",
            Dialog::ZipPassword { .. } => "zip-password",
            Dialog::Compress { .. } => "compress",
            Dialog::Unlock { .. } => "unlock",
            Dialog::Seal { .. } => "seal",
            Dialog::Unseal { .. } => "unseal",
            Dialog::SealClash { .. } => "seal-clash",
        }
    }

    pub(super) fn subtitle(&self) -> String {
        match self {
            Dialog::Mask { .. } => "Use * and ? as wildcards, for example *.png".into(),
            Dialog::SetDate { sources } if sources.len() > 1 => format!(
                "{} get the new date. Type the date as {}.",
                count(sources.len()),
                set_date::FORMATS
            ),
            Dialog::SetDate { .. } => format!("Type the date as {}.", set_date::FORMATS),
            Dialog::Split { dest, len, .. } => format!(
                "It is {}. The parts and a checksum file go to {}.",
                fmt_size(Some(*len)),
                dest.display()
            ),
            Dialog::Pictures(form) => form.subtitle(),
            Dialog::PictureClash(clash) => clash.subtitle(),
            Dialog::NewFolder { .. }
            | Dialog::NewFile { .. }
            | Dialog::Rename { .. }
            | Dialog::AddBookmark { .. }
            | Dialog::RenameBookmark { .. }
            | Dialog::SaveSearch { .. }
            | Dialog::RenameSearch { .. } => String::new(),
            Dialog::Transfer {
                conflicts: Some(Conflicts { dir, clashes, .. }),
                ..
            } => {
                let list = names(
                    &clashes
                        .iter()
                        .map(|c| PathBuf::from(&c.name))
                        .collect::<Vec<_>>(),
                );
                match clashes.len() {
                    1 => format!(
                        "{list} in {}. Check which one is newer before you choose.",
                        dir.display()
                    ),
                    n => format!(
                        "{list} in {}. Your choice applies to all {}.",
                        dir.display(),
                        count(n)
                    ),
                }
            }
            Dialog::TransferRename { dest, .. } => {
                format!("Type a new name for this item in {}.", dest.display())
            }
            Dialog::Transfer { sources, .. } => format!("{} to this folder:", names(sources)),
            Dialog::Download { sources, .. } => format!(
                "{} includes files that are stored only in the cloud.",
                names(sources)
            ),
            Dialog::Delete {
                sources,
                permanent: false,
            } => format!(
                "{}. You can restore {} from the Trash.",
                names(sources),
                if sources.len() == 1 { "it" } else { "them" }
            ),
            Dialog::Delete {
                sources,
                permanent: true,
            } => format!("{}. This can't be undone.", names(sources)),
            Dialog::Quit { .. } => {
                "Running jobs are cancelled and waiting jobs are dropped.".into()
            }
            Dialog::JoinClash { first, dest } => format!(
                "\u{201c}{}\u{201d} is already in {}.",
                split_join::joined_name(first).to_string_lossy(),
                dest.display()
            ),
            Dialog::ZipPassword { .. } => "Type the password twice and pick a lock.".into(),
            Dialog::Compress { sources, .. } => {
                format!("Pick the format and compression for {}.", names(sources))
            }
            Dialog::Unlock { .. } => {
                "Oryn keeps the password in memory only until you close the archive.".into()
            }
            Dialog::Seal { keys: false, .. } => {
                "Type the passphrase twice. Anyone with it can open the files.".into()
            }
            Dialog::Seal { keys: true, .. } => "Paste age or SSH public keys, or paths to files of keys, separated by commas. Only the matching private keys open the files.".into(),
            Dialog::Unseal {
                passphrase: true, ..
            } => "Type the passphrase the files were encrypted with.".into(),
            Dialog::Unseal {
                passphrase: false,
                ..
            } => "Type the path of your age or SSH private key file, or choose it.".into(),
            Dialog::SealClash { names, work } => format!(
                "{} in {}. Your choice applies to all {}.",
                names_text(names),
                work.dir().display(),
                count(names.len())
            ),
            Dialog::TrashClash { names, .. } => format!(
                "{} already exists in the original folder. Your choice applies to all {}.",
                names_text(names),
                count(names.len())
            ),
            Dialog::TrashPurge { entries, .. } => format!(
                "{} will be deleted for good. This can't be undone.",
                count(entries.len())
            ),
            Dialog::GoTo => "Type or paste a path. ~ stands for your home folder.".into(),
            Dialog::KeyClash { command, other, .. } => format!(
                "It runs \u{201c}{}\u{201d}. Replace it to run \u{201c}{}\u{201d} instead.",
                super::palette::label_of(other),
                super::palette::label_of(command)
            ),
            Dialog::Info { .. } | Dialog::OpenWith { .. } => String::new(),
            Dialog::Permissions(edit) => edit.subtitle(),
            Dialog::SetEditor => {
                "Editor command, like code -w. Leave empty for the system text editor.".into()
            }
            Dialog::Update { stage, .. } => match stage {
                UpdateStage::Offer => format!(
                    "You have {}. Oryn downloads the update, checks it and restarts.",
                    env!("CARGO_PKG_VERSION")
                ),
                UpdateStage::Manual(reason) => (*reason).into(),
                UpdateStage::Working => {
                    "Downloading and checking the update. Oryn restarts when it's ready.".into()
                }
                UpdateStage::Failed => "The update didn't install. Oryn is unchanged.".into(),
            },
        }
    }

    fn close_label(&self) -> &'static str {
        match self {
            Dialog::Update {
                stage: UpdateStage::Working,
                ..
            } => "Hide",
            Dialog::Update { .. } => "Later",
            Dialog::Quit { .. } => "Keep working",
            Dialog::Info { .. } => "Close",
            _ if self.buttons().is_empty() => "Close",
            _ => "Cancel",
        }
    }

    fn secret(&self) -> bool {
        matches!(
            self,
            Dialog::ZipPassword { .. }
                | Dialog::Unlock { .. }
                | Dialog::Seal { keys: false, .. }
                | Dialog::Unseal {
                    passphrase: true,
                    ..
                }
        )
    }

    fn input_label(&self) -> Option<&'static str> {
        match self {
            _ if self.secret() => Some("Password"),
            Dialog::Seal { .. } => Some("Public keys"),
            Dialog::Unseal { .. } => Some("Key file"),
            _ => None,
        }
    }

    pub fn has_input(&self) -> bool {
        if let Dialog::Permissions(_) = self {
            return cfg!(unix);
        }
        !matches!(
            self,
            Dialog::Delete { .. }
                | Dialog::TrashClash { .. }
                | Dialog::SealClash { .. }
                | Dialog::JoinClash { .. }
                | Dialog::PictureClash(_)
                | Dialog::KeyClash { .. }
                | Dialog::TrashPurge { .. }
                | Dialog::Download { .. }
                | Dialog::Info { .. }
                | Dialog::Update { .. }
                | Dialog::Quit { .. }
                | Dialog::Compress { .. }
                | Dialog::Transfer {
                    conflicts: Some(_),
                    ..
                }
        )
    }

    fn buttons(&self) -> Vec<(SharedString, Choice, Tone)> {
        match self {
            Dialog::SetDate { .. } => vec![("Set".into(), Choice::Confirm, Tone::Primary)],
            Dialog::Split { .. } => vec![("Split".into(), Choice::Confirm, Tone::Primary)],
            Dialog::Pictures(_) => vec![("Convert".into(), Choice::Confirm, Tone::Primary)],
            Dialog::PictureClash(_) => vec![
                ("Skip".into(), Choice::Skip, Tone::Plain),
                ("Keep Both".into(), Choice::KeepBoth, Tone::Plain),
                ("Replace".into(), Choice::Overwrite, Tone::Danger),
            ],
            Dialog::Mask { selecting } => vec![(
                if *selecting { "Select" } else { "Deselect" }.into(),
                Choice::Confirm,
                Tone::Primary,
            )],
            Dialog::NewFolder { .. } | Dialog::NewFile { .. } => {
                vec![("Create".into(), Choice::Confirm, Tone::Primary)]
            }
            Dialog::Rename { .. } => vec![("Rename".into(), Choice::Confirm, Tone::Primary)],
            Dialog::AddBookmark { .. } => vec![("Add".into(), Choice::Confirm, Tone::Primary)],
            Dialog::RenameBookmark { .. } | Dialog::RenameSearch { .. } => {
                vec![("Rename".into(), Choice::Confirm, Tone::Primary)]
            }
            Dialog::SaveSearch { .. } => vec![("Save".into(), Choice::Confirm, Tone::Primary)],
            Dialog::Transfer {
                conflicts: Some(found),
                ..
            } => {
                let mut buttons = vec![
                    ("Keep existing".into(), Choice::Skip, Tone::Plain),
                    ("Keep both".into(), Choice::KeepBoth, Tone::Plain),
                ];
                if found.clashes.len() == 1 {
                    buttons.push(("Rename\u{2026}".into(), Choice::Rename, Tone::Plain));
                }
                if found.pair.is_some() {
                    let label = if found.diff.is_some() {
                        "Hide diff"
                    } else {
                        "Compare"
                    };
                    buttons.push((label.into(), Choice::Compare, Tone::Plain));
                }
                buttons.push((
                    "Replace if newer".into(),
                    Choice::ReplaceIfNewer,
                    Tone::Plain,
                ));
                buttons.push(("Replace".into(), Choice::Overwrite, Tone::Primary));
                buttons
            }
            Dialog::TransferRename { kind, .. } => vec![(
                if *kind == BatchKind::Copy {
                    "Copy"
                } else {
                    "Move"
                }
                .into(),
                Choice::Confirm,
                Tone::Primary,
            )],
            Dialog::Transfer {
                kind,
                sources,
                verify,
                ..
            } => {
                let verb = if *kind == BatchKind::Copy {
                    "Copy"
                } else {
                    "Move"
                };
                let mut buttons = Vec::new();
                let local = sources
                    .iter()
                    .all(|s| !oryn_core::vfs::is_virtual(s) && mount::parse(s).is_none());
                if !*verify && local {
                    buttons.push((
                        format!("{verb} and verify").into(),
                        Choice::Verify,
                        Tone::Plain,
                    ));
                }
                buttons.push((verb.into(), Choice::Confirm, Tone::Primary));
                buttons
            }
            Dialog::Download { .. } => vec![("Download".into(), Choice::Confirm, Tone::Primary)],
            Dialog::Delete {
                permanent: false, ..
            } => vec![("Move to Trash".into(), Choice::Confirm, Tone::Danger)],
            Dialog::Delete {
                permanent: true, ..
            } => vec![("Delete".into(), Choice::Confirm, Tone::Danger)],
            Dialog::JoinClash { .. } => vec![
                ("Keep Both".into(), Choice::KeepBoth, Tone::Plain),
                ("Replace".into(), Choice::Overwrite, Tone::Danger),
            ],
            Dialog::TrashClash { .. } => vec![
                ("Skip".into(), Choice::Skip, Tone::Plain),
                ("Keep Both".into(), Choice::KeepBoth, Tone::Plain),
                ("Replace".into(), Choice::Overwrite, Tone::Danger),
            ],
            Dialog::TrashPurge { all: true, .. } => {
                vec![("Empty Trash".into(), Choice::Confirm, Tone::Danger)]
            }
            Dialog::TrashPurge { all: false, .. } => {
                vec![("Delete Permanently".into(), Choice::Confirm, Tone::Danger)]
            }
            Dialog::Quit { .. } => vec![("Quit anyway".into(), Choice::QuitNow, Tone::Danger)],
            Dialog::GoTo => vec![("Go".into(), Choice::Confirm, Tone::Primary)],
            Dialog::Info { editable, .. } if *editable => vec![(
                permissions::EDIT_LABEL.into(),
                Choice::Permissions,
                Tone::Plain,
            )],
            Dialog::Info { .. } => Vec::new(),
            Dialog::Permissions(_) => vec![("Apply".into(), Choice::Confirm, Tone::Primary)],
            Dialog::Update { stage, .. } => match stage {
                UpdateStage::Offer => vec![
                    ("Release notes".into(), Choice::Browse, Tone::Plain),
                    ("Update and restart".into(), Choice::Confirm, Tone::Primary),
                ],
                UpdateStage::Manual(_) => {
                    vec![("Open release page".into(), Choice::Browse, Tone::Primary)]
                }
                UpdateStage::Working => Vec::new(),
                UpdateStage::Failed => vec![
                    ("Open release page".into(), Choice::Browse, Tone::Plain),
                    ("Try again".into(), Choice::Confirm, Tone::Primary),
                ],
            },
            Dialog::OpenWith { recent, .. } => recent
                .iter()
                .enumerate()
                .skip(1)
                .take(4)
                .map(|(k, app)| (app.clone().into(), Choice::Recent(k), Tone::Plain))
                .chain(std::iter::once((
                    "Open".into(),
                    Choice::Confirm,
                    Tone::Primary,
                )))
                .collect(),
            Dialog::SetEditor => vec![("Save".into(), Choice::Confirm, Tone::Primary)],
            Dialog::KeyClash { .. } => vec![("Replace".into(), Choice::Confirm, Tone::Primary)],
            Dialog::ZipPassword { .. } | Dialog::Compress { .. } => {
                vec![("Compress".into(), Choice::Confirm, Tone::Primary)]
            }
            Dialog::Unlock { .. } => vec![("Unlock".into(), Choice::Confirm, Tone::Primary)],
            Dialog::Seal { .. } => vec![("Encrypt".into(), Choice::Confirm, Tone::Primary)],
            Dialog::Unseal {
                passphrase: true, ..
            } => vec![("Decrypt".into(), Choice::Confirm, Tone::Primary)],
            Dialog::Unseal { .. } => vec![
                ("Choose\u{2026}".into(), Choice::Browse, Tone::Plain),
                ("Decrypt".into(), Choice::Confirm, Tone::Primary),
            ],
            Dialog::SealClash { .. } => vec![
                ("Skip".into(), Choice::Skip, Tone::Plain),
                ("Keep Both".into(), Choice::KeepBoth, Tone::Plain),
                ("Replace".into(), Choice::Overwrite, Tone::Danger),
            ],
        }
    }
}

impl Workspace {
    pub(super) fn open_dialog(
        &mut self,
        dialog: Dialog,
        value: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let has_input = dialog.has_input();
        let secret = dialog.secret();
        self.dialog = Some(dialog);
        self.dialog_error = None;
        self.dialog_repeat
            .update(cx, |s, cx| s.set_value("", window, cx));
        self.dialog_input.update(cx, |s, cx| {
            s.set_masked(secret, window, cx);
            s.set_value(value.to_string(), window, cx);
            s.select_all(window, cx);
            if has_input {
                s.focus(window, cx);
            }
        });
        if !has_input {
            window.focus(&self.dialog_focus, cx);
        }
        cx.notify();
    }

    pub(super) fn select_stem(&mut self, name: &str, cx: &mut Context<Self>) {
        let stem = Path::new(name)
            .file_stem()
            .map_or(name.len(), |stem| stem.len());
        self.dialog_input
            .update(cx, |s, cx| s.set_selected_range(0..stem, cx));
    }

    pub(super) fn begin_transfer(
        &mut self,
        kind: BatchKind,
        sources: Vec<PathBuf>,
        dest: String,
        dropped: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let bytes = oryn_core::cloud::download_bytes(&sources);
        if bytes == 0 {
            return self.start_transfer(kind, sources, dest, dropped, window, cx);
        }
        let dialog = Dialog::Download {
            kind,
            sources,
            dest,
            dropped,
            bytes,
        };
        self.open_dialog(dialog, "", window, cx);
    }

    fn start_transfer(
        &mut self,
        kind: BatchKind,
        sources: Vec<PathBuf>,
        dest: String,
        dropped: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let dialog = Dialog::Transfer {
            kind,
            sources,
            conflicts: None,
            verify: self.settings.verify_copies,
        };
        self.open_dialog(dialog, &dest, window, cx);
        if dropped {
            self.choose(Choice::Confirm, window, cx);
        }
    }

    pub(super) fn open_mask(
        &mut self,
        selecting: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_dialog(Dialog::Mask { selecting }, "*", window, cx);
    }

    pub(super) fn refresh_goto(&mut self, cx: &App) {
        self.goto_sel = None;
        if !matches!(self.dialog, Some(Dialog::GoTo)) {
            return self.goto.clear();
        }
        let text = self.dialog_input.read(cx).value().to_string();
        self.goto = if super::palette::expand(&text).is_some_and(|p| p.is_dir()) {
            Vec::new()
        } else {
            self.frecency
                .query(&text, oryn_core::recent::now_ms(), GOTO_ROWS)
        };
    }

    fn step_goto(&mut self, delta: isize, cx: &mut Context<Self>) {
        let last = self.goto.len() as isize - 1;
        let at = self.goto_sel.map_or(-1, |s| s as isize) + delta;
        self.goto_sel = usize::try_from(at.min(last)).ok();
        cx.notify();
    }

    pub(super) fn close_prompt(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.dialog.as_ref().is_some_and(Dialog::secret) {
            self.forget_typed_password(window, cx);
        }
        self.dialog = None;
        self.goto.clear();
        self.goto_sel = None;
        self.dialog_error = None;
        if let Some(settings) = self.settings_open.clone() {
            window.focus(&settings, cx);
        } else if !self.refocus_tool(window, cx) {
            self.focus_pane(self.active, window, cx);
        }
        cx.notify();
    }

    pub(super) fn confirm_prompt(
        &mut self,
        _: &ConfirmPrompt,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let choice = match &self.dialog {
            Some(Dialog::Transfer {
                conflicts: Some(_), ..
            }) => Choice::Overwrite,
            _ => Choice::Confirm,
        };
        self.choose(choice, window, cx);
    }

    fn cancel_prompt(&mut self, _: &CancelPrompt, window: &mut Window, cx: &mut Context<Self>) {
        self.close_prompt(window, cx);
    }

    pub(super) fn forget_typed_password(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        for input in [&self.dialog_input, &self.dialog_repeat] {
            input.update(cx, |s, cx| s.set_value("", window, cx));
        }
    }

    pub(super) fn ask_password(
        &mut self,
        locked: Locked,
        then: Unlocked,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let free = self.dialog.is_none();
        if free {
            self.open_dialog(Dialog::Unlock { locked, then }, "", window, cx);
        }
        free
    }

    fn unlock(
        &mut self,
        locked: Locked,
        then: Unlocked,
        password: Zeroizing<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.close_prompt(window, cx);
        let task = cx.background_spawn({
            let locked = locked.clone();
            async move {
                let unlocked = zip_lock::unlocks(&locked, &password);
                (unlocked, password)
            }
        });
        cx.spawn_in(window, async move |this, cx| {
            let (unlocked, password) = task.await;
            let _ = this.update_in(cx, |ws, window, cx| {
                let error = match unlocked {
                    Ok(true) => {
                        zip_lock::remember(&locked.archive, &password);
                        return ws.unlocked(then, window, cx);
                    }
                    Ok(false) => "Wrong password. Try again.".to_string(),
                    Err(e) => e.to_string(),
                };
                if ws.ask_password(locked, then, window, cx) {
                    ws.fail(error, cx);
                } else {
                    ws.notify_active(error, cx);
                }
            });
        })
        .detach();
    }

    fn unlocked(&mut self, then: Unlocked, window: &mut Window, cx: &mut Context<Self>) {
        match then {
            Unlocked::Browse(pane, path) => pane.update(cx, |p, cx| p.navigate(path, cx)),
            Unlocked::Open(pane, path) => pane.update(cx, |p, cx| p.open_file(path, cx)),
            Unlocked::Preview(path) => self.preview(path, window, cx),
            Unlocked::Extract(archives, dir) => self.extract_archives(archives, dir, window, cx),
            Unlocked::Retry(id) => self.retry_failed(id, cx),
        }
    }

    pub(super) fn refusal(&self, typed: &str, cx: &App) -> Option<&'static str> {
        if typed.is_empty() {
            Some("Type a password.")
        } else if typed != self.dialog_repeat.read(cx).value().as_ref() {
            Some("The passwords don't match.")
        } else {
            None
        }
    }

    pub(super) fn fail(&mut self, text: impl Into<SharedString>, cx: &mut Context<Self>) {
        let text: SharedString = text.into();
        self.dialog_error = Some(plain_error(&text).into());
        cx.notify();
    }

    pub(super) fn choose(&mut self, choice: Choice, window: &mut Window, cx: &mut Context<Self>) {
        let Some(dialog) = self.dialog.take() else {
            return;
        };
        let typed = Zeroizing::new(self.dialog_input.read(cx).value().to_string());
        let value = if dialog.secret() {
            String::new()
        } else {
            typed.trim().to_string()
        };
        match dialog {
            Dialog::Unlock { locked, then } if typed.is_empty() => {
                self.dialog = Some(Dialog::Unlock { locked, then });
                self.fail("Type the password.", cx);
            }
            Dialog::Unlock { locked, then } => {
                self.forget_typed_password(window, cx);
                self.unlock(locked, then, typed, window, cx);
            }
            Dialog::ZipPassword {
                sources,
                dir,
                cipher,
            } => {
                if let Choice::Lock(cipher) = choice {
                    self.dialog = Some(Dialog::ZipPassword {
                        sources,
                        dir,
                        cipher,
                    });
                    return cx.notify();
                }
                if let Some(refusal) = self.refusal(&typed, cx) {
                    self.dialog = Some(Dialog::ZipPassword {
                        sources,
                        dir,
                        cipher,
                    });
                    return self.fail(refusal, cx);
                }
                self.forget_typed_password(window, cx);
                self.close_prompt(window, cx);
                let lock = ZipLock {
                    cipher,
                    password: typed,
                };
                self.compress_locked(sources, dir, lock, cx);
            }
            Dialog::Compress {
                sources,
                dir,
                packing,
                focus,
            } => {
                if let Choice::Pack(packing) = choice {
                    self.dialog = Some(Dialog::Compress {
                        sources,
                        dir,
                        packing,
                        focus,
                    });
                    return cx.notify();
                }
                self.close_prompt(window, cx);
                self.compress_packed(sources, dir, packing, cx);
            }
            Dialog::Seal { sources, dir, keys } => {
                self.choose_seal(sources, dir, keys, choice, typed, value, window, cx)
            }
            Dialog::Unseal {
                sealed,
                dir,
                then,
                passphrase,
            } => {
                let asked = super::seal::Asked {
                    sealed,
                    dir,
                    then,
                    passphrase,
                };
                self.choose_unseal(asked, choice, typed, value, window, cx)
            }
            Dialog::SealClash { work, .. } => self.seal_chosen(work, choice, window, cx),
            Dialog::SetDate { sources } => match set_date::parse_local(&value) {
                Ok(time) => self.set_dates(sources, time, window, cx),
                Err(e) => {
                    self.dialog = Some(Dialog::SetDate { sources });
                    self.fail(e, cx);
                }
            },
            Dialog::Split { source, dest, len } => match split_join::plan(&source, &dest, &value) {
                Ok(size) => {
                    self.close_prompt(window, cx);
                    self.start_split(source, dest, size, cx);
                }
                Err(e) => {
                    self.dialog = Some(Dialog::Split { source, dest, len });
                    self.fail(e, cx);
                }
            },
            Dialog::Pictures(form) => self.choose_pictures(form, &value, window, cx),
            Dialog::PictureClash(clash) => self.choose_picture_clash(clash, choice, window, cx),
            Dialog::Mask { selecting } => {
                if !value.is_empty() {
                    self.active_pane()
                        .clone()
                        .update(cx, |p, cx| p.apply_mask(&value, selecting, cx));
                }
                self.close_prompt(window, cx);
            }
            Dialog::NewFolder { dir } => self.create_entry(dir, value, true, window, cx),
            Dialog::NewFile { dir } => self.create_entry(dir, value, false, window, cx),
            Dialog::AddBookmark { dir, item } => {
                match self.bookmarks.add(&value, &dir, item.as_deref()) {
                    Ok(_) => {
                        self.bookmarks.save();
                        self.close_prompt(window, cx);
                    }
                    Err(e) => {
                        self.dialog = Some(Dialog::AddBookmark { dir, item });
                        self.fail(e, cx);
                    }
                }
            }
            Dialog::RenameBookmark { index } => match self.bookmarks.rename(index, &value) {
                Ok(()) => {
                    self.bookmarks.save();
                    self.close_prompt(window, cx);
                }
                Err(e) => {
                    self.dialog = Some(Dialog::RenameBookmark { index });
                    self.fail(e, cx);
                }
            },
            Dialog::SaveSearch { search } => match self.saved_searches.add(&value, &search) {
                Ok(_) => {
                    self.saved_searches.save();
                    self.close_prompt(window, cx);
                }
                Err(e) => {
                    self.dialog = Some(Dialog::SaveSearch { search });
                    self.fail(e, cx);
                }
            },
            Dialog::RenameSearch { index } => match self.saved_searches.rename(index, &value) {
                Ok(()) => {
                    self.saved_searches.save();
                    self.close_prompt(window, cx);
                }
                Err(e) => {
                    self.dialog = Some(Dialog::RenameSearch { index });
                    self.fail(e, cx);
                }
            },
            Dialog::Rename { dir, old } => match validate_name(&value) {
                Err(e) => {
                    self.dialog = Some(Dialog::Rename { dir, old });
                    self.fail(e, cx);
                }
                Ok(name) if name == old => self.close_prompt(window, cx),
                Ok(name) => {
                    let name = name.to_string();
                    let src = dir.join(&old);
                    let dst = dir.join(&name);
                    let result = oryn_core::services::fs_rename::rename(
                        &src.to_string_lossy(),
                        &dst.to_string_lossy(),
                    )
                    .map_err(|e| {
                        if e.root_cause().downcast_ref::<std::io::Error>().is_some() {
                            oryn_core::open_in::explain(
                                &[
                                    (src.as_path(), oryn_core::open_in::Need::Change),
                                    (dst.as_path(), oryn_core::open_in::Need::Change),
                                ],
                                &e.to_string(),
                                &oryn_core::open_in::Budget::start(),
                            )
                        } else {
                            e.to_string()
                        }
                    });
                    match result {
                        Ok(()) => {
                            self.record(format!("Rename \"{old}\""), Change::moved(&src, &dst));
                            self.close_prompt(window, cx);
                            self.refresh_all(Some(&name), cx);
                        }
                        Err(e) => {
                            self.dialog = Some(Dialog::Rename { dir, old });
                            self.fail(e, cx);
                        }
                    }
                }
            },
            Dialog::Transfer {
                kind,
                sources,
                conflicts,
                verify,
            } => {
                let chosen = verify || choice == Choice::Verify;
                let rename_source =
                    conflicts
                        .as_ref()
                        .and_then(|found| match found.clashes.as_slice() {
                            [only] => sources
                                .iter()
                                .find(|s| {
                                    s.file_name()
                                        .is_some_and(|n| n.to_string_lossy() == only.name)
                                })
                                .cloned(),
                            _ => None,
                        });
                let dest = match &conflicts {
                    Some(found) => found.dir.clone(),
                    None => super::palette::expand(&value).unwrap_or_else(|| PathBuf::from(&value)),
                };
                if !dest.is_dir() && oryn_core::services::remote::mount::parse(&dest).is_none() {
                    self.dialog = Some(Dialog::Transfer {
                        kind,
                        sources,
                        conflicts: None,
                        verify,
                    });
                    return self.fail("That folder doesn't exist.", cx);
                }
                if batch::same_place(&sources, &dest) {
                    self.dialog = Some(Dialog::Transfer {
                        kind,
                        sources,
                        conflicts: None,
                        verify,
                    });
                    return self.fail("Pick a different folder, or use Duplicate.", cx);
                }
                if choice == Choice::Verify && mount::parse(&dest).is_some() {
                    self.dialog = Some(Dialog::Transfer {
                        kind,
                        sources,
                        conflicts: None,
                        verify,
                    });
                    return self.fail(VERIFY_LOCAL_ONLY, cx);
                }
                let policy = match choice {
                    Choice::Skip => OverwritePolicy::Skip,
                    Choice::KeepBoth => OverwritePolicy::KeepBoth,
                    Choice::Overwrite => OverwritePolicy::Overwrite,
                    Choice::ReplaceIfNewer => OverwritePolicy::ReplaceIfNewer,
                    Choice::Compare => {
                        let conflicts = conflicts.map(|mut found| {
                            found.diff = match found.diff {
                                Some(_) => None,
                                None => found.diff_lines(),
                            };
                            found
                        });
                        self.dialog = Some(Dialog::Transfer {
                            kind,
                            sources,
                            conflicts,
                            verify: chosen,
                        });
                        cx.notify();
                        return;
                    }
                    Choice::Rename => {
                        let Some(source) = rename_source else {
                            return self.close_prompt(window, cx);
                        };
                        let suggestion = rename_suggestion(&dest, &source);
                        let is_dir = source.is_dir();
                        self.open_dialog(
                            Dialog::TransferRename {
                                kind,
                                sources,
                                dest,
                                source,
                                verify: chosen,
                            },
                            &suggestion,
                            window,
                            cx,
                        );
                        if !is_dir {
                            self.select_stem(&suggestion, cx);
                        }
                        return;
                    }
                    Choice::Confirm
                    | Choice::Verify
                    | Choice::Browse
                    | Choice::Recent(_)
                    | Choice::QuitNow
                    | Choice::Lock(_)
                    | Choice::Pack(_)
                    | Choice::Keys(_)
                    | Choice::Permissions => {
                        let clashes = match mount::parse(&dest) {
                            Some((id, remote)) => match transfer::clashes(&id, &remote, &sources) {
                                Ok(clashes) => clashes,
                                Err(e) => {
                                    self.dialog = Some(Dialog::Transfer {
                                        kind,
                                        sources,
                                        conflicts: None,
                                        verify,
                                    });
                                    return self.fail(e.to_string(), cx);
                                }
                            },
                            None => clash::local(&sources, &dest),
                        };
                        if !clashes.is_empty() {
                            let found = Conflicts::new(dest, &sources, clashes);
                            self.dialog = Some(Dialog::Transfer {
                                kind,
                                sources,
                                conflicts: Some(found),
                                verify: chosen,
                            });
                            window.focus(&self.dialog_focus, cx);
                            cx.notify();
                            return;
                        }
                        OverwritePolicy::KeepBoth
                    }
                };
                self.close_prompt(window, cx);
                self.start_batch_renamed(kind, sources, Some(dest), policy, Vec::new(), chosen, cx);
            }
            Dialog::TransferRename {
                kind,
                sources,
                dest,
                source,
                verify,
            } => match validate_name(&value) {
                Err(e) => {
                    self.dialog = Some(Dialog::TransferRename {
                        kind,
                        sources,
                        dest,
                        source,
                        verify,
                    });
                    self.fail(e, cx);
                }
                Ok(name) if exists_in(&dest, name) => {
                    let taken = format!("\u{201c}{name}\u{201d} already exists.");
                    self.dialog = Some(Dialog::TransferRename {
                        kind,
                        sources,
                        dest,
                        source,
                        verify,
                    });
                    self.fail(taken, cx);
                }
                Ok(name) => {
                    let renames = vec![(source, name.to_string())];
                    self.close_prompt(window, cx);
                    self.start_batch_renamed(
                        kind,
                        sources,
                        Some(dest),
                        OverwritePolicy::Skip,
                        renames,
                        verify,
                        cx,
                    );
                }
            },
            Dialog::GoTo => {
                let here = self.active_pane().read(cx).path.clone();
                let picked = self.goto_sel.and_then(|i| self.goto.get(i)).cloned();
                let target = picked.unwrap_or_else(|| {
                    super::palette::expand(&value).unwrap_or_else(|| here.join(&value))
                });
                if target.is_dir()
                    || oryn_core::vfs::is_archive_file(&target)
                    || virtual_dir(&target)
                {
                    self.close_prompt(window, cx);
                    self.go_to(target, window, cx);
                } else if target.is_file() {
                    self.close_prompt(window, cx);
                    self.active_pane()
                        .clone()
                        .update(cx, |p, cx| p.reveal(&target, cx));
                } else {
                    self.dialog = Some(Dialog::GoTo);
                    self.fail("That folder doesn't exist.", cx);
                }
            }
            Dialog::Info { path, .. } if choice == Choice::Permissions => {
                self.edit_permissions(path, window, cx)
            }
            Dialog::Info { .. } => self.close_prompt(window, cx),
            Dialog::Permissions(edit) => self.apply_permissions(edit, &value, window, cx),
            Dialog::OpenWith { path, recent } => {
                let app = match choice {
                    Choice::Recent(k) => recent.get(k).cloned().unwrap_or_default(),
                    _ => value,
                };
                let launched = open_with_command(&app, &path, Os::current())
                    .and_then(|(program, args)| crate::opener::launch(&program, &args));
                match launched {
                    Ok(()) => {
                        remember(&mut self.settings.open_with, &app);
                        self.persist(cx);
                        self.close_prompt(window, cx);
                    }
                    Err(e) => {
                        self.dialog = Some(Dialog::OpenWith { path, recent });
                        self.fail(e, cx);
                    }
                }
            }
            Dialog::SetEditor => {
                let blank = value.is_empty();
                match split_command(&value) {
                    Err(e) if !blank => {
                        self.dialog = Some(Dialog::SetEditor);
                        self.fail(e, cx);
                    }
                    _ => {
                        self.settings.editor = value;
                        self.persist(cx);
                        self.close_prompt(window, cx);
                    }
                }
            }
            Dialog::Update { release, stage } => {
                self.choose_update(release, stage, choice, window, cx)
            }
            Dialog::Download {
                kind,
                sources,
                dest,
                dropped,
                ..
            } => self.start_transfer(kind, sources, dest, dropped, window, cx),
            Dialog::TrashClash { entries, .. } => self.restore_chosen(entries, choice, window, cx),
            Dialog::JoinClash { first, dest } => {
                self.close_prompt(window, cx);
                let on_clash = match choice {
                    Choice::Overwrite => OverwritePolicy::Overwrite,
                    _ => OverwritePolicy::KeepBoth,
                };
                self.start_join(first, dest, on_clash, cx);
            }
            Dialog::KeyClash {
                command,
                other,
                stroke,
            } => {
                self.replace_key(command, other, stroke, cx);
                self.close_prompt(window, cx);
            }
            Dialog::TrashPurge { entries, .. } => self.purge_chosen(entries, window, cx),
            Dialog::Quit { .. } => match choice {
                Choice::QuitNow => self.quit_anyway(cx),
                _ => self.close_prompt(window, cx),
            },
            Dialog::Delete { sources, permanent } => {
                self.close_prompt(window, cx);
                let kind = if permanent {
                    BatchKind::Delete
                } else {
                    BatchKind::Trash
                };
                self.start_batch(kind, sources, None, OverwritePolicy::Overwrite, cx);
            }
        }
    }

    fn create_entry(
        &mut self,
        dir: PathBuf,
        value: String,
        folder: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let back = |dir| {
            if folder {
                Dialog::NewFolder { dir }
            } else {
                Dialog::NewFile { dir }
            }
        };
        let name = match validate_name(&value) {
            Ok(n) => n.to_string(),
            Err(e) => {
                self.dialog = Some(back(dir));
                return self.fail(e, cx);
            }
        };
        let path = dir.join(&name);
        let result = if path.symlink_metadata().is_ok() {
            Err(format!("\u{201c}{name}\u{201d} already exists."))
        } else if folder {
            std::fs::create_dir(&path).map_err(|e| e.to_string())
        } else {
            std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&path)
                .map(|_| ())
                .map_err(|e| e.to_string())
        };
        match result {
            Ok(()) => {
                let noun = if folder { "folder" } else { "file" };
                self.record(
                    format!("New {noun} \"{name}\""),
                    Change::created(&path, folder),
                );
                self.close_prompt(window, cx);
                self.refresh_all(Some(&name), cx);
            }
            Err(e) => {
                self.dialog = Some(back(dir));
                self.fail(e, cx);
            }
        }
    }

    pub(super) fn render_dialog(&self, p: &Palette, cx: &mut Context<Self>) -> Option<AnyElement> {
        let dialog = self.dialog.as_ref()?;
        let restoring = matches!(dialog, Dialog::TrashClash { .. });
        let quitting = matches!(dialog, Dialog::Quit { .. });
        let button = |id: usize, label: SharedString, tone: Tone, choice: Choice| {
            let selector = match choice {
                Choice::Overwrite if restoring => "restore-replace".to_string(),
                Choice::KeepBoth if restoring => "restore-keep-both".to_string(),
                Choice::Skip if restoring => "restore-skip".to_string(),
                Choice::ReplaceIfNewer => "conflict-replace-if-newer".to_string(),
                Choice::Compare => "conflict-compare".to_string(),
                Choice::QuitNow => "quit-now".to_string(),
                Choice::Confirm if quitting => "quit-keep".to_string(),
                _ => format!("dialog-{label}"),
            };
            div()
                .id(("dialog-btn", id))
                .debug_selector(move || selector.clone())
                .role(Role::Button)
                .aria_label(label.clone())
                .flex()
                .items_center()
                .justify_center()
                .h(px(30.0))
                .px(px(16.0))
                .rounded(px(6.0))
                .text_size(px(13.0))
                .cursor_pointer()
                .when(tone != Tone::Plain, |d| {
                    let (c, text, hover, hover_text) = if tone == Tone::Danger {
                        (hex(DANGER), hex(0xffffff), hex(DANGER_HOVER), hex(0xffffff))
                    } else {
                        (p.accent, p.on_accent, p.accent_hover, p.on_accent_hover)
                    };
                    d.bg(c)
                        .text_color(text)
                        .font_weight(FontWeight::SEMIBOLD)
                        .shadow(vec![BoxShadow {
                            color: with_alpha(c, 0.35),
                            offset: point(px(0.0), px(2.0)),
                            blur_radius: px(8.0),
                            spread_radius: px(0.0),
                            inset: false,
                        }])
                        .hover(move |s| s.bg(hover).text_color(hover_text))
                })
                .when(tone == Tone::Plain, |d| {
                    d.bg(p.ink(0.08))
                        .border_1()
                        .border_color(p.ink(0.1))
                        .text_color(p.text_sidebar)
                        .hover(|s| s.bg(p.ink(0.14)).text_color(p.text_strong))
                })
                .child(label)
        };
        let title = dialog.title();
        let subtitle = dialog.subtitle();
        let buttons = dialog.buttons();
        let close_label = dialog.close_label();
        let found = match dialog {
            Dialog::Transfer {
                conflicts: Some(found),
                ..
            } => Some(found),
            _ => None,
        };
        Some(
            div()
                .id("dialog-overlay")
                .key_context(if dialog.has_input() {
                    "Dialog"
                } else {
                    "ConfirmDialog"
                })
                .focus_trap("dialog", &self.dialog_focus)
                .on_action(cx.listener(Self::cancel_prompt))
                .on_action(cx.listener(Self::confirm_prompt))
                .capture_key_down(cx.listener(|this, ev: &KeyDownEvent, _, cx| {
                    if !matches!(this.dialog, Some(Dialog::GoTo)) {
                        return;
                    }
                    match ev.keystroke.key.as_str() {
                        "up" => this.step_goto(-1, cx),
                        "down" => this.step_goto(1, cx),
                        _ => return,
                    }
                    cx.stop_propagation();
                }))
                .occlude()
                .absolute()
                .inset_0()
                .flex()
                .items_center()
                .justify_center()
                .bg(black_alpha(0.55))
                .on_click(cx.listener(|this, _, w, cx| this.close_prompt(w, cx)))
                .child(
                    div()
                        .id("dialog")
                        .debug_selector(|| "dialog-panel".to_string())
                        .role(Role::Dialog)
                        .aria_label(SharedString::from(title.clone()))
                        .on_click(|_, _, cx| cx.stop_propagation())
                        .w(px(if found.is_some() { 720.0 } else { 440.0 }))
                        .max_w(relative(0.95))
                        .max_h(relative(0.9))
                        .flex()
                        .flex_col()
                        .py(px(20.0))
                        .px(px(24.0))
                        .rounded(px(14.0))
                        .bg(p.card.opacity(0.97))
                        .border_1()
                        .border_color(p.ink(0.12))
                        .shadow(vec![BoxShadow {
                            color: black_alpha(0.75),
                            offset: point(px(0.0), px(28.0)),
                            blur_radius: px(70.0),
                            spread_radius: px(0.0),
                            inset: false,
                        }])
                        .child(
                            div()
                                .mb(px(4.0))
                                .text_size(px(15.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(p.text_strong)
                                .child(title),
                        )
                        .child(
                            div()
                                .id("dialog-body")
                                .flex()
                                .flex_col()
                                .flex_1()
                                .min_h_0()
                                .overflow_y_scroll()
                                .when(subtitle.is_empty(), |d| d.child(div().h(px(10.0))))
                                .when(!subtitle.is_empty(), |d| {
                                    d.child(
                                        div()
                                            .mb(px(14.0))
                                            .text_size(px(12.5))
                                            .line_height(px(17.5))
                                            .text_color(p.text_muted)
                                            .child(subtitle),
                                    )
                                })
                                .when_some(
                                    match dialog {
                                        Dialog::Info { rows, .. } => Some(rows.clone()),
                                        _ => None,
                                    },
                                    |d, rows| {
                                        d.child(
                                            div()
                                                .id("info-rows")
                                                .flex()
                                                .flex_col()
                                                .gap(px(6.0))
                                                .p(px(12.0))
                                                .rounded(px(8.0))
                                                .bg(p.ink(0.04))
                                                .border_1()
                                                .border_color(p.ink(0.08))
                                                .text_size(px(12.5))
                                                .children(rows.into_iter().map(|(k, v)| {
                                                    div()
                                                        .flex()
                                                        .gap(px(12.0))
                                                        .child(
                                                            div()
                                                                .w(px(90.0))
                                                                .flex_none()
                                                                .text_color(p.text_muted)
                                                                .child(k),
                                                        )
                                                        .child(
                                                            div()
                                                                .flex_1()
                                                                .min_w_0()
                                                                .text_color(p.text_strong)
                                                                .child(v),
                                                        )
                                                })),
                                        )
                                    },
                                )
                                .when_some(found, |d, found| d.child(clash_body(found, p)))
                                .when(dialog.has_input(), |d| {
                                    let input = Input::new(&self.dialog_input);
                                    d.child(input_box(
                                        match dialog.input_label() {
                                            Some(label) => input.aria_label(label),
                                            None => input,
                                        },
                                        p,
                                    ))
                                })
                                .when_some(
                                    match dialog {
                                        Dialog::Permissions(edit) => {
                                            Some(self.permission_fields(edit, p, cx))
                                        }
                                        _ => None,
                                    },
                                    |d, fields| d.child(fields),
                                )
                                .when(matches!(dialog, Dialog::Split { .. }), |d| {
                                    d.child(self.size_presets(p, cx))
                                })
                                .when_some(
                                    match dialog {
                                        Dialog::Pictures(form) => Some(form),
                                        _ => None,
                                    },
                                    |d, form| d.child(self.picture_fields(form, p, cx)),
                                )
                                .when_some(
                                    match dialog {
                                        Dialog::ZipPassword { cipher, .. } => Some(*cipher),
                                        _ => None,
                                    },
                                    |d, cipher| d.child(self.lock_fields(cipher, p, cx)),
                                )
                                .when_some(
                                    match dialog {
                                        Dialog::Compress {
                                            sources,
                                            dir,
                                            packing,
                                            focus,
                                        } => Some((
                                            *packing,
                                            focus.clone(),
                                            batch::archive_target_as(sources, dir, packing.format),
                                        )),
                                        _ => None,
                                    },
                                    |d, (packing, focus, target)| {
                                        let name = target
                                            .file_name()
                                            .map(|n| n.to_string_lossy().into_owned())
                                            .unwrap_or_default();
                                        d.child(self.pack_fields(packing, &focus, name, p, cx))
                                    },
                                )
                                .when_some(
                                    match dialog {
                                        Dialog::Seal { keys, .. } => Some(*keys),
                                        _ => None,
                                    },
                                    |d, keys| d.child(self.seal_fields(keys, p, cx)),
                                )
                                .children(self.goto.iter().enumerate().map(|(i, path)| {
                                    let on = self.goto_sel == Some(i);
                                    let name = path
                                        .file_name()
                                        .unwrap_or(path.as_os_str())
                                        .to_string_lossy()
                                        .into_owned();
                                    let parent = path.parent().map(|d| d.display().to_string());
                                    let selector = format!("goto-suggestion-{i}");
                                    div()
                                        .id(("goto-suggestion", i))
                                        .debug_selector(move || selector.clone())
                                        .role(Role::ListBoxOption)
                                        .aria_label(name.clone())
                                        .aria_selected(on)
                                        .flex()
                                        .items_center()
                                        .gap(px(8.0))
                                        .mt(px(2.0))
                                        .px(px(10.0))
                                        .h(px(28.0))
                                        .rounded(px(6.0))
                                        .text_size(px(13.0))
                                        .cursor_pointer()
                                        .text_color(if on { p.on_accent } else { p.text })
                                        .when(on, |d| d.bg(p.accent))
                                        .when(!on, |d| d.hover(|s| s.bg(p.ink(0.06))))
                                        .on_click(cx.listener(move |this, _, w, cx| {
                                            this.goto_sel = Some(i);
                                            this.choose(Choice::Confirm, w, cx);
                                        }))
                                        .child(div().flex_none().child(name))
                                        .child(
                                            div()
                                                .min_w_0()
                                                .truncate()
                                                .text_size(px(11.0))
                                                .text_color(if on {
                                                    p.on_accent
                                                } else {
                                                    p.text_muted
                                                })
                                                .children(parent),
                                        )
                                }))
                                .child(
                                    div()
                                        .id("dialog-error")
                                        .debug_selector(|| "dialog-error".to_string())
                                        .min_h(px(18.0))
                                        .max_h(px(108.0))
                                        .overflow_y_scroll()
                                        .mt(px(4.0))
                                        .text_size(px(12.0))
                                        .line_height(px(18.0))
                                        .text_color(p.tone(0xff6961))
                                        .children(self.dialog_error.clone().map(|error| {
                                            div()
                                                .debug_selector(|| "dialog-error-text".to_string())
                                                .child(error)
                                        })),
                                ),
                        )
                        .child(
                            div()
                                .flex_none()
                                .flex()
                                .flex_wrap()
                                .justify_end()
                                .gap(px(10.0))
                                .child(
                                    button(0, close_label.into(), Tone::Plain, Choice::Confirm)
                                        .on_click(
                                            cx.listener(|this, _, w, cx| this.close_prompt(w, cx)),
                                        ),
                                )
                                .children(buttons.into_iter().enumerate().map(
                                    |(i, (label, choice, tone))| {
                                        button(i + 1, label, tone, choice).on_click(cx.listener(
                                            move |this, _, w, cx| this.choose(choice, w, cx),
                                        ))
                                    },
                                )),
                        ),
                )
                .into_any_element(),
        )
    }
}

impl Workspace {
    fn pick_cipher(&mut self, cipher: Cipher, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.cipher_focus[cipher as usize], cx);
        self.choose(Choice::Lock(cipher), window, cx);
    }

    fn lock_fields(&self, cipher: Cipher, p: &Palette, cx: &mut Context<Self>) -> Div {
        let options = [("cipher-aes", "AES-256"), ("cipher-zipcrypto", "ZipCrypto")];
        let pick = |this: &mut Self, second: bool, w: &mut Window, cx: &mut Context<Self>| {
            let cipher = if second {
                Cipher::ZipCrypto
            } else {
                Cipher::Aes256
            };
            this.pick_cipher(cipher, w, cx)
        };
        div()
            .flex()
            .flex_col()
            .gap(px(10.0))
            .mt(px(10.0))
            .child(input_box(
                Input::new(&self.dialog_repeat).aria_label("Repeat password"),
                p,
            ))
            .child(self.pair_picker(
                ("zip-cipher", "Lock"),
                options,
                cipher == Cipher::ZipCrypto,
                pick,
                p,
                cx,
            ))
            .child(hint("cipher-hint", cipher_hint(cipher), p))
    }

    pub(super) fn pair_picker(
        &self,
        (group, name): (&'static str, &'static str),
        options: [(&'static str, &'static str); 2],
        second: bool,
        pick: fn(&mut Self, bool, &mut Window, &mut Context<Self>),
        p: &Palette,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let choice = |index: usize| {
            let (id, label) = options[index];
            let on = second == (index == 1);
            let focus = self.cipher_focus[index].clone().tab_stop(on);
            div()
                .id(id)
                .debug_selector(move || id.to_string())
                .role(Role::RadioButton)
                .aria_label(label)
                .aria_selected(on)
                .track_focus(&focus)
                .flex_1()
                .flex()
                .justify_center()
                .py(px(5.0))
                .rounded(px(6.0))
                .text_size(px(12.5))
                .cursor_pointer()
                .text_color(if on { p.on_accent } else { p.text })
                .when(on, |d| d.bg(p.accent))
                .when(!on, |d| d.hover(|s| s.bg(p.ink(0.08))))
                .on_click(cx.listener(move |this, _, w, cx| pick(this, index == 1, w, cx)))
                .child(label)
        };
        div()
            .id(group)
            .key_context("CipherGroup")
            .on_action(
                cx.listener(move |this, _: &PickCipherBefore, w, cx| pick(this, false, w, cx)),
            )
            .on_action(cx.listener(move |this, _: &PickCipherAfter, w, cx| pick(this, true, w, cx)))
            .role(Role::RadioGroup)
            .aria_label(name)
            .flex()
            .gap(px(4.0))
            .p(px(3.0))
            .rounded(px(8.0))
            .bg(p.ink(0.05))
            .child(choice(0))
            .child(choice(1))
    }
}

pub(super) fn hint(id: &'static str, text: &'static str, p: &Palette) -> Div {
    div()
        .debug_selector(move || id.to_string())
        .text_size(px(12.0))
        .line_height(px(17.0))
        .text_color(p.text_muted)
        .child(text)
}

pub(super) fn cipher_hint(cipher: Cipher) -> &'static str {
    match cipher {
        Cipher::Aes256 => {
            "Strong. Windows and macOS can't open it with their built-in tools, so use 7-Zip, Oryn or a similar app. File names stay visible without the password."
        }
        Cipher::ZipCrypto => "Weak: it opens almost anywhere, but it is easy to break.",
    }
}

pub(super) fn input_box(input: Input, p: &Palette) -> Div {
    div()
        .flex()
        .items_center()
        .h(px(34.0))
        .px(px(12.0))
        .rounded(px(8.0))
        .bg(p.ink(0.1))
        .border_1()
        .border_color(p.accent)
        .shadow(vec![BoxShadow {
            color: with_alpha(p.accent, 0.28),
            offset: point(px(0.0), px(0.0)),
            blur_radius: px(0.0),
            spread_radius: px(3.0),
            inset: false,
        }])
        .child(
            input
                .appearance(false)
                .text_size(px(13.0))
                .text_color(p.text_strong),
        )
}

pub(super) fn virtual_dir(path: &std::path::Path) -> bool {
    use oryn_core::vfs::{VfsRouter, VirtualFileSystem};
    if !oryn_core::vfs::is_virtual(path) {
        return false;
    }
    let (Some(parent), Some(name)) = (path.parent(), path.file_name()) else {
        return false;
    };
    let name = name.to_string_lossy();
    VfsRouter::new()
        .read_dir(&parent.to_string_lossy())
        .is_ok_and(|items| items.iter().any(|i| i.is_dir && i.base == name))
}

fn mark(selector: String, text: &'static str, p: &Palette) -> Div {
    div()
        .debug_selector(move || selector.clone())
        .px(px(6.0))
        .h(px(16.0))
        .flex()
        .items_center()
        .rounded(px(4.0))
        .text_size(px(10.5))
        .font_weight(FontWeight::SEMIBOLD)
        .bg(with_alpha(p.accent, 0.2))
        .text_color(p.accent_text)
        .child(text)
}

fn marks(prefix: &str, side: Side, clash: &Clash, p: &Palette) -> Div {
    let key = if side == Side::Existing {
        "existing"
    } else {
        "incoming"
    };
    div()
        .flex()
        .gap(px(4.0))
        .when(clash.newer == side, |d| {
            d.child(mark(format!("{prefix}-newer-{key}"), "Newer", p))
        })
        .when(clash.larger == side, |d| {
            d.child(mark(format!("{prefix}-larger-{key}"), "Larger", p))
        })
}

pub fn size_text(facts: &Facts) -> String {
    if facts.is_dir {
        "Folder".into()
    } else {
        fmt_size(Some(facts.size))
    }
}

pub fn date_text(facts: &Facts) -> String {
    facts
        .modified
        .map_or_else(|| "Unknown date".into(), time_text)
}

fn preview_box(prefix: &str, key: &str, preview: &Preview, p: &Palette) -> AnyElement {
    let selector = format!("{prefix}-preview-{key}");
    let frame = div()
        .debug_selector(move || selector.clone())
        .mt(px(8.0))
        .h(px(110.0))
        .w_full()
        .overflow_hidden()
        .rounded(px(6.0))
        .bg(black_alpha(0.25));
    match preview {
        Preview::Image(path) => frame
            .child(img(path.clone()).size_full().object_fit(ObjectFit::Contain))
            .into_any_element(),
        Preview::Text(text) => frame
            .p(px(8.0))
            .font_family(crate::theme::mono_font())
            .text_size(px(11.0))
            .line_height(px(14.0))
            .text_color(p.text)
            .whitespace_nowrap()
            .child(text.clone())
            .into_any_element(),
    }
}

fn clash_column(prefix: &str, side: Side, clash: &Clash, p: &Palette) -> Div {
    let (title, facts, key) = if side == Side::Existing {
        ("Existing", &clash.existing, "existing")
    } else {
        ("Incoming", &clash.incoming, "incoming")
    };
    let size_selector = format!("{prefix}-size-{key}");
    let date_selector = format!("{prefix}-date-{key}");
    div()
        .debug_selector({
            let selector = format!("{prefix}-{key}");
            move || selector.clone()
        })
        .flex_1()
        .min_w_0()
        .p(px(12.0))
        .rounded(px(8.0))
        .bg(p.ink(0.04))
        .border_1()
        .border_color(p.ink(0.08))
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .child(
                    div()
                        .text_size(px(11.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(p.text_muted)
                        .child(title),
                )
                .child(marks(prefix, side, clash, p)),
        )
        .child(
            div()
                .debug_selector(move || size_selector.clone())
                .mt(px(6.0))
                .text_size(px(13.0))
                .text_color(p.text_strong)
                .child(size_text(facts)),
        )
        .child(
            div()
                .debug_selector(move || date_selector.clone())
                .text_size(px(12.0))
                .text_color(p.text_muted)
                .child(date_text(facts)),
        )
        .when_some(facts.preview.as_ref(), |d, preview| {
            d.child(preview_box(prefix, key, preview, p))
        })
}

fn clash_row(index: usize, clash: &Clash, p: &Palette) -> Div {
    let prefix = format!("conflict-{index}");
    let side = |side: Side, facts: &Facts| {
        div()
            .flex_1()
            .min_w_0()
            .flex()
            .items_center()
            .gap(px(6.0))
            .child(div().text_color(p.text).child(format!(
                "{} \u{b7} {}",
                size_text(facts),
                date_text(facts)
            )))
            .child(marks(&prefix, side, clash, p))
    };
    div()
        .debug_selector({
            let selector = prefix.clone();
            move || selector.clone()
        })
        .flex()
        .items_center()
        .gap(px(12.0))
        .py(px(5.0))
        .text_size(px(12.0))
        .child(
            div()
                .w(px(150.0))
                .flex_none()
                .overflow_hidden()
                .text_color(p.text_strong)
                .child(clash.name.clone()),
        )
        .child(side(Side::Existing, &clash.existing))
        .child(side(Side::Incoming, &clash.incoming))
}

fn clash_body(found: &Conflicts, p: &Palette) -> AnyElement {
    if let [only] = found.clashes.as_slice() {
        return div()
            .flex()
            .flex_col()
            .gap(px(10.0))
            .child(
                div()
                    .flex()
                    .gap(px(12.0))
                    .child(clash_column("conflict", Side::Existing, only, p))
                    .child(clash_column("conflict", Side::Incoming, only, p)),
            )
            .when_some(found.diff.as_ref(), |d, lines| {
                d.child(
                    div()
                        .h(px(220.0))
                        .rounded(px(8.0))
                        .bg(black_alpha(0.25))
                        .child(crate::tools::git::diff_view(lines, "conflict-diff", p)),
                )
            })
            .into_any_element();
    }
    let hidden = found.clashes.len().saturating_sub(CLASH_ROWS);
    div()
        .flex()
        .flex_col()
        .p(px(12.0))
        .rounded(px(8.0))
        .bg(p.ink(0.04))
        .border_1()
        .border_color(p.ink(0.08))
        .child(
            div()
                .flex()
                .gap(px(12.0))
                .pb(px(4.0))
                .text_size(px(11.0))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(p.text_muted)
                .child(div().w(px(150.0)).flex_none().child("Name"))
                .child(div().flex_1().child("Existing"))
                .child(div().flex_1().child("Incoming")),
        )
        .children(
            found
                .clashes
                .iter()
                .take(CLASH_ROWS)
                .enumerate()
                .map(|(i, c)| clash_row(i, c, p)),
        )
        .when(hidden > 0, |d| {
            d.child(
                div()
                    .debug_selector(|| "conflict-more".to_string())
                    .pt(px(6.0))
                    .text_size(px(12.0))
                    .text_color(p.text_muted)
                    .child(format!("and {hidden} more")),
            )
        })
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::{Facts, date_text, size_text, time_text};
    use std::time::{Duration, UNIX_EPOCH};

    fn facts(size: u64, is_dir: bool, secs: Option<u64>) -> Facts {
        Facts {
            size,
            modified: secs.map(|s| UNIX_EPOCH + Duration::from_secs(s)),
            is_dir,
            preview: None,
        }
    }

    #[test]
    fn a_clash_side_reads_as_a_size_and_a_date() {
        assert_eq!(size_text(&facts(2048, false, None)), "2 kB");
        assert_eq!(size_text(&facts(0, true, None)), "Folder");
        assert_eq!(date_text(&facts(1, false, None)), "Unknown date");
        assert_eq!(
            date_text(&facts(1, false, Some(2_000_000))),
            time_text(UNIX_EPOCH + Duration::from_secs(2_000_000))
        );
    }
}
