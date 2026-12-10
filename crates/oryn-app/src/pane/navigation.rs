use super::*;

impl FilePane {
    pub fn in_archive(&self) -> bool {
        archive_view(&self.path)
    }

    pub fn pinnable(path: &Path) -> bool {
        !archive_view(path) && mount::parse(path).is_none()
    }

    pub fn in_remote(&self) -> bool {
        mount::parse(&self.path).is_some()
    }

    pub fn is_file_path(&self, path: &Path) -> bool {
        if self.in_remote() {
            let name = path
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default();
            let parent = path.parent();
            let rows = self
                .column
                .list
                .iter()
                .find(|c| Some(c.path.as_path()) == parent)
                .map_or(self.rows.as_slice(), |c| c.rows.as_slice());
            return rows.iter().any(|r| !r.is_dir && r.name.as_ref() == name);
        }
        !path.is_dir()
    }

    pub fn decorate(&mut self, cx: &mut Context<Self>) {
        let tags = oryn_core::tools::tags::Tags::load();
        self.tags = self
            .all_rows
            .iter()
            .filter_map(|r| {
                let t = tags.of(&self.path.join(r.name.as_ref()));
                (!t.is_empty()).then(|| (r.name.to_string(), t.to_vec()))
            })
            .collect();
        if self.in_archive() {
            self.git.clear();
            self.git_task = None;
            return;
        }
        let dir = self.path.clone();
        let task = cx.background_spawn({
            let dir = dir.clone();
            async move { git_marks(&dir) }
        });
        self.git_task = Some(cx.spawn(async move |this, cx| {
            let marks = task.await;
            let _ = this.update(cx, |p, cx| {
                if p.path == dir && p.git != marks {
                    p.git = marks;
                    cx.notify();
                }
            });
        }));
    }

    pub fn load(&mut self, path: PathBuf, focus_name: Option<&str>, cx: &mut Context<Self>) {
        self.clear_type(cx);
        self.stop_flat();
        self.pending = Some(path.clone());
        let started = Instant::now();
        let focus = focus_name.map(str::to_string);
        self.refresh_task = None;
        self.column.task = None;
        self.stop_restore();
        self.stop_sizing();
        self.stop_media();
        self.sizes.unmeasurable.clear();
        let read = read_listing(path.clone(), cx);
        let loading_delay = cx.background_executor().timer(LOADING_DELAY);
        self.loading_task = Some(cx.spawn(async move |this, cx| {
            loading_delay.await;
            let _ = this.update(cx, |p, cx| {
                p.notice = Some("Loading…".into());
                cx.notify();
            });
        }));
        self.load_task = Some(cx.spawn(async move |this, cx| {
            let outcome = read.await;
            let _ = this.update(cx, |p, cx| {
                p.finish_load(path, focus.as_deref(), outcome, started, cx);
            });
        }));
        cx.notify();
    }

    fn finish_load(
        &mut self,
        path: PathBuf,
        focus_name: Option<&str>,
        outcome: anyhow::Result<Vec<Row>>,
        started: Instant,
        cx: &mut Context<Self>,
    ) {
        self.pending = None;
        let wanted_view = self.wanted_view.take();
        self.loading_task = None;
        if self.notice.as_deref() == Some("Loading…") {
            self.notice = None;
        }
        match outcome {
            Ok(mut items) => {
                self.history_saved = None;
                if !self.show_hidden {
                    items.retain(|r| !r.hidden);
                }
                self.all_rows = items;
                let entering = self.path != path;
                if entering {
                    self.git.clear();
                }
                self.path = path;
                if entering {
                    self.sizes.wanted = false;
                    cx.emit(PaneEvent::Opened(self.path.clone()));
                    self.apply_folder_view(cx);
                }
                if let Some(view) = wanted_view {
                    self.set_view(view, cx);
                }
                self.error = None;
                self.filter.clear();
                self.selection = Selection::default();
                self.cursor = None;
                self.notice = self.queued_notice.take();
                self.apply_cached_sizes(cx);
                self.apply_cached_media(cx);
                self.apply_filter(focus_name, cx);
                self.decorate(cx);
                self.measure_missing(cx);
                self.read_media_missing(cx);
            }
            Err(err) => {
                if let Some((back, forward)) = self.history_saved.take() {
                    self.back = back;
                    self.forward = forward;
                }
                if let Some(locked) = err.downcast_ref::<Locked>() {
                    cx.emit(PaneEvent::Locked(locked.clone(), path));
                }
                self.error = Some(plain_error(&format!("Can't open this folder: {err}")).into());
            }
        }
        self.load_time = started.elapsed();
        cx.notify();
    }

    #[cfg(test)]
    pub fn is_loading(&self) -> bool {
        self.pending.is_some() || self.column.restore.is_some()
    }

