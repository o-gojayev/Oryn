use gpui_kit::*;

use crate::scale::px;

use super::Workspace;
use super::dialog::Unlocked;
use super::seal::Unsealed;
use crate::actions::*;
use crate::quick_view::{QuickEvent, QuickView};
use crate::theme::black_alpha;
use oryn_core::services::zip_lock::Locked;

impl Workspace {
    pub(super) fn quick_look(
        &mut self,
        _: &QuickLook,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.quick.is_some() {
            return self.close_quick(window, cx);
        }
        let Some(path) = self.active_pane().read(cx).cursor_file() else {
            self.active_pane().clone().update(cx, |p, cx| {
                p.report("Put the cursor on a file to preview it.".into(), cx)
            });
            return;
        };
        self.preview(path, window, cx);
    }

    pub(super) fn preview(
        &mut self,
        source: std::path::PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.quick_ticket += 1;
        if oryn_core::services::age_lock::is_sealed(&source) && !oryn_core::vfs::is_virtual(&source)
        {
            let dir = source.parent().unwrap_or(&source).to_path_buf();
            return self.ask_key(
                vec![source],
                dir,
                Unsealed::Preview(self.quick_ticket),
                window,
                cx,
            );
        }
        let path = match crate::pane::materialize(&source) {
            Ok(path) => path,
            Err(err) => {
                if let Ok(locked) = err.downcast::<Locked>() {
                    self.ask_password(locked, Unlocked::Preview(source), window, cx);
                }
                return;
            }
        };
        self.show_quick(path, window, cx);
    }

    pub(super) fn show_quick(
        &mut self,
        path: std::path::PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some((view, _)) = &self.quick {
            let focus = view.update(cx, |v, cx| {
                v.offer(path, cx);
                cx.notify();
                v.focus.clone()
            });
            return window.focus(&focus, cx);
        }
        let view = cx.new(|cx| QuickView::new(path, cx));
        let sub = cx.subscribe_in(&view, window, |this, _, ev: &QuickEvent, w, cx| match ev {
            QuickEvent::Close => this.close_quick(w, cx),
            QuickEvent::Step(d) => {
                let d = *d;
                let next = this
                    .active_pane()
                    .clone()
                    .update(cx, |p, cx| p.step_file(d, cx));
                if let Some(path) = next {
                    this.preview(path, w, cx);
                }
            }
        });
        let focus = view.read(cx).focus.clone();
        window.focus(&focus, cx);
        self.quick = Some((view, sub));
        cx.notify();
    }

    fn close_quick(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.quick = None;
        self.quick_ticket += 1;
        self.focus_pane(self.active, window, cx);
    }

    pub(super) fn render_quick(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let (view, _) = self.quick.as_ref()?;
        Some(
            div()
                .id("quick-overlay")
                .occlude()
                .absolute()
                .inset_0()
                .flex()
                .items_center()
                .justify_center()
                .p(px(40.0))
                .bg(black_alpha(0.5))
                .on_click(cx.listener(|this, _, _, cx| {
                    if let Some((view, _)) = &this.quick {
                        view.update(cx, |v, cx| v.request(QuickEvent::Close, cx));
                    }
                }))
                .child(
                    div()
                        .id("quick-frame")
                        .on_click(|_, _, cx| cx.stop_propagation())
                        .size_full()
                        .max_w(px(1100.0))
                        .max_h(px(820.0))
                        .child(view.clone()),
                )
                .into_any_element(),
        )
    }
}

#[cfg(test)]
mod tests {
    use gpui_kit::{
        AppContext, InputEvent, Modifiers, MouseButton, MouseDownEvent, MouseUpEvent, Point,
        TestAppContext, px,
    };

    use crate::ui_tests::{dirs, frame, open, overlays, send, serial};

    #[gpui_kit::test]
    fn a_backdrop_click_after_the_quick_view_closed_changes_nothing(cx: &mut TestAppContext) {
        let _serial = serial();
        let (_tmp, a, b) = dirs();
        let (window, ws) = open(cx, &a, &b);
        send(cx, window, crate::actions::MoveDown);
        send(cx, window, crate::actions::QuickLook);
        frame(cx, window);
        let at = Point::new(px(5.0), px(5.0));
        cx.update_window(window, |_, w, cx| {
            ws.update(cx, |ws, cx| ws.close_quick(w, cx));
            let down = MouseDownEvent {
                position: at,
                modifiers: Modifiers::none(),
                button: MouseButton::Left,
                click_count: 1,
                first_mouse: false,
            };
            let up = MouseUpEvent {
                position: at,
                modifiers: Modifiers::none(),
                button: MouseButton::Left,
                click_count: 1,
            };
            w.dispatch_event(down.to_platform_input(), cx);
            w.dispatch_event(up.to_platform_input(), cx);
        })
        .unwrap();
        cx.run_until_parked();
        assert!(overlays(cx, &ws).is_empty());
    }
}
