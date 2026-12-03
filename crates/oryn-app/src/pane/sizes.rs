use super::*;

impl FilePane {
    pub(super) fn sizing_applies(&self) -> bool {
        !self.in_archive() && !self.in_remote()
    }

    pub(super) fn stop_sizing(&mut self) {
        self.sizes.cancel.store(true, Ordering::Relaxed);
        self.sizes.task = None;
        self.measuring.clear();
    }

    pub(super) fn apply_cached_sizes(&mut self, cx: &App) {
        if !self.sizing_applies() {
            return;
        }
        let store = SizeStore::shared(cx);
        for row in self
            .all_rows
            .iter_mut()
            .filter(|r| r.is_dir && !r.is_parent)
        {
            row.size = store.get(&self.path.join(row.name.as_ref()), row.stamp);
            if row.size.is_some() {
                self.sizes.revalidating.insert(row.name.clone());
            } else {
                self.sizes.revalidating.remove(&row.name);
            }
        }
    }

    pub fn calculate_sizes(&mut self, cx: &mut Context<Self>) {
        self.sizes.wanted = true;
        self.measure_missing(cx);
    }

    pub fn set_auto_sizes(&mut self, on: bool, cx: &mut Context<Self>) {
        self.auto_sizes = on;
        self.measure_missing(cx);
    }

    pub(super) fn measure_missing(&mut self, cx: &mut Context<Self>) {
        if !self.sizing_applies() || self.pending.is_some() {
            return;
        }
        let wanted = self.auto_sizes || self.sizes.wanted;
        let still_current = |name: &SharedString, stamp: i128| {
            self.all_rows
                .iter()
                .any(|r| r.is_dir && r.name == *name && r.stamp == stamp)
        };
        if self
            .measuring
            .iter()
            .any(|(name, stamp)| !still_current(name, *stamp))
        {
            self.stop_sizing();
        }
        let todo: Vec<(SharedString, i128)> = self
            .all_rows
            .iter()
            .filter(|r| r.is_dir && !r.is_parent && !self.sizes.unmeasurable.contains(&r.name))
            .filter(|r| (wanted && r.size.is_none()) || self.sizes.revalidating.contains(&r.name))
            .map(|r| (r.name.clone(), r.stamp))
            .collect();
        if todo
            .iter()
            .all(|(name, stamp)| self.measuring.get(name) == Some(stamp))
        {
            return;
        }
        self.stop_sizing();
        let cancel = Arc::new(AtomicBool::new(false));
        self.sizes.cancel = cancel.clone();
        self.measuring = todo.iter().cloned().collect();
        let store = SizeStore::shared(cx);
        let dir = self.path.clone();
        let executor = cx.background_executor().clone();
        self.sizes.task = Some(cx.spawn(async move |this, cx| {
            let finished = futures::stream::iter(todo.into_iter().map(|(name, stamp)| {
                let folder = dir.join(name.as_ref());
                let (cancel, store) = (cancel.clone(), store.clone());
                executor.spawn(async move {
                    #[cfg(test)]
                    crate::size_store::hold_back(&folder).await;
                    let outcome = oryn_core::services::fs_size::folder_size(&folder, &cancel).map(
                        |summary| {
                            if !summary.incomplete {
                                store.put(&folder, summary.bytes, stamp);
                            }
                            (summary.bytes, summary.incomplete)
                        },
                    );
                    (name, stamp, outcome)
                })
            }))
            .buffer_unordered(SIZING_PARALLEL);
            let mut finished = std::pin::pin!(finished);
            while let Some((name, stamp, outcome)) = finished.next().await {
                let _ = this.update(cx, |p, cx| p.finish_size(&name, stamp, outcome, cx));
            }
        }));
        cx.notify();
    }

    pub(crate) fn finish_size(
        &mut self,
        name: &SharedString,
        stamp: i128,
        outcome: Option<(u64, bool)>,
        cx: &mut Context<Self>,
    ) {
        if self.measuring.get(name) == Some(&stamp) {
            self.measuring.remove(name);
            self.sizes.revalidating.remove(name);
            if let Some((bytes, incomplete)) = outcome {
                for row in self
                    .all_rows
                    .iter_mut()
                    .chain(self.rows.iter_mut())
                    .filter(|r| r.is_dir && r.name == *name && r.stamp == stamp)
                {
                    row.size = Some(bytes);
                    row.incomplete = incomplete;
                }
            } else {
                self.sizes.unmeasurable.insert(name.clone());
            }
            if self.order.field == SortField::Size {
                let current = self.rows.get(self.cursor).map(|r| r.name.to_string());
                self.arrange_in_place(current.as_deref());
                self.reset_columns(cx);
            }
            cx.notify();
        }
    }

    #[cfg(test)]
    pub fn size_text(&self, name: &str) -> String {
        let row = self.rows.iter().find(|r| r.name.as_ref() == name);
        row.map(|r| self.size_cell(r)).unwrap()
    }

    #[cfg(test)]
    pub fn size_cancel_flag(&self) -> Arc<AtomicBool> {
        self.sizes.cancel.clone()
    }

    pub(super) fn size_cell(&self, row: &Row) -> String {
        if row.is_parent {
            String::new()
        } else if row.is_dir && row.size.is_none() && self.measuring.contains_key(&row.name) {
            "\u{2026}".to_string()
        } else if row.incomplete {
            format!("\u{2265} {}", fmt_size(row.size))
        } else {
            fmt_size(row.size)
        }
    }
}
