use std::path::PathBuf;
use std::rc::Rc;

use gpui_kit::*;
use oryn_core::drag_out::Outcome;

use super::Workspace;
use crate::pane::{DragItem, OutgoingDrag};

pub(crate) type SystemDrag = Rc<dyn Fn(&[PathBuf]) -> Outcome>;

const NOT_HANDED_OUT: &str = "Can't hand these files to another program.";

pub(super) fn system_drag() -> Option<SystemDrag> {
    oryn_core::drag_out::launcher().map(|start| Rc::new(start) as SystemDrag)
}

impl Workspace {
    pub(super) fn drag_left_window(
        &mut self,
        ev: &DragMoveEvent<DragItem>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(start) = self.drag_out.clone() else {
            return;
        };
        let viewport = Bounds::new(Point::default(), window.viewport_size());
        if ev.event.pressed_button != Some(MouseButton::Left)
            || viewport.contains(&ev.event.position)
        {
            return;
        }
        let files = oryn_core::drag_out::offerable(&ev.drag(cx).paths());
        if files.is_empty() {
            return;
        }
        cx.stop_active_drag(window);
        cx.set_global(OutgoingDrag(files.clone()));
        cx.spawn(async move |this, cx| {
            let outcome = start(&files);
            this.update(cx, |this, cx| {
                cx.remove_global::<OutgoingDrag>();
                match outcome {
                    Outcome::Dropped => this.end_spring(cx),
                    Outcome::Cancelled => this.cancel_spring(cx),
                    Outcome::Refused => {
                        this.cancel_spring(cx);
                        this.report(NOT_HANDED_OUT.into(), cx);
                    }
                }
            })
            .ok();
        })
        .detach();
    }
}
