use super::*;

impl FilePane {
    pub(super) fn reset_columns(&mut self, cx: &mut Context<Self>) {
        self.column.task = None;
        self.stop_restore();
        if self.view != ViewMode::Columns {
            self.column.list.clear();
            self.column.ix = 0;
            return;
        }
        let same_root = self
            .column
            .list
            .first()
            .is_some_and(|c| c.path == self.path);
        let chain: Vec<SharedString> = if same_root {
            self.column
                .list
                .iter()
                .map_while(|c| c.selected().map(|r| r.name.clone()))
                .collect()
        } else {
            self.rows
                .get(self.cursor)
                .filter(|r| !r.is_parent)
                .map(|r| vec![r.name.clone()])
                .unwrap_or_default()
        };
        let keep_ix = if same_root { self.column.ix } else { 0 };
        self.column.kept = std::mem::take(&mut self.column.list)
            .into_iter()
            .filter(|_| same_root)
            .map(|c| (c.path, c.selection))
            .collect();
        let root: Vec<Row> = self.rows.iter().filter(|r| !r.is_parent).cloned().collect();
        self.column.list = vec![Column::new(self.path.clone(), root)];
        self.column.chain = chain.into();
        self.column.restore = Some(keep_ix);
        self.continue_columns(cx);
    }

    pub(super) fn stop_restore(&mut self) {
        self.column.restore = None;
        self.column.chain.clear();
        self.column.kept.clear();
    }

    fn continue_columns(&mut self, cx: &mut Context<Self>) {
        if self.column.restore.is_none() {
            return;
        }
        let ci = self.column.list.len() - 1;
        let found = self.column.chain.pop_front().and_then(|name| {
            self.column.list[ci]
                .rows
                .iter()
                .position(|r| r.name == name)
        });
        if let Some(ix) = found {
            let col = &mut self.column.list[ci];
            col.cursor = Some(ix);
            col.scroll.scroll_to_item(ix, ScrollStrategy::Center);
            if self.expand_from(ci, cx) {
                return;
            }
        }
        self.end_restore();
    }

    fn end_restore(&mut self) {
        let want = self.column.restore.unwrap_or(self.column.ix);
        self.stop_restore();
        self.column.ix = want.min(self.column.list.len() - 1);
    }

    fn push_column(&mut self, path: PathBuf, mut rows: Vec<Row>, cx: &mut Context<Self>) {
        if !self.show_hidden {
            rows.retain(|r| !r.hidden);
        }
        let mut col = Column::new(path, self.arranged(rows));
        if let Some((_, sel)) = self.column.kept.iter().find(|(p, _)| *p == col.path) {
            col.selection = sel.clone();
            col.selection.retain(&col.rows);
        }
        self.column.list.push(col);
        if self.column.restore.is_none() {
            self.column
                .scroll
                .scroll_to_item(self.column.list.len() - 1);
        }
        self.continue_columns(cx);
        cx.notify();
    }

    fn expand_from(&mut self, ci: usize, cx: &mut Context<Self>) -> bool {
        self.column.list.truncate(ci + 1);
        self.column.task = None;
        let col = &self.column.list[ci];
        let Some(row) = col.selected().filter(|r| r.is_dir) else {
            return false;
        };
        let child = col.path.join(row.name.as_ref());
        let read = read_listing(child.clone(), cx);
        self.column.task = Some(cx.spawn(async move |this, cx| {
            let outcome = read.await;
            let _ = this.update(cx, |p, cx| match outcome {
                Ok(rows) => p.push_column(child, rows, cx),
                Err(err) => {
                    p.end_restore();
                    p.report(format!("Can't open this folder: {err}"), cx);
                }
            });
        }));
        true
    }

    pub(super) fn col_select(&mut self, ci: usize, ri: usize, cx: &mut Context<Self>) {
        let Some(col) = self.column.list.get_mut(ci) else {
            return;
        };
        if col.rows.is_empty() {
            return;
        }
        let ri = ri.min(col.rows.len() - 1);
        col.cursor = Some(ri);
        col.scroll.scroll_to_item(ri, ScrollStrategy::Nearest);
        let name = col.rows[ri].name.clone();
        self.column.ix = ci;
        self.stop_restore();
        self.expand_from(ci, cx);
        if ci == 0
            && let Some(ix) = self
                .rows
                .iter()
                .position(|r| !r.is_parent && r.name == name)
        {
            self.cursor = ix;
        }
        let last = self.column.list.len() - 1;
        let tail = if self.column.list[last].selected().is_some_and(|r| !r.is_dir) {
            last + 1
        } else {
            last
        };
        self.column.scroll.scroll_to_item(tail);
        cx.notify();
    }

