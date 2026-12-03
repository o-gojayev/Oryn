use super::*;

impl FilePane {
    pub fn is_flat(&self) -> bool {
        self.flat.current.is_some()
    }

    pub fn flat_note(&self) -> String {
        match self.flat.current.as_ref().map(|f| f.state) {
            Some(Walk::Running) => " \u{2014} Listing files\u{2026}".into(),
            Some(Walk::Capped) => format!(
                " \u{2014} Showing the first {} files.",
                fmt_count(self.flat.cap)
            ),
            Some(Walk::Stopped) => " \u{2014} Listing stopped.".into(),
            Some(Walk::Done) | None => String::new(),
        }
    }

    pub fn toggle_flat(&mut self, cx: &mut Context<Self>) {
        if self.flat.current.is_some() {
            return self.load(self.path.clone(), None, cx);
        }
        if self.in_archive() || self.in_remote() {
            return self.report("Flat View works on folders on this computer.".into(), cx);
        }
        self.flat.current = Some(Flat {
            cancel: Arc::new(AtomicBool::new(false)),
            task: None,
            state: Walk::Running,
            fresh: false,
            prior_view: self.view,
        });
        if self.view == ViewMode::Columns {
            self.set_view(ViewMode::List, cx);
        }
        self.all_rows.clear();
        self.selection = Selection::default();
        self.notice = None;
        self.filter.clear();
        self.apply_filter(None, cx);
        self.start_walk(None, false, cx);
    }

    fn stop_walk_flag(&self) {
        for flat in self.flat.current.iter() {
            flat.cancel.store(true, Ordering::Relaxed);
        }
    }

    pub(super) fn stop_flat(&mut self) {
        self.stop_walk_flag();
        self.view = self.flat.current.take().map_or(self.view, |f| f.prior_view);
    }

    pub fn stop_listing(&mut self, cx: &mut Context<Self>) {
        let Some(flat) = self
            .flat
            .current
            .as_mut()
            .filter(|f| f.state == Walk::Running)
        else {
            return;
        };
        flat.cancel.store(true, Ordering::Relaxed);
        flat.task = None;
        flat.state = Walk::Stopped;
        cx.notify();
    }

    pub(super) fn start_walk(&mut self, keep: Option<String>, fresh: bool, cx: &mut Context<Self>) {
        let (root, hidden, cap) = (self.path.clone(), self.show_hidden, self.flat.cap);
        let cancel = Arc::new(AtomicBool::new(false));
        let (tx, mut rx) = futures::channel::mpsc::unbounded::<Vec<FlatFile>>();
        let worker = cx.background_spawn({
            let cancel = cancel.clone();
            async move {
                #[cfg(test)]
                hold_walk().await;
                flat::walk(&root, hidden, cap, &cancel, |batch| {
                    let _ = tx.unbounded_send(batch);
                })
            }
        });
        let pause = self.flat.throttle;
        let executor = cx.background_executor().clone();
        let task = cx.spawn(async move |this, cx| {
            while let Some(mut batch) = rx.next().await {
                while let Ok(more) = rx.try_recv() {
                    batch.extend(more);
                }
                let _ = this.update(cx, |p, cx| p.add_flat(batch, cx));
                executor.timer(pause).await;
            }
            let capped = worker.await;
            let _ = this.update(cx, |p, cx| p.finish_flat(capped, keep.as_deref(), cx));
        });
        let prior_view = self
            .flat
            .current
            .as_ref()
            .map_or(self.view, |f| f.prior_view);
        self.stop_walk_flag();
        self.flat.current = Some(Flat {
            cancel,
            task: Some(task),
            state: Walk::Running,
            fresh,
            prior_view,
        });
        cx.notify();
    }

    fn add_flat(&mut self, batch: Vec<FlatFile>, cx: &mut Context<Self>) {
        if self
            .flat
            .current
            .as_mut()
            .is_some_and(|f| std::mem::take(&mut f.fresh))
        {
            self.all_rows.clear();
        }
        self.flat.applies += 1;
        self.all_rows.extend(batch.into_iter().map(flat_row));
        self.apply_cached_media(cx);
        let current = self.rows.get(self.cursor).map(|r| r.name.to_string());
        self.apply_filter(current.as_deref(), cx);
        self.read_media_missing(cx);
        cx.notify();
    }

    fn finish_flat(&mut self, capped: bool, keep: Option<&str>, cx: &mut Context<Self>) {
        for flat in self.flat.current.iter_mut() {
            flat.state = if capped { Walk::Capped } else { Walk::Done };
            if std::mem::take(&mut flat.fresh) {
                self.all_rows.clear();
            }
        }
        self.selection.retain(&self.all_rows);
        let current = keep
            .map(str::to_string)
            .or_else(|| self.rows.get(self.cursor).map(|r| r.name.to_string()));
        self.apply_filter(current.as_deref(), cx);
        cx.notify();
    }

    #[cfg(test)]
    pub fn set_flat_throttle_for_test(&mut self, pause: Duration) {
        self.flat.throttle = pause;
    }

    #[cfg(test)]
    pub fn flat_applies(&self) -> usize {
        self.flat.applies
    }

    #[cfg(test)]
    pub fn folder_text(&self, ix: usize) -> String {
        folder_of(&self.rows[ix].name).to_string()
    }

    #[cfg(test)]
    pub fn flat_cancel_flag(&self) -> Option<Arc<AtomicBool>> {
        self.flat.current.as_ref().map(|f| f.cancel.clone())
    }

    #[cfg(test)]
    pub fn set_flat_cap_for_test(&mut self, cap: usize) {
        self.flat.cap = cap;
    }
}
