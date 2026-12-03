use gpui_kit::*;

use super::Workspace;
use crate::actions::*;
use crate::pane::FilePane;
use oryn_core::pinned_tabs::{PinnedTabs, nearest_existing};

impl Workspace {
    pub(super) fn pinned_count(&self, side: usize, cx: &App) -> usize {
        self.tabs[side]
            .iter()
            .take_while(|t| t.read(cx).pinned.is_some())
            .count()
    }

    pub(super) fn is_pinned(&self, side: usize, ix: usize, cx: &App) -> bool {
        self.tabs[side][ix].read(cx).pinned.is_some()
    }

    fn move_tab(&mut self, side: usize, from: usize, to: usize) {
        let current = self.tabs[side][self.tab_ix[side]].clone();
        let tab = self.tabs[side].remove(from);
        self.tabs[side].insert(to, tab);
        self.tab_ix[side] = self.tabs[side]
            .iter()
            .position(|t| *t == current)
            .unwrap_or(0);
    }

    fn save_pinned(&self, cx: &App) {
        let mut saved = PinnedTabs::default();
        for (side, tabs) in self.tabs.iter().enumerate() {
            *saved.side_mut(side) = tabs
                .iter()
                .filter_map(|t| t.read(cx).pinned.clone())
                .collect();
        }
        saved.save();
    }

    pub(super) fn pin_tab(&mut self, _: &PinTab, window: &mut Window, cx: &mut Context<Self>) {
        let side = self.active;
        let ix = self.tab_ix[side];
        if self.is_pinned(side, ix, cx) {
            return;
        }
        let home = self.tabs[side][ix].read(cx).destination().to_path_buf();
        if !FilePane::pinnable(&home) {
            self.notify_active("Only folders on this computer can be pinned.".into(), cx);
            return;
        }
        let to = self.pinned_count(side, cx);
        self.tabs[side][ix].update(cx, |p, _| p.pinned = Some(home));
        self.move_tab(side, ix, to);
        self.save_pinned(cx);
        self.focus_pane(side, window, cx);
    }

    pub(super) fn unpin_tab(&mut self, _: &UnpinTab, window: &mut Window, cx: &mut Context<Self>) {
        let side = self.active;
        let ix = self.tab_ix[side];
        if !self.is_pinned(side, ix, cx) {
            return;
        }
        let to = self.pinned_count(side, cx).saturating_sub(1);
        self.tabs[side][ix].update(cx, |p, _| p.pinned = None);
        self.move_tab(side, ix, to);
        self.save_pinned(cx);
        self.focus_pane(side, window, cx);
    }

    pub(super) fn back_to_pinned_folder(
        &mut self,
        _: &BackToPinnedFolder,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let pane = self.active_pane().clone();
        let home = pane.read(cx).pinned.clone();
        match home {
            Some(home) if home != pane.read(cx).destination() => {
                pane.update(cx, |p, cx| p.navigate(home, cx));
            }
            Some(_) => {}
            None => self.notify_active("This tab is not pinned.".into(), cx),
        }
        self.focus_pane(self.active, window, cx);
    }

    pub(super) fn close_other_tabs(
        &mut self,
        _: &CloseOtherTabs,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let side = self.active;
        let keep = self.tab_ix[side];
        for ix in (0..self.tabs[side].len()).rev() {
            if ix != keep && !self.is_pinned(side, ix, cx) {
                self.close_tab_at(side, ix, window, cx);
            }
        }
    }

    pub(super) fn close_tabs_to_the_right(
        &mut self,
        _: &CloseTabsToTheRight,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let side = self.active;
        for ix in ((self.tab_ix[side] + 1)..self.tabs[side].len()).rev() {
            if !self.is_pinned(side, ix, cx) {
                self.close_tab_at(side, ix, window, cx);
            }
        }
    }

    pub(super) fn restore_pinned(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let saved = PinnedTabs::load();
        let mut moved_any = false;
        for side in 0..2 {
            let mut notes = Vec::new();
            let mut restored = Vec::new();
            for home in saved.side(side) {
                let (path, moved) = nearest_existing(home);
                if moved {
                    notes.push(format!(
                        "\u{201c}{}\u{201d} is gone, opened \u{201c}{}\u{201d}.",
                        home.display(),
                        path.display()
                    ));
                }
                let pane = self.build_tab(side, path.clone(), window, cx);
                pane.update(cx, |p, _| p.pinned = Some(path));
                restored.push(pane);
            }
            self.tab_ix[side] = restored.len();
            self.tabs[side].splice(0..0, restored);
            if !notes.is_empty() {
                moved_any = true;
                self.pane(side)
                    .clone()
                    .update(cx, |p, _| p.report_after_load(notes.join(" ")));
            }
        }
        if moved_any {
            self.save_pinned(cx);
        }
    }
}
