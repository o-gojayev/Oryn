use super::*;

impl FilePane {
    fn header_cell(
        &self,
        id: &'static str,
        label: &'static str,
        field: SortField,
        p: &Palette,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let active = self.order.field == field;
        let arrow = if self.order.ascending {
            "\u{25b4}"
        } else {
            "\u{25be}"
        };
        div()
            .id(id)
            .debug_selector(move || id.into())
            .role(Role::Button)
            .aria_label(format!("Sort by {}", label.to_lowercase()))
            .flex()
            .items_center()
            .gap(px(4.0))
            .min_w_0()
            .cursor_pointer()
            .when(active, |d| d.text_color(p.text_secondary))
            .hover(|s| s.text_color(p.text_strong))
            .on_click(cx.listener(move |this, _, window, cx| {
                this.sort_by(field, cx);
                window.focus(&this.focus, cx);
            }))
            .child(
                div()
                    .debug_selector(move || format!("label-{id}"))
                    .min_w_0()
                    .truncate()
                    .child(label),
            )
            .when(active, |d| {
                d.child(
                    div()
                        .debug_selector(move || format!("arrow-{id}"))
                        .flex_none()
                        .text_size(px(9.0))
                        .child(arrow),
                )
            })
    }

    pub(super) fn render_header(&self, p: &Palette, cx: &mut Context<Self>) -> impl IntoElement {
        let this = cx.entity().downgrade();
        div()
            .flex()
            .flex_none()
            .items_center()
            .gap(px(12.0))
            .h(px(31.0))
            .px(px(16.0))
            .border_b_1()
            .border_color(p.divider)
            .text_size(px(11.5))
            .font_weight(FontWeight::MEDIUM)
            .text_color(p.text_muted)
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(|this, ev: &MouseDownEvent, window, cx| {
                    cx.stop_propagation();
                    window.focus(&this.focus, cx);
                    cx.emit(PaneEvent::HeaderMenu(ev.position));
                }),
            )
            .child(
                div()
                    .debug_selector(|| "head-name".into())
                    .flex_1()
                    .min_w(px(NAME_MIN))
                    .child(self.header_cell("sort-name", "Name", SortField::Name, p, cx)),
            )
            .when(self.is_flat(), |d| {
                d.child(
                    meta_cell(FOLDER_COL)
                        .id("flat-folder-head")
                        .debug_selector(|| "flat-folder-head".into())
                        .child("Folder"),
                )
            })
            .when(self.show_dimensions, |d| {
                d.child(
                    meta_cell(DIMS_COL)
                        .debug_selector(|| "head-dims".into())
                        .flex()
                        .justify_end()
                        .child(self.header_cell(
                            "sort-dims",
                            "Dimensions",
                            SortField::Dimensions,
                            p,
                            cx,
                        )),
                )
            })
            .when(self.show_length, |d| {
                d.child(
                    meta_cell(LENGTH_COL)
                        .debug_selector(|| "head-length".into())
                        .flex()
                        .justify_end()
                        .child(self.header_cell("sort-length", "Length", SortField::Length, p, cx)),
                )
            })
            .child(
                meta_cell(DATE_COL)
                    .relative()
                    .debug_selector(|| "head-date".into())
                    .flex()
                    .justify_end()
                    .child(
                        canvas(
                            move |bounds, _, cx| {
                                let w = crate::scale::logical(bounds.size.width.as_f32());
                                let _ = this.update(cx, |pane, cx| {
                                    if (pane.date_head_w - w).abs() > 0.5 {
                                        pane.date_head_w = w;
                                        let id = cx.entity_id();
                                        cx.defer(move |cx| cx.notify(id));
                                    }
                                });
                            },
                            |_, _, _, _| {},
                        )
                        .absolute()
                        .size_full(),
                    )
                    .child(self.header_cell(
                        "sort-date",
                        date_head_label(self.date_head_w),
                        SortField::Date,
                        p,
                        cx,
                    )),
            )
            .child(
                div()
                    .debug_selector(|| "head-size".into())
                    .w(px(SIZE_COL))
                    .flex_none()
                    .flex()
                    .justify_end()
                    .child(self.header_cell("sort-size", "Size", SortField::Size, p, cx)),
            )
    }

    pub(super) fn render_grid(&self, cx: &mut Context<Self>) -> AnyElement {
        let cols = self.grid_cols();
        let count = self.rows.len();
        let lines = count.div_ceil(cols);
        let width = crate::scale::logical(self.grid_width);
        let tile_w = ((width - GRID_PAD * 2.0 - TILE_GAP * (cols as f32 - 1.0)) / cols as f32)
            .max(self.tile_min());
        let this = cx.entity().downgrade();
        let zoom = this.clone();
        div()
            .debug_selector(|| "grid".into())
            .relative()
            .flex_1()
            .min_h_0()
            .child(
                canvas(
                    move |bounds, _, cx| {
                        let w = bounds.size.width.as_f32();
                        if let Some(this) = this.upgrade() {
                            this.update(cx, |pane, cx| {
                                if (pane.grid_width - w).abs() > 0.5 {
                                    pane.grid_width = w;
                                    let id = cx.entity_id();
                                    cx.defer(move |cx| cx.notify(id));
                                }
                            });
                        }
                    },
                    move |bounds, _, window, _| {
                        let zoom = zoom.clone();
                        window.on_mouse_event(move |ev: &ScrollEvent, phase, window, cx| {
                            if !phase.capture()
                                || !ev.modifiers.secondary(cx)
                                || !bounds.contains(&ev.position)
                            {
                                return;
                            }
                            let up = ev.delta.pixel_delta(window.line_height()).y.as_f32();
                            zoom.update(cx, |pane, cx| {
                                pane.zoom(if up > 0.0 { 1 } else { -1 }, cx)
                            })
                            .ok();
                            cx.stop_propagation();
                        });
                    },
                )
                .absolute()
                .size_full(),
            )
            .child(
                uniform_list(
                    "tiles",
                    lines,
                    cx.processor(move |this, range: std::ops::Range<usize>, window, cx| {
                        let p = palette(cx);
                        let active = this.focus.contains_focused(window, cx);
                        this.want_grid_thumbs(range.clone(), cols, cx);
                        range
                            .map(|line| {
                                let start = line * cols;
                                let end = (start + cols).min(this.rows.len());
                                div()
                                    .flex()
                                    .gap(px(TILE_GAP))
                                    .px(px(GRID_PAD))
                                    .pb(px(TILE_GAP))
                                    .children(
                                        (start..end)
                                            .map(|ix| this.render_tile(ix, tile_w, active, &p, cx)),
                                    )
                            })
                            .collect::<Vec<_>>()
                    }),
                )
                .track_scroll(&self.scroll)
                .pt(px(GRID_PAD))
                .size_full(),
            )
            .into_any_element()
    }

    pub(super) fn render_inspector(&self, dir: &Path, row: &Row, p: &Palette) -> AnyElement {
        let meta = |label: &'static str, value: String, sel: &'static str| {
            div()
                .flex()
                .justify_between()
                .gap(px(8.0))
                .child(div().flex_none().text_color(p.text_muted).child(label))
                .child(
                    div()
                        .min_w_0()
                        .truncate()
                        .text_color(p.text_secondary)
                        .debug_selector(move || sel.into())
                        .child(value),
                )
        };
        let kind = match short_extension(&row.name, false).as_str() {
            "" | "\u{2014}" => "File".to_string(),
            ext => ext.to_uppercase(),
        };
        div()
            .id("inspector")
            .debug_selector(|| "inspector".into())
            .flex_none()
            .w(px(INSPECTOR_WIDTH))
            .max_w(relative(1.0))
            .h_full()
            .flex()
            .flex_col()
            .items_center()
            .py(px(24.0))
            .px(px(16.0))
            .bg(black_alpha(0.08))
            .border_r_1()
            .border_color(p.divider)
            .child(
                div()
                    .min_w(px(56.0))
                    .min_h(px(56.0))
                    .mb(px(8.0))
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(thumbnail(
                        &row.name,
                        false,
                        48.0,
                        120.0,
                        self.ready_thumb(row, dir, crate::thumbs::INSPECTOR_EDGE),
                        p,
                    )),
            )
            .child(
                div()
                    .w_full()
                    .overflow_hidden()
                    .mb(px(16.0))
                    .text_center()
                    .text_size(px(13.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .line_height(px(17.0))
                    .text_color(p.text_strong)
                    .debug_selector(|| "inspector-name".into())
                    .child(row.name.clone()),
            )
            .child(
                div()
                    .w_full()
                    .flex()
                    .flex_col()
                    .gap(px(8.0))
                    .p(px(12.0))
                    .rounded(px(6.0))
                    .bg(p.ink(0.04))
                    .border_1()
                    .border_color(p.ink(0.06))
                    .text_size(px(11.5))
                    .child(meta("Kind", kind, "inspector-kind"))
                    .child(meta("Size", fmt_size(row.size), "inspector-size"))
                    .child(meta(
                        "Modified",
                        row_date_text(&row.mtime),
                        "inspector-modified",
                    )),
            )
            .into_any_element()
    }

    pub(super) fn folder_name(&self) -> String {
        let dir = self.cursor_dir();
        let name = dir.file_name().unwrap_or(dir.as_os_str());
        name.to_string_lossy().into_owned()
    }

    pub(super) fn folder_totals(&self) -> usize {
        let rows = match self.column.list.get(self.column.ix) {
            Some(col) if self.view == ViewMode::Columns && self.column.ix > 0 => &col.rows,
            _ => &self.rows,
        };
        rows.iter().filter(|r| !r.is_parent).count()
    }

    pub(crate) fn set_selection_bar(&mut self, bar: bool, cx: &mut Context<Self>) {
        if self.selection_bar != bar {
            self.selection_bar = bar;
            cx.notify();
        }
    }

    fn bar_button(
        &self,
        id: &'static str,
        aria: &'static str,
        glyph: AnyElement,
        cx: &mut Context<Self>,
        act: impl Fn(&mut Self, &ClickEvent, &mut Window, &mut Context<Self>) + 'static,
    ) -> impl IntoElement {
        let p = palette(cx);
        div()
            .id(id)
            .debug_selector(|| id.into())
            .role(Role::Button)
            .aria_label(aria)
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .size(px(24.0))
            .rounded(px(6.0))
            .tooltip(crate::tooltip::tip(aria))
            .cursor_pointer()
            .hover(|s| s.bg(p.ink(0.09)))
            .on_click(cx.listener(move |this, ev, w, cx| {
                cx.stop_propagation();
                act(this, ev, w, cx)
            }))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(glyph)
    }

    pub(super) fn render_selection_bar(&self, p: &Palette, cx: &mut Context<Self>) -> AnyElement {
        let (count, bytes) = self.marked_summary();
        let tone = p.text_secondary;
        let run = |action: Box<dyn Action>| {
            move |this: &mut Self, _: &ClickEvent, w: &mut Window, cx: &mut Context<Self>| {
                w.focus(&this.focus, cx);
                w.dispatch_action(action.boxed_clone(), cx);
            }
        };
        div()
            .flex()
            .flex_none()
            .justify_center()
            .py(px(8.0))
            .px(px(8.0))
            .child(
                div()
                    .id("selection-bar")
                    .debug_selector(|| "selection-bar".into())
                    .role(Role::Toolbar)
                    .aria_label("Selection actions")
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .min_w_0()
                    .overflow_hidden()
                    .px(px(10.0))
                    .py(px(4.0))
                    .rounded_full()
                    .bg(p.control)
                    .border_1()
                    .border_color(p.control_border)
                    .child(
                        div()
                            .flex_none()
                            .whitespace_nowrap()
                            .text_size(px(12.5))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(p.text_strong)
                            .child(format!("{count} selected")),
                    )
                    .when(bytes > 0, |d| {
                        d.child(
                            div()
                                .debug_selector(|| "selection-size".into())
                                .min_w_0()
                                .overflow_hidden()
                                .whitespace_nowrap()
                                .text_size(px(12.5))
                                .text_color(p.text_muted)
                                .child(fmt_size(Some(bytes))),
                        )
                    })
                    .child(
                        div()
                            .flex()
                            .flex_none()
                            .items_center()
                            .gap(px(2.0))
                            .child(self.bar_button(
                                "selection-cut",
                                "Cut",
                                icon("scissors", 14.0, tone).into_any_element(),
                                cx,
                                run(Box::new(CutItems)),
                            ))
                            .child(self.bar_button(
                                "selection-copy",
                                "Copy",
                                icon("copy", 14.0, tone).into_any_element(),
                                cx,
                                run(Box::new(CopyItems)),
                            ))
                            .child(self.bar_button(
                                "selection-paste",
                                "Paste",
                                icon("clipboard-paste", 14.0, tone).into_any_element(),
                                cx,
                                run(Box::new(PasteItems)),
                            ))
                            .child(self.bar_button(
                                "selection-delete",
                                "Delete",
                                icon("trash", 14.0, tone).into_any_element(),
                                cx,
                                run(Box::new(DeleteItems)),
                            ))
                            .child(self.bar_button(
                                "selection-more",
                                "More options",
                                crate::icons::oryn_icon("more", 14.0, tone).into_any_element(),
                                cx,
                                |this, ev, w, cx| {
                                    w.focus(&this.focus, cx);
                                    cx.emit(PaneEvent::SelectionMenu(ev.position()));
                                },
                            )),
                    ),
            )
            .into_any_element()
    }
}
