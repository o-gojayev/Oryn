use std::path::PathBuf;
use std::rc::Rc;

use gpui_kit::*;

use super::Workspace;
use crate::pane::{DragItem, OutgoingDrag};

pub(crate) type SystemDrag = Rc<dyn Fn(&[PathBuf]) -> bool>;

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
        self.end_spring(cx);
        cx.set_global(OutgoingDrag(files.clone()));
        cx.spawn(async move |this, cx| {
            let started = start(&files);
            this.update(cx, |this, cx| {
                cx.remove_global::<OutgoingDrag>();
                if !started {
                    this.report(NOT_HANDED_OUT.into(), cx);
                }
            })
            .ok();
        })
        .detach();
    }
}
