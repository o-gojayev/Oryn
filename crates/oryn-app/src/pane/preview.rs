use super::*;

impl FilePane {
    pub(super) fn preview_target(&self) -> Target {
        let (rows, selection) = self.marks();
        let cursor = self.cursor_row().filter(|r| !r.is_parent);
        let row = match selection.len() {
            0 => cursor,
            1 => cursor
                .filter(|r| selection.contains(&r.name))
                .or_else(|| rows.iter().find(|r| selection.contains(&r.name))),
            count => return Target::Several(count),
        };
        row.cloned().map_or(Target::Folder, Target::File)
    }

    pub fn preview_facts(&self) -> Preview {
        match self.preview_target() {
            Target::Several(count) => Preview::Several {
                count,
                size: fmt_size(Some(self.marked_summary().1)),
            },
            Target::File(row) => self.file_preview(row),
            Target::Folder => self.folder_preview(),
        }
    }

    pub(super) fn loaded(
        &self,
        path: &Path,
        size: Option<u64>,
        mtime_ms: i64,
    ) -> Option<&PreviewLoad> {
        self.preview
            .load
            .as_ref()
            .filter(|p| p.path == path && p.size == size && p.mtime_ms == mtime_ms)
    }

    fn file_preview(&self, row: Row) -> Preview {
        let dir = self.cursor_dir();
        let path = dir.join(row.name.as_ref());
        let loaded = self.loaded(&path, row.size, row.mtime_ms);
        let kind = if row.is_dir {
            "Folder".to_string()
        } else {
            match short_extension(&row.name, false).as_str() {
                "" | "\u{2014}" => "File".to_string(),
                ext => ext.to_uppercase(),
            }
        };
        let mut facts = vec![("Kind", kind), ("Size", fmt_size(row.size))];
        let mut shown = row.clone();
        shown.media = loaded.and_then(|l| l.media);
        let dims = media_text(&shown, MediaColumn::Dimensions);
        if !dims.is_empty() {
            facts.push(("Dimensions", dims));
        }
        facts.push(("Modified", row_date_text(&row.mtime)));
        if let Some(created) = loaded.and_then(|l| l.created.as_deref()) {
            facts.push(("Created", row_date_text(created)));
        }
        let picture = listing_is_local(dir)
            && self
                .thumb_key(&row, dir, crate::thumbs::INSPECTOR_EDGE)
                .is_some();
        Preview::File {
            name: row.name.to_string(),
            facts,
            tags: if dir == self.path {
                self.tags.get(row.name.as_ref())
            } else {
                loaded.map(|l| &l.tags)
            }
            .cloned()
            .unwrap_or_default(),
            picture,
            is_dir: row.is_dir,
        }
    }

    fn folder_preview(&self) -> Preview {
        let mut facts = Vec::new();
        if let Some(created) = self
            .loaded(self.cursor_dir(), None, 0)
            .and_then(|l| l.created.as_deref())
        {
            facts.push(("Created", row_date_text(created)));
        }
        Preview::Folder {
            name: self.folder_name(),
            summary: oryn_core::format::plural(self.folder_totals(), "item"),
            facts,
        }
    }

    #[cfg(test)]
    pub(crate) fn preview_path(&self) -> Option<PathBuf> {
        self.preview.load.as_ref().map(|p| p.path.clone())
    }

    #[cfg(test)]
    pub(crate) fn preview_is_idle(&self) -> bool {
        self.preview.load.is_none() && self.preview.task.is_none()
    }

    pub(crate) fn set_preview_shown(&mut self, on: bool, cx: &mut Context<Self>) {
        if self.preview.shown == on {
            return;
        }
        self.preview.shown = on;
        if on {
            self.want_preview(cx);
        } else {
            self.preview.load = None;
            self.preview.task = None;
        }
    }

