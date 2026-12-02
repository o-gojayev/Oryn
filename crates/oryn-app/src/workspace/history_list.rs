use std::path::PathBuf;
use std::time::Duration;

use gpui_kit::*;

use super::Workspace;
use crate::actions::*;
use oryn_core::services::remote::mount;

const HOLD: Duration = Duration::from_millis(500);

#[derive(Clone)]
pub(super) struct HistoryRow {
    pub path: PathBuf,
    pub missing: bool,
}

impl HistoryRow {
    pub fn name(&self) -> String {
        self.path
            .file_name()
            .unwrap_or(self.path.as_os_str())
            .to_string_lossy()
            .into_owned()
    }

    pub fn parent(&self) -> String {
        self.path
            .parent()
            .map(|d| d.display().to_string())
            .unwrap_or_default()
    }
}

#[derive(Clone)]
pub(super) struct HistoryList {
    pub back: bool,
    pub rows: Vec<HistoryRow>,
}

impl Workspace {
    pub(super) fn history_list(&self, back: bool, cx: &App) -> HistoryList {
        let pane = self.active_pane().read(cx);
        let paths = if back {
            pane.back_list()
        } else {
            pane.forward_list()
        };
        let rows = paths
            .into_iter()
            .map(|path| HistoryRow {
                missing: mount::parse(&path).is_none() && !path.is_dir(),
                path,
            })
            .collect();
        HistoryList { back, rows }
    }

    pub(super) fn go_history(
        &mut self,
        back: bool,
        steps: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.with_pane(window, cx, |p, cx| {
            if back {
                p.go_back_steps(steps, cx)
            } else {
                p.go_forward_steps(steps, cx)
            }
        });
    }

    pub(super) fn history_button(
        &self,
        button: Stateful<Div>,
        back: bool,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        button
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |this, e: &MouseDownEvent, w, cx| {
                    this.open_history_menu(back, e.position, w, cx)
                }),
            )
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, e: &MouseDownEvent, w, cx| {
                    this.hold_history(back, e.position, w, cx)
                }),
            )
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _, _, _| this.hold = None),
            )
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|this, _, _, _| this.hold = None),
            )
    }

    pub(super) fn hold_history(
        &mut self,
        back: bool,
        position: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.hold = Some(cx.spawn_in(window, async move |this, cx| {
            cx.background_executor().timer(HOLD).await;
            let _ = this.update_in(cx, |ws, window, cx| {
                ws.open_history_menu(back, position, window, cx)
            });
        }));
    }

    pub(super) fn go_back_to(&mut self, _: &GoBackTo, window: &mut Window, cx: &mut Context<Self>) {
        self.open_history_picker(true, window, cx);
    }

    pub(super) fn go_forward_to(
        &mut self,
        _: &GoForwardTo,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_history_picker(false, window, cx);
    }
}