    fn settled_path(&self) -> Option<PathBuf> {
        self.pending.is_none().then(|| self.path.clone())
    }

    pub(crate) fn destination(&self) -> &Path {
        self.pending.as_deref().unwrap_or(&self.path)
    }

    pub fn open_file(&mut self, target: PathBuf, cx: &mut Context<Self>) {
        if oryn_core::vfs::is_archive_file(&target) {
            return self.navigate(target, cx);
        }
        let name = target
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        if !oryn_core::vfs::is_virtual(&target) {
            if oryn_core::services::age_lock::is_sealed(&target) {
                return cx.emit(PaneEvent::Sealed(target));
            }
            cx.emit(PaneEvent::OpenedFile(target.clone()));
            return self.finish_open(Some(target), &name, cx);
        }
        self.report(format!("Extracting \u{201c}{name}\u{201d}\u{2026}"), cx);
        let task = cx.background_spawn({
            let target = target.clone();
            async move { materialize(&target) }
        });
        cx.spawn(async move |this, cx| {
            let opened = task.await;
            let _ = this.update(cx, |p, cx| match opened {
                Ok(path) => p.finish_open(Some(path), &name, cx),
                Err(err) => match err.downcast::<Locked>() {
                    Ok(locked) => cx.emit(PaneEvent::Locked(locked, target)),
                    Err(_) => p.finish_open(None, &name, cx),
                },
            });
        })
        .detach();
    }

    pub(crate) fn finish_open(
        &mut self,
        path: Option<PathBuf>,
        name: &str,
        cx: &mut Context<Self>,
    ) {
        match path {
            Some(path) => {
                crate::opener::open(&path);
                self.report(format!("Opened \u{201c}{name}\u{201d}."), cx);
            }
            None => self.report(format!("Couldn't open \u{201c}{name}\u{201d}."), cx),
        }
    }

    pub fn refresh(&mut self, focus: Option<&str>, cx: &mut Context<Self>) {
        if self.pending.is_some() {
            return;
        }
        if self.flat.current.is_some() {
            let keep = focus
                .map(str::to_string)
                .or_else(|| self.row_at_cursor().map(|r| r.name.to_string()));
            return self.start_walk(keep, true, cx);
        }
        let focus = focus.map(str::to_string);
        SizeStore::invalidate(cx, &self.path);
        let read = read_listing(self.path.clone(), cx);
        self.refresh_task = Some(cx.spawn(async move |this, cx| {
            let outcome = read.await;
            let _ = this.update(cx, |p, cx| p.finish_refresh(focus.as_deref(), outcome, cx));
        }));
    }

    fn finish_refresh(
        &mut self,
        focus: Option<&str>,
        outcome: anyhow::Result<Vec<Row>>,
        cx: &mut Context<Self>,
    ) {
        match outcome {
            Ok(mut items) => {
                let keep = focus
                    .map(str::to_string)
                    .or_else(|| self.row_at_cursor().map(|r| r.name.to_string()));
                if !self.show_hidden {
                    items.retain(|r| !r.hidden);
                }
                self.all_rows = items;
                self.error = None;
                if self.preview.load.as_ref().is_some_and(|l| l.is_dir) {
                    self.preview.load = None;
                    self.preview.task = None;
                }
                self.apply_cached_sizes(cx);
                self.apply_cached_media(cx);
                self.selection.retain(&self.all_rows);
                self.marker.retain(&self.all_rows);
                let old = self.cursor;
                self.arrange_in_place(keep.as_deref());
                let found = keep
                    .as_deref()
                    .is_some_and(|k| self.rows.iter().any(|r| r.name.as_ref() == k));
                if !found {
                    self.cursor = old
                        .filter(|_| !self.rows.is_empty())
                        .map(|c| c.min(self.rows.len() - 1));
                    if self.cursor.is_some() {
                        self.scroll
                            .scroll_to_item(self.scroll_target(), ScrollStrategy::Nearest);
                    }
                } else if focus.is_some() {
                    self.scroll
                        .scroll_to_item(self.scroll_target(), ScrollStrategy::Center);
                }
                self.reset_columns(cx);
            }
            Err(err) => {
                self.error = Some(plain_error(&format!("Can't open this folder: {err}")).into())
            }
        }
        self.decorate(cx);
        self.measure_missing(cx);
        self.read_media_missing(cx);
        cx.notify();
    }

    pub fn report_after_load(&mut self, text: String) {
        self.queued_notice = Some(plain_error(&text).into());
    }

    pub fn report(&mut self, text: String, cx: &mut Context<Self>) {
        self.notice = Some(plain_error(&text).into());
        cx.notify();
    }

    pub fn navigate(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        if path == self.destination() {
            return;
        }
        self.push_history();
        self.load(path, None, cx);
    }