    pub fn want_preview(&mut self, cx: &mut Context<Self>) {
        if !self.preview.shown {
            return;
        }
        let (path, size, mtime_ms, row, wants_dims, plain, dir) = match self.preview_target() {
            Target::Several(_) => return,
            Target::Folder => {
                let path = self.cursor_dir().to_path_buf();
                let plain = listing_is_local(&path);
                (path.clone(), None, 0, None, false, plain, path)
            }
            Target::File(row) => {
                let dir = self.cursor_dir().to_path_buf();
                let plain = listing_is_local(&dir);
                let wants_dims = plain
                    && row.cloud != CloudState::Placeholder
                    && MediaColumn::of(&row.name) == Some(MediaColumn::Dimensions);
                let path = dir.join(row.name.as_ref());
                (
                    path,
                    row.size,
                    row.mtime_ms,
                    Some(row),
                    wants_dims,
                    plain,
                    dir,
                )
            }
        };
        if self.loaded(&path, size, mtime_ms).is_some() {
            return;
        }
        let store = MediaStore::shared(cx);
        let cached = size
            .filter(|_| wants_dims)
            .and_then(|size| store.get(&path, size, mtime_ms));
        self.preview.load = Some(PreviewLoad {
            path: path.clone(),
            size,
            mtime_ms,
            is_dir: row.as_ref().is_none_or(|r| r.is_dir),
            media: cached.flatten(),
            created: None,
            tags: Vec::new(),
        });
        let with_tags = row.is_some() && dir != self.path;
        self.preview.task = None;
        if let Some(row) = row.as_ref().filter(|_| plain) {
            let keys = self
                .thumb_key(row, &dir, crate::thumbs::INSPECTOR_EDGE)
                .into_iter()
                .collect();
            self.thumbs.want(keys);
            self.start_thumbs(cx);
        }
        if !plain {
            return;
        }
        let dims_key = size
            .filter(|_| wants_dims && cached.is_none())
            .map(|size| (size, mtime_ms));
        self.preview.task = Some(cx.spawn(async move |this, cx| {
            let read = cx
                .background_spawn({
                    let path = path.clone();
                    async move { read_preview(&path, dims_key, with_tags, &store) }
                })
                .await;
            let _ = this.update(cx, |p, cx| p.finish_preview(&path, read, cx));
        }));
    }

    pub(crate) fn finish_preview(
        &mut self,
        path: &Path,
        read: PreviewRead,
        cx: &mut Context<Self>,
    ) {
        if let Some(load) = self.preview.load.as_mut().filter(|p| p.path == path) {
            load.media = read.media.or(load.media);
            load.created = read.created;
            load.tags = read.tags;
            cx.notify();
        }
    }

    pub fn render_preview_panel(&self, p: &Palette, cx: &App) -> AnyElement {
        let rows = |facts: Vec<(&'static str, String)>| {
            div()
                .flex()
                .flex_col()
                .gap(px(8.0))
                .text_size(px(11.5))
                .children(facts.into_iter().map(|(label, value)| {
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
                                .child(value),
                        )
                }))
        };
        let body = match self.preview_facts() {
            Preview::Several { count, size } => div()
                .flex()
                .flex_col()
                .gap(px(6.0))
                .child(
                    div()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(p.text_strong)
                        .child(format!("{} selected", fmt_count(count))),
                )
                .child(
                    div()
                        .text_size(px(12.0))
                        .text_color(p.text_muted)
                        .child(size),
                ),
            Preview::Folder {
                name,
                summary,
                facts,
            } => div()
                .flex()
                .flex_col()
                .gap(px(12.0))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(6.0))
                        .child(
                            div()
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(p.text_strong)
                                .child(name),
                        )
                        .child(
                            div()
                                .text_size(px(12.0))
                                .text_color(p.text_muted)
                                .child(summary),
                        ),
                )
                .child(rows(facts)),
            Preview::File {
                name,
                facts,
                tags,
                picture,
                is_dir,
            } => {
                let ready = match self.preview_target() {
                    Target::File(row) if picture => {
                        self.ready_thumb(&row, self.cursor_dir(), crate::thumbs::INSPECTOR_EDGE)
                    }
                    _ => None,
                };
                div()
                    .flex()
                    .flex_col()
                    .gap(px(12.0))
                    .child(
                        div()
                            .w_full()
                            .min_h(px(64.0))
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(thumbnail(&name, is_dir, 64.0, 208.0, ready, p)),
                    )
                    .child(
                        div()
                            .w_full()
                            .overflow_hidden()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(p.text_strong)
                            .child(name),
                    )
                    .child(rows(facts))
                    .when(!tags.is_empty(), |d| {
                        d.child(
                            div()
                                .flex()
                                .flex_wrap()
                                .gap(px(8.0))
                                .text_size(px(11.5))
                                .children(tags.into_iter().map(|t| {
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap(px(5.0))
                                        .text_color(p.text_secondary)
                                        .child(
                                            div()
                                                .size(px(8.0))
                                                .rounded_full()
                                                .bg(hex(tag_color(&t, cx))),
                                        )
                                        .child(t)
                                })),
                        )
                    })
            }
        };
        div()
            .id("preview-panel")
            .debug_selector(|| "preview-panel".into())
            .role(Role::Group)
            .aria_label("Preview")
            .flex_none()
            .w(px(PREVIEW_WIDTH))
            .h_full()
            .min_h_0()
            .overflow_y_scroll()
            .p(px(16.0))
            .border_l_1()
            .border_color(p.divider)
            .text_color(p.text)
            .child(body)
            .into_any_element()
    }
}