    pub(super) fn col_current(&self) -> Option<usize> {
        self.column.list.get(self.column.ix).and_then(|c| c.cursor)
    }

    pub(super) fn col_len(&self) -> usize {
        self.column
            .list
            .get(self.column.ix)
            .map_or(0, |c| c.rows.len())
    }

    pub(super) fn col_step(&mut self, delta: isize, cx: &mut Context<Self>) {
        let next = match self.col_current() {
            None => 0,
            Some(cur) => cur.saturating_add_signed(delta),
        };
        self.col_select(self.column.ix, next, cx);
    }

    pub(super) fn col_left(&mut self, cx: &mut Context<Self>) {
        if self.column.ix == 0 {
            self.go_parent(cx);
            return;
        }
        self.column.ix -= 1;
        self.column.task = None;
        self.stop_restore();
        self.column.list.truncate(self.column.ix + 2);
        if let Some(child) = self.column.list.get_mut(self.column.ix + 1) {
            child.cursor = None;
        }
        cx.notify();
    }

    pub(super) fn col_right(&mut self, cx: &mut Context<Self>) {
        let has_child = self
            .column
            .list
            .get(self.column.ix)
            .and_then(Column::selected)
            .is_some_and(|r| r.is_dir);
        if has_child
            && self
                .column
                .list
                .get(self.column.ix + 1)
                .is_some_and(|c| !c.rows.is_empty())
        {
            self.col_select(self.column.ix + 1, 0, cx);
        }
    }

    pub(super) fn col_open(&mut self, cx: &mut Context<Self>) {
        let Some(col) = self.column.list.get(self.column.ix) else {
            return;
        };
        let Some(row) = col.selected() else {
            return;
        };
        let target = col.path.join(row.name.as_ref());
        if row.is_dir {
            self.navigate(target, cx);
        } else {
            self.open_file(target, cx);
        }
    }

    fn column_marked(&self, ci: usize, name: &str) -> bool {
        if ci == 0 {
            return self.selection.contains(name);
        }
        self.column
            .list
            .get(ci)
            .is_some_and(|c| c.selection.contains(name))
    }

    pub fn click_column(
        &mut self,
        ci: usize,
        ri: usize,
        modifiers: Modifiers,
        cx: &mut Context<Self>,
    ) {
        if ci >= self.column.list.len() {
            return;
        }
        if ci != self.column.ix {
            self.column.ix = ci;
            self.reset_anchor();
        }
        let mode = PickMode::from_keys(&ClickKeys::new(modifiers));
        self.pick(self.active_cursor(), ri, mode);
        self.col_select(ci, ri, cx);
    }

