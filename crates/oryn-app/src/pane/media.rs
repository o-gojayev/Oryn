use super::*;

impl FilePane {
    pub(super) fn stop_media(&mut self) {
        self.media.task = None;
        self.media.pending.clear();
    }

    fn wants_media(&self, column: MediaColumn) -> bool {
        match column {
            MediaColumn::Dimensions => {
                self.show_dimensions || self.order.field == SortField::Dimensions
            }
            MediaColumn::Length => self.show_length || self.order.field == SortField::Length,
        }
    }

    pub(super) fn apply_cached_media(&mut self, cx: &App) {
        if !self.sizing_applies() {
            return;
        }
        let store = MediaStore::shared(cx);
        for row in self
            .all_rows
            .iter_mut()
            .filter(|r| !r.is_dir && !r.is_parent)
        {
            row.media = row
                .size
                .and_then(|size| store.get(&self.path.join(row.name.as_ref()), size, row.mtime_ms))
                .flatten();
        }
    }

    pub(super) fn read_media_missing(&mut self, cx: &mut Context<Self>) {
        if !self.sizing_applies() || self.pending.is_some() {
            return;
        }
        let store = MediaStore::shared(cx);
        let todo: Vec<(SharedString, u64, i64, MediaColumn)> = self
            .all_rows
            .iter()
            .filter(|r| !r.is_dir && !r.is_parent && r.cloud != CloudState::Placeholder)
            .filter_map(|r| {
                let column = MediaColumn::of(&r.name).filter(|c| self.wants_media(*c))?;
                let size = r.size?;
                let known = store
                    .get(&self.path.join(r.name.as_ref()), size, r.mtime_ms)
                    .is_some();
                (!known).then(|| (r.name.clone(), size, r.mtime_ms, column))
            })
            .collect();
        let names: HashSet<SharedString> = todo.iter().map(|t| t.0.clone()).collect();
        if names.is_empty() {
            return self.stop_media();
        }
        if names == self.media.pending {
            return;
        }
        self.media.pending = names;
        let dir = self.path.clone();
        let executor = cx.background_executor().clone();
        self.media.task = Some(cx.spawn(async move |this, cx| {
            let finished =
                futures::stream::iter(todo.into_iter().map(|(name, size, mtime_ms, column)| {
                    let path = dir.join(name.as_ref());
                    let store = store.clone();
                    executor.spawn(async move {
                        let value = read_media(&path, column);
                        store.put(&path, size, mtime_ms, value);
                        (name, size, mtime_ms, value)
                    })
                }))
                .buffer_unordered(MEDIA_PARALLEL)
                .ready_chunks(32);
            let mut finished = std::pin::pin!(finished);
            while let Some(batch) = finished.next().await {
                let _ = this.update(cx, |p, cx| p.finish_media(batch, cx));
            }
        }));
    }

    fn finish_media(
        &mut self,
        batch: Vec<(SharedString, u64, i64, Option<MediaValue>)>,
        cx: &mut Context<Self>,
    ) {
        for (name, size, mtime_ms, value) in batch {
            self.media.pending.remove(&name);
            for row in self
                .all_rows
                .iter_mut()
                .chain(self.rows.iter_mut())
                .filter(|r| r.name == name && r.size == Some(size) && r.mtime_ms == mtime_ms)
            {
                row.media = value;
            }
        }
        if matches!(self.order.field, SortField::Dimensions | SortField::Length) {
            let current = self.rows.get(self.cursor).map(|r| r.name.to_string());
            self.arrange_in_place(current.as_deref());
            self.reset_columns(cx);
        }
        cx.notify();
    }

    pub fn set_media_column(&mut self, column: MediaColumn, on: bool, cx: &mut Context<Self>) {
        match column {
            MediaColumn::Dimensions => self.show_dimensions = on,
            MediaColumn::Length => self.show_length = on,
        }
        let hidden_sort = match column {
            MediaColumn::Dimensions => SortField::Dimensions,
            MediaColumn::Length => SortField::Length,
        };
        if !on && self.order.field == hidden_sort {
            self.sort_by(SortField::Name, cx);
        }
        self.apply_cached_media(cx);
        self.read_media_missing(cx);
        cx.notify();
    }

    #[cfg(test)]
    pub fn media_pending(&self) -> usize {
        self.media.pending.len()
    }

    #[cfg(test)]
    pub fn media_cell(&self, name: &str, column: MediaColumn) -> String {
        let row = self.rows.iter().find(|r| r.name.as_ref() == name);
        row.map(|r| media_text(r, column)).unwrap()
    }
}