    fn push_history(&mut self) {
        self.history_saved
            .get_or_insert_with(|| (self.back.clone(), self.forward.clone()));
        let here = self.settled_path();
        self.back.extend(here);
        self.forward.clear();
    }

    pub fn reveal(&mut self, path: &Path, cx: &mut Context<Self>) {
        let (Some(dir), Some(name)) = (path.parent(), path.file_name()) else {
            return;
        };
        let name = name.to_string_lossy().into_owned();
        if dir == self.path {
            self.refresh(Some(&name), cx);
            return;
        }
        self.push_history();
        self.load(dir.to_path_buf(), Some(&name), cx);
    }

    pub fn closed_snapshot(&self, side: u8, index: usize) -> ClosedTab {
        ClosedTab {
            side,
            index,
            path: self.path.clone(),
            back: self.back.clone(),
            forward: self.forward.clone(),
            view: self.view.name().into(),
            cursor_name: self.cursor_entry().map(|(name, _)| name),
        }
    }

    pub fn restore_closed(&mut self, tab: &ClosedTab, path: PathBuf, cx: &mut Context<Self>) {
        self.back = tab.back.clone();
        self.forward = tab.forward.clone();
        self.wanted_view = Some(ViewMode::from_name(&tab.view));
        self.load(path, tab.cursor_name.as_deref(), cx);
    }

    pub fn can_go_back(&self) -> bool {
        !self.back.is_empty()
    }

    pub fn can_go_forward(&self) -> bool {
        !self.forward.is_empty()
    }

    pub fn back_list(&self) -> Vec<PathBuf> {
        history::nearest(&self.back)
    }

    pub fn forward_list(&self) -> Vec<PathBuf> {
        history::nearest(&self.forward)
    }

    pub fn go_back(&mut self, cx: &mut Context<Self>) {
        self.go_back_steps(1, cx);
    }

    pub fn go_forward(&mut self, cx: &mut Context<Self>) {
        self.go_forward_steps(1, cx);
    }

    pub fn go_back_steps(&mut self, count: usize, cx: &mut Context<Self>) {
        let here = self.settled_path();
        let saved = (self.back.clone(), self.forward.clone());
        if let Some(target) = history::step(&mut self.back, &mut self.forward, here, count) {
            self.history_saved.get_or_insert(saved);
            self.load(target, None, cx);
        }
    }

    pub fn go_forward_steps(&mut self, count: usize, cx: &mut Context<Self>) {
        let here = self.settled_path();
        let saved = (self.back.clone(), self.forward.clone());
        if let Some(target) = history::step(&mut self.forward, &mut self.back, here, count) {
            self.history_saved.get_or_insert(saved);
            self.load(target, None, cx);
        }
    }

    pub fn title(&self) -> SharedString {
        Self::title_of(&self.path)
    }

    pub fn title_of(path: &Path) -> SharedString {
        if let Some((id, dir)) = mount::parse(path)
            && dir == "/"
        {
            return mount::name(&id).unwrap_or(id).into();
        }
        path.file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_else(|| path.to_string_lossy().to_string())
            .into()
    }

    pub(super) fn open_at(&mut self, ix: usize, cx: &mut Context<Self>) {
        let Some(row) = self.rows.get(ix).cloned() else {
            return;
        };
        let target = self.path.join(row.name.as_ref());
        if row.is_dir {
            self.navigate(target, cx);
        } else {
            self.open_file(target, cx);
        }
    }

    pub fn parent_path(&self) -> Option<PathBuf> {
        if at_server_root(self.destination()) {
            return None;
        }
        self.destination().parent().map(Path::to_path_buf)
    }

    pub fn go_parent(&mut self, cx: &mut Context<Self>) {
        let Some(parent) = self.parent_path() else {
            return;
        };
        let from = self.title().to_string();
        self.push_history();
        self.load(parent, Some(&from), cx);
    }

    pub(super) fn open_in_tab(&self, ix: usize, cx: &mut Context<Self>) {
        if let Some(row) = self.rows.get(ix) {
            self.emit_tab(row, &self.path, cx);
        }
    }

    pub(super) fn open_column_in_tab(&self, ci: usize, ri: usize, cx: &mut Context<Self>) {
        let col = self.column.list.get(ci);
        if let Some((col, row)) = col.and_then(|col| Some((col, col.rows.get(ri)?))) {
            self.emit_tab(row, &col.path, cx);
        }
    }

    #[cfg(test)]
    pub fn lose_rows_for_test(&mut self) {
        self.rows.clear();
        self.column.list.clear();
    }

    fn emit_tab(&self, row: &Row, dir: &Path, cx: &mut Context<Self>) {
        if row.is_dir {
            cx.emit(PaneEvent::OpenTab(dir.join(row.name.as_ref())));
        }
    }
}
