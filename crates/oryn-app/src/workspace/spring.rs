use gpui_kit::*;

use super::Workspace;
use oryn_core::spring::Delay;

impl Workspace {
    fn each_pane(&self) -> Vec<Entity<crate::pane::FilePane>> {
        self.tabs.iter().flatten().cloned().collect()
    }

    pub(super) fn spring_crumb(
        &mut self,
        dir: &std::path::Path,
        inside: bool,
        cx: &mut Context<Self>,
    ) {
        let pane = self.active_pane().clone();
        pane.update(cx, |p, cx| p.spring_move(dir, inside, cx));
    }

    pub(super) fn end_spring(&mut self, cx: &mut Context<Self>) {
        for pane in self.each_pane() {
            pane.update(cx, |p, cx| p.spring_end(cx));
        }
    }

    pub(super) fn cancel_drags_on_escape(cx: &mut Context<Self>) {
        let ws = cx.weak_entity();
        cx.intercept_keystrokes(move |ev, window, cx| {
            if ev.keystroke.key == "escape" && cx.has_active_drag() {
                ws.update(cx, |this, cx| this.cancel_drag(window, cx)).ok();
                cx.stop_propagation();
            }
        })
        .detach();
    }

    pub(super) fn cancel_spring(&mut self, cx: &mut Context<Self>) {
        for pane in self.each_pane() {
            pane.update(cx, |p, cx| p.spring_cancel(cx));
        }
    }

    fn cancel_drag(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.cancel_spring(cx);
        cx.stop_active_drag(window);
    }

    pub(super) fn set_spring(&mut self, on: bool, delay: Delay, cx: &mut Context<Self>) {
        self.settings.spring_loading = on;
        self.settings.spring_delay = delay;
        for pane in self.each_pane() {
            pane.update(cx, |p, cx| p.set_spring(on, delay, cx));
        }
        self.persist(cx);
        cx.notify();
    }
}
