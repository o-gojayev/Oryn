use super::*;

pub(super) fn with_row_events(
    view: &FilePane,
    ix: usize,
    row: &Row,
    p: &Palette,
    d: Stateful<Div>,
    cx: &mut Context<FilePane>,
) -> Stateful<Div> {
    d.on_click(cx.listener(move |this, ev: &ClickEvent, window, cx| {
        window.focus(&this.focus, cx);
        this.click_row(ix, ev.modifiers(), cx);
        if ev.click_count() >= 2 {
            this.open_at(ix, cx);
        }
    }))
    .on_aux_click(cx.listener(move |this, ev: &ClickEvent, _, cx| {
        if ev.is_middle_click() {
            this.open_in_tab(ix, cx);
        }
    }))
    .on_mouse_down(
        MouseButton::Right,
        cx.listener(move |this, ev: &MouseDownEvent, window, cx| {
            cx.stop_propagation();
            this.context_row(ix, ev.position, window, cx);
        }),
    )
    .when(!row.is_parent, |d| {
        d.on_drag(
            view.drag_item(view.path.clone(), row),
            FilePane::drag_preview,
        )
        .external_drag_payload(|item: &DragItem, _, _| item.offered())
    })
    .when(row.is_dir && !row.is_parent, |d| {
        let dir = view.path.join(row.name.as_ref());
        let armed = view.spring_target() == Some(dir.as_path());
        let watch = dir.clone();
        let into = dir.clone();
        let d = file_drop_target(d, into, cx, |pane, paths, dir, _, cx| {
            pane.emit_drop(paths, dir, cx)
        });
        d.drag_over::<DragItem>(|s, _, _, cx| {
            let p = palette(cx);
            s.bg(with_alpha(p.accent, 0.35))
        })
        .on_drag_move::<DragItem>(
            cx.listener(move |this, ev: &DragMoveEvent<DragItem>, _, cx| {
                let inside = ev.bounds.contains(&ev.event.position);
                this.spring_move(&watch, inside, cx);
            }),
        )
        .on_drop(cx.listener(move |this, item: &DragItem, _, cx| {
            cx.stop_propagation();
            this.drop_into(dir.clone(), item, cx);
        }))
        .when(armed, |d| d.child(spring_pulse(&row.name, p.accent)))
    })
}
