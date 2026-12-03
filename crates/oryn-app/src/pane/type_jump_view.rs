use super::*;

impl FilePane {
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
