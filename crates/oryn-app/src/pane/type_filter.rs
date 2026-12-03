use super::*;

impl FilePane {
    pub fn toggle_type(&mut self, kind: FileType, cx: &mut Context<Self>) {
        match self.types.iter().position(|t| *t == kind) {
            Some(ix) => {
                self.types.remove(ix);
            }
            None => self.types.push(kind),
        }
        self.apply_filter(None, cx);
        cx.notify();
    }

    pub fn clear_types(&mut self, cx: &mut Context<Self>) {
        self.types.clear();
        self.apply_filter(None, cx);
        cx.notify();
    }

    pub fn set_type_chips(&mut self, on: bool, cx: &mut Context<Self>) {
        self.type_chips = on;
        cx.notify();
    }

    pub fn picked_types(&self) -> &[FileType] {
        &self.types
    }

    pub fn type_filter_total(&self) -> Option<usize> {
        (!self.types.is_empty()).then(|| self.all_rows.iter().filter(|r| !r.is_parent).count())
    }

    fn type_chip(
        &self,
        id: &'static str,
        label: &'static str,
        on: bool,
        p: &Palette,
        cx: &mut Context<Self>,
        toggle: impl Fn(&mut Self, &mut Context<Self>) + 'static,
    ) -> Stateful<Div> {
        div()
            .id(id)
            .debug_selector(move || id.into())
            .role(Role::Button)
            .aria_label(label)
            .aria_toggled(if on { Toggled::True } else { Toggled::False })
            .px(px(9.0))
            .py(px(2.0))
            .rounded(px(10.0))
            .text_size(px(11.0))
            .cursor_pointer()
            .border_1()
            .border_color(if on { p.accent } else { p.divider })
            .text_color(if on { p.on_accent } else { p.text_muted })
            .when(on, |d| d.bg(p.accent))
            .when(!on, |d| d.hover(|s| s.bg(p.ink(0.08))))
            .on_click(cx.listener(move |this, _, window, cx| {
                toggle(this, cx);
                window.focus(&this.focus, cx);
            }))
            .child(label)
    }

    pub(super) fn render_type_chips(
        &self,
        p: &Palette,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let mut chips = vec![self.type_chip(
            "chip-all",
            "All",
            self.types.is_empty(),
            p,
            cx,
            |this, cx| this.clear_types(cx),
        )];
        for kind in FileType::ALL {
            chips.push(self.type_chip(
                chip_id(kind),
                kind.label(),
                self.types.contains(&kind),
                p,
                cx,
                move |this, cx| this.toggle_type(kind, cx),
            ));
        }
        div()
            .flex()
            .flex_none()
            .items_center()
            .gap(px(6.0))
            .h(px(30.0))
            .px(px(16.0))
            .border_b_1()
            .border_color(p.divider)
            .children(chips)
    }

    pub(super) fn clear_type(&mut self, cx: &mut Context<Self>) {
        self.typing.buf.clear();
        self.typing.miss = false;
        self.typing.clear = None;
        cx.notify();
    }

    pub(super) fn type_char(&mut self, c: char, cx: &mut Context<Self>) {
        let now = cx
            .background_executor()
            .now()
            .duration_since(self.typing.epoch)
            .as_millis() as u64;
        let typed = self.typing.buf.push(c, now);
        let columns = self.view == ViewMode::Columns;
        let (list, current) = match self.column.list.get(self.column.ix).filter(|_| columns) {
            Some(col) => (&col.rows, col.cursor),
            None => (&self.rows, Some(self.cursor)),
        };
        let rows: Vec<usize> = (0..list.len()).filter(|&ix| !list[ix].is_parent).collect();
        let names: Vec<&str> = rows.iter().map(|&ix| list[ix].name.as_ref()).collect();
        let at = rows.iter().position(|&ix| Some(ix) == current).unwrap_or(0);
        let hit = type_jump::jump(&names, &typed, at).map(|k| rows[k]);
        self.typing.miss = hit.is_none();
        if let Some(ix) = hit {
            if columns {
                self.col_select(self.column.ix, ix, cx);
            } else {
                self.set_cursor(ix, cx);
            }
            self.reset_anchor();
        }
        self.typing.clear = Some(cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(type_jump::RESET_MS))
                .await;
            this.update(cx, |pane, cx| pane.clear_type(cx)).ok();
        }));
        cx.notify();
    }

    pub(super) fn render_type_badge(&self, p: &Palette) -> impl IntoElement {
        let miss = self.typing.miss;
        div()
            .absolute()
            .bottom(px(10.0))
            .left(px(14.0))
            .debug_selector(move || {
                (if miss {
                    "type-jump-miss"
                } else {
                    "type-jump-badge"
                })
                .into()
            })
            .px(px(9.0))
            .py(px(3.0))
            .rounded(px(8.0))
            .bg(p.control)
            .border_1()
            .border_color(if miss {
                hex(0xff453a)
            } else {
                p.control_border
            })
            .text_size(px(12.0))
            .text_color(if miss {
                p.tone(0xff453a)
            } else {
                p.text_strong
            })
            .child(SharedString::from(self.typing.buf.text().to_string()))
    }
}
