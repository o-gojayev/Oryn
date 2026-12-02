use gpui_kit::*;
use std::path::Path;

use super::Workspace;
use crate::actions::ToggleSyncBrowsing;

const NEEDS_TWO: &str = "Sync browsing needs two panes, both on local folders or both on servers.";
const LEFT_ROOT: &str = "Sync browsing is off: this folder is outside the linked folders.";
const NO_MATCH: &str = "No matching folder here";

impl Workspace {
    pub(super) fn toggle_sync(
        &mut self,
        _: &ToggleSyncBrowsing,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.sync.is_some() {
            self.stop_sync(cx);
            return;
        }
        let both_remote =
            |this: &Self| this.pane(0).read(cx).in_remote() == this.pane(1).read(cx).in_remote();
        if !self.dual || !both_remote(self) {
            self.active_pane()
                .update(cx, |p, cx| p.report(NEEDS_TWO.into(), cx));
            return;
        }
        self.sync = Some([0, 1].map(|s| self.pane(s).read(cx).path.clone()));
        self.mark_sync(cx);
    }

    pub(super) fn stop_sync(&mut self, cx: &mut Context<Self>) {
        self.sync = None;
        self.mirrored = None;
        self.mark_sync(cx);
    }

    fn mark_sync(&mut self, cx: &mut Context<Self>) {
        let on = self.sync.is_some();
        for (side, tabs) in self.tabs.clone().into_iter().enumerate() {
            for pane in tabs {
                pane.update(cx, |p, _| p.sync_side = on.then_some(side));
            }
        }
        cx.notify();
    }

    pub(super) fn mirror(&mut self, side: usize, opened: &Path, cx: &mut Context<Self>) {
        let Some(roots) = self.sync.clone() else {
            return;
        };
        let rel = opened.strip_prefix(&roots[side]).ok().filter(|rel| {
            rel.components()
                .all(|c| matches!(c, std::path::Component::Normal(_)))
        });
        let Some(rel) = rel else {
            self.stop_sync(cx);
            for s in 0..2 {
                self.pane(s)
                    .update(cx, |p, cx| p.report(LEFT_ROOT.into(), cx));
            }
            return;
        };
        let other = self.pane(1 - side).clone();
        let target = if rel.as_os_str().is_empty() {
            roots[1 - side].clone()
        } else {
            roots[1 - side].join(rel)
        };
        if other.read(cx).destination() == target {
            return;
        }
        let exists = oryn_core::vfs::is_virtual(&target)
            || std::fs::metadata(&target).is_ok_and(|m| m.is_dir());
        if !exists {
            for pane in [other, self.pane(side).clone()] {
                pane.update(cx, |p, cx| p.report(NO_MATCH.into(), cx));
            }
            return;
        }
        self.mirrored = Some((1 - side, target.clone()));
        other.update(cx, |p, cx| p.navigate(target, cx));
    }
}