    fn render_column_row(
        &self,
        ci: usize,
        ri: usize,
        active: bool,
        p: &Palette,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let col = &self.column.list[ci];
        let row = &col.rows[ri];
        let selected = col.cursor == Some(ri);
        let marked = self.column_marked(ci, &row.name);
        let lit = marked || (selected && active && ci == self.column.ix);
        let strong = lit && (marked || !self.has_marks() || ci != self.column.ix);
        let item = div()
            .id(ri)
            .debug_selector(|| format!("col-{ci}-{}", row.name))
            .role(Role::ListItem)
            .aria_label(row.name.clone())
            .aria_selected(selected || marked)
            .flex()
            .items_center()
            .gap(px(6.0))
            .w_full()
            .h(px(COLUMN_ROW))
            .mb(px(1.0))
            .px(px(10.0))
            .rounded(px(6.0))
            .when(strong, |d| d.bg(p.accent_soft))
            .when(lit && !strong, |d| {
                d.bg(p.ink(0.08))
                    .border_1()
                    .border_color(with_alpha(p.accent, 0.6))
            })
            .when(selected && !lit, |d| d.bg(p.ink(0.08)))
            .when(!selected && !lit, |d| d.hover(|s| s.bg(p.ink(0.04))))
            .on_click(cx.listener(move |this, ev: &ClickEvent, window, cx| {
                window.focus(&this.focus, cx);
                this.click_column(ci, ri, ev.modifiers(), cx);
                if ev.click_count() >= 2 {
                    this.col_open(cx);
                }
            }))
            .on_aux_click(cx.listener(move |this, ev: &ClickEvent, _, cx| {
                if ev.is_middle_click() {
                    this.open_column_in_tab(ci, ri, cx);
                }
            }))
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |this, ev: &MouseDownEvent, window, cx| {
                    cx.stop_propagation();
                    window.focus(&this.focus, cx);
                    this.col_select(ci, ri, cx);
                    cx.emit(PaneEvent::ContextMenu(ev.position, true));
                }),
            )
            .on_drag(self.drag_item(col.path.clone(), row), Self::drag_preview)
            .external_drag_payload(|item: &DragItem, _, _| item.offered())
            .child(file_icon(&row.name, row.is_dir, false, p))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_size(px(12.5))
                    .text_color(dimmed(
                        if strong || selected {
                            p.text_strong
                        } else {
                            p.text
                        },
                        row,
                    ))
                    .child(row.name.clone()),
            )
            .children(cloud_badge(row, p))
            .children(link_badge(row, p))
            .when(row.is_dir, |d| {
                d.child(
                    div()
                        .flex_none()
                        .text_size(px(14.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(if strong {
                            p.text_secondary
                        } else {
                            p.text_muted
                        })
                        .child("\u{203a}"),
                )
            });
        if !row.is_dir {
            return item;
        }
        Self::column_drop_target(item, col.path.join(row.name.as_ref()), cx)
    }

    fn column_drop_target(
        element: Stateful<Div>,
        dir: PathBuf,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        file_drop_target(element, dir.clone(), cx, |pane, paths, dir, _, cx| {
            pane.emit_drop(paths, dir, cx)
        })
        .drag_over::<DragItem>(|s, _, _, cx| {
            let p = palette(cx);
            s.bg(with_alpha(p.accent, 0.35))
        })
        .on_drop(cx.listener(move |this, item: &DragItem, _, cx| {
            cx.stop_propagation();
            this.drop_into(dir.clone(), item, cx);
        }))
    }

    fn render_column(
        &self,
        ci: usize,
        active: bool,
        p: &Palette,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let col = &self.column.list[ci];
        let body: AnyElement = if col.rows.is_empty() {
            div()
                .flex()
                .justify_center()
                .p(px(8.0))
                .text_size(px(12.0))
                .italic()
                .text_color(p.text_muted)
                .child("Empty Folder")
                .into_any_element()
        } else {
            uniform_list(
                ("column", ci),
                col.rows.len(),
                cx.processor(move |this, range: std::ops::Range<usize>, window, cx| {
                    let p = palette(cx);
                    let active = this.focus.contains_focused(window, cx);
                    let len = this.column.list.get(ci).map_or(0, |c| c.rows.len());
                    range
                        .filter(|ri| *ri < len)
                        .map(|ri| this.render_column_row(ci, ri, active, &p, cx))
                        .collect::<Vec<_>>()
                }),
            )
            .track_scroll(&col.scroll)
            .size_full()
            .into_any_element()
        };
        let wrap = div()
            .id(("column-wrap", ci))
            .debug_selector(|| format!("column-{ci}"))
            .role(Role::List)
            .aria_label(SharedString::from(
                col.path
                    .file_name()
                    .map(|n| n.to_string_lossy().to_string())
                    .unwrap_or_else(|| col.path.display().to_string()),
            ))
            .flex_none()
            .w(px(COLUMN_WIDTH))
            .h_full()
            .p(px(4.0))
            .border_r_1()
            .border_color(p.divider)
            .when(active && ci == self.column.ix, |d| d.bg(p.ink(0.015)))
            .child(body);
        Self::column_drop_target(wrap, col.path.clone(), cx).into_any_element()
    }

    pub(super) fn render_columns(
        &self,
        active: bool,
        p: &Palette,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let inspector = self.column.list.last().and_then(|c| {
            c.selected()
                .filter(|r| !r.is_dir)
                .map(|r| self.render_inspector(&c.path, r, p))
        });
        div()
            .id("columns")
            .debug_selector(|| "columns".into())
            .flex()
            .flex_row()
            .flex_1()
            .min_h_0()
            .overflow_x_scroll()
            .track_scroll(&self.column.scroll)
            .children((0..self.column.list.len()).map(|ci| self.render_column(ci, active, p, cx)))
            .children(inspector)
            .into_any_element()
    }
}
