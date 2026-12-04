use std::path::{Path, PathBuf};

use oryn_core::recent::{Reason, RecentKind, now_ms};
use oryn_core::stats::{list_volumes, volume_label};
use oryn_core::tools::launch::Os;
use oryn_core::tools::tags::Tags;
use oryn_core::undo::Change;

use super::Workspace;
use crate::tools::home::{Drive, HomeData};

impl Workspace {
    pub(super) fn home_data(&self) -> HomeData {
        let listed;
        let volumes = if self.volumes.is_empty() {
            listed = list_volumes();
            &listed
        } else {
            &self.volumes
        };
        let os = Os::current();
        HomeData {
            files: self.recent.files(),
            folders: self.recent.folders(),
            favorites: self.favorites.paths.clone(),
            drives: volumes
                .iter()
                .map(|v| Drive {
                    label: volume_label(v, os),
                    mount: v.mount.clone(),
                    total: v.total,
                    free: v.free,
                })
                .collect(),
        }
    }

    pub(super) fn remember_path(&mut self, path: &Path, kind: RecentKind, reason: Reason) {
        self.recent.push(path, kind, reason, now_ms());
        self.recent.save();
    }

    pub(super) fn tags_follow(&self, pairs: &[(PathBuf, PathBuf)]) {
        if pairs.is_empty() {
            return;
        }
        let mut tags = Tags::load();
        let before = tags.clone();
        tags.moved(pairs);
        if tags != before {
            tags.save();
        }
    }

    pub(super) fn record_changes(&mut self, label: String, changes: Vec<Change>) {
        self.tags_follow(
            &changes
                .iter()
                .flat_map(Change::moved_pairs)
                .collect::<Vec<_>>(),
        );
        let at = now_ms();
        for change in &changes {
            self.recent.note_change(change, at);
        }
        self.recent.save();
        match &mut self.history {
            Some(held) => held.push((label, changes)),
            None => self.journal.record(label, changes),
        }
    }

    pub(super) fn visit_folder(&mut self, path: &Path) {
        self.frecency.visit(path, now_ms());
        self.frecency.save();
    }

    pub(super) fn clear_recent(&mut self) {
        self.recent.clear();
        self.recent.save();
    }
}
