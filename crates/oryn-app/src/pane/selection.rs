use super::*;

impl FilePane {
    pub fn op_dir(&self) -> PathBuf {
        self.op_dir_ref().to_path_buf()
    }

    fn op_dir_ref(&self) -> &Path {
        if self.view == ViewMode::Columns
            && let Some(col) = self.column.list.get(self.column.ix)
        {
            return &col.path;
        }
        &self.path
    }

    pub fn cursor_entry(&self) -> Option<(String, bool)> {
        if self.view == ViewMode::Columns
            && let Some(col) = self.column.list.get(self.column.ix)
        {
            return col.selected().map(|r| (r.name.to_string(), r.is_dir));
        }
        self.row_at_cursor().map(|r| (r.name.to_string(), r.is_dir))
    }

    pub fn cursor_link(&self) -> LinkState {
        if self.view == ViewMode::Columns
            && let Some(col) = self.column.list.get(self.column.ix)
        {
            return col.selected().map_or(LinkState::None, |r| r.link);
        }
        self.row_at_cursor().map_or(LinkState::None, |r| r.link)
    }

    pub(super) fn marks(&self) -> (&[Row], &Selection) {
        if self.view == ViewMode::Columns
            && self.column.ix > 0
            && let Some(col) = self.column.list.get(self.column.ix)
        {
            return (&col.rows, &col.selection);
        }
        (&self.all_rows, &self.selection)
    }

    pub(super) fn marks_mut(&mut self) -> (&[Row], &mut Selection) {
        let ci = self.column.ix;
        let in_columns = self.view == ViewMode::Columns && ci > 0;
        match self.column.list.get_mut(ci) {
            Some(col) if in_columns => (&col.rows, &mut col.selection),
            _ => (&self.rows, &mut self.selection),
        }
    }

    pub(super) fn scope(&mut self) -> Option<MarkScope<'_>> {
        if self.view != ViewMode::Columns {
            return Some(MarkScope {
                rows: &self.rows,
                selection: &mut self.selection,
                marker: &mut self.marker,
            });
        }
        let ci = self.column.ix;
        let col = self.column.list.get_mut(ci)?;
        let (selection, marker) = if ci == 0 {
            (&mut self.selection, &mut self.marker)
        } else {
            (&mut col.selection, &mut col.marker)
        };
        Some(MarkScope {
            rows: &col.rows,
            selection,
            marker,
        })
    }

    pub(super) fn active_cursor(&self) -> Option<usize> {
        if self.view == ViewMode::Columns {
            return self.col_current();
        }
        self.cursor
    }

    pub(super) fn pick(&mut self, from: usize, target: usize, mode: PickMode) {
        if let Some(scope) = self.scope() {
            scope
                .marker
                .pick(scope.selection, scope.rows, from, target, mode);
        }
    }

    pub(super) fn reset_anchor(&mut self) {
        if let Some(scope) = self.scope() {
            scope.marker.reset();
        }
    }

    pub fn marked_mix(&self) -> (bool, bool) {
        let (rows, selection) = self.marks();
        let mut marked = rows
            .iter()
            .filter(|r| selection.contains(r.name.as_ref()))
            .peekable();
        let all_dirs = marked.peek().is_some();
        marked.fold((all_dirs, false), |(dirs, links), r| {
            (dirs && r.is_dir, links || r.link != LinkState::None)
        })
    }

    pub fn has_marks(&self) -> bool {
        !self.marks().1.is_empty()
    }

    pub(super) fn marked_in(&self, dir: &Path, name: &str) -> bool {
        self.op_dir_ref() == dir && self.marks().1.contains(name)
    }

    pub fn click_row(&mut self, ix: usize, modifiers: Modifiers, cx: &mut Context<Self>) {
        let mode = PickMode::from_keys(&ClickKeys::new(modifiers));
        self.pick(self.cursor.unwrap_or(ix), ix, mode);
        self.set_cursor(ix, cx);
    }

    pub(super) fn selected_paths(&self) -> Option<Rc<[PathBuf]>> {
        let (_, selection) = self.marks();
        if selection.is_empty() {
            return None;
        }
        let dir = self.op_dir_ref();
        let version = selection.version();
        let mut cache = self.selected_cache.borrow_mut();
        if let Some(hit) = cache.as_ref()
            && hit.dir == dir
            && hit.version == version
        {
            return Some(hit.paths.clone());
        }
        let mut names: Vec<&str> = selection.names().collect();
        names.sort_unstable();
        let paths: Rc<[PathBuf]> = names.into_iter().map(|n| dir.join(n)).collect();
        *cache = Some(SelectedPaths {
            dir: dir.to_path_buf(),
            version,
            paths: paths.clone(),
        });
        Some(paths)
    }

    pub fn targets(&self) -> Vec<PathBuf> {
        if let Some(paths) = self.selected_paths() {
            return paths.to_vec();
        }
        let dir = self.op_dir();
        self.cursor_entry()
            .map(|(n, _)| vec![dir.join(n)])
            .unwrap_or_default()
    }

    pub fn clear_marks(&mut self) {
        self.selection.clear();
        self.marker.reset();
        for col in &mut self.column.list {
            col.selection.clear();
            col.marker.reset();
        }
    }

    pub(super) fn context_row(
        &mut self,
        ix: usize,
        pos: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        window.focus(&self.focus, cx);
        if !self.is_marked(ix) {
            self.set_cursor(ix, cx);
        }
        let on_item = self.rows.get(ix).is_some();
        cx.emit(PaneEvent::ContextMenu(pos, on_item));
    }

    pub fn apply_mask(&mut self, mask: &str, selecting: bool, cx: &mut Context<Self>) {
        let (rows, selection) = self.marks_mut();
        let text = selection.apply_mask(rows, mask, selecting);
        self.reset_anchor();
        self.report(text, cx);
    }

    pub(super) fn select_by_extension(
        &mut self,
        _: &SelectByExtension,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let cursor = self.cursor_row().cloned();
        let (rows, selection) = self.marks_mut();
        let text = selection
            .select_by_extension(rows, cursor.as_ref())
            .unwrap_or_else(|| "Put the cursor on a file first.".to_string());
        self.reset_anchor();
        self.report(text, cx);
    }

    pub fn is_marked(&self, ix: usize) -> bool {
        self.rows
            .get(ix)
            .is_some_and(|r| self.selection.contains(&r.name))
    }

    pub(super) fn cursor_row(&self) -> Option<&Row> {
        if self.view == ViewMode::Columns {
            return self
                .column
                .list
                .get(self.column.ix)
                .and_then(Column::selected);
        }
        self.row_at_cursor()
    }

    pub fn marked_summary(&self) -> (usize, u64) {
        let (rows, selection) = self.marks();
        let sum = selection.summary(rows);
        (sum.sel_count, sum.sel_bytes)
    }

    pub fn totals(&self) -> (usize, u64) {
        self.rows
            .iter()
            .fold((0, 0), |(n, s), r| (n + 1, s + r.size.unwrap_or(0)))
    }

    pub fn row_at_cursor(&self) -> Option<&Row> {
        self.cursor.and_then(|ix| self.rows.get(ix))
    }

    pub(super) fn set_cursor(&mut self, ix: usize, cx: &mut Context<Self>) {
        if self.rows.is_empty() {
            self.cursor = None;
            return;
        }
        self.cursor = Some(ix.min(self.rows.len() - 1));
        self.scroll
            .scroll_to_item(self.scroll_target(), ScrollStrategy::Nearest);
        cx.notify();
    }

    pub(super) fn page_rows(&self, window: &Window) -> usize {
        let row = if self.view == ViewMode::List {
            self.row_height.pixels()
        } else {
            RowHeight::Normal.pixels()
        };
        ((crate::scale::logical(window.viewport_size().height.as_f32()) - 260.0) / row).max(5.0)
            as usize
    }

    pub(super) fn grid_cols(&self) -> usize {
        let inner = (crate::scale::logical(self.grid_width) - GRID_PAD * 2.0 + TILE_GAP).max(0.0);
        ((inner / (self.tile_min() + TILE_GAP)).floor() as usize).max(1)
    }

    pub(super) fn vertical_step(&self) -> usize {
        if self.view == ViewMode::Grid {
            self.grid_cols()
        } else {
            1
        }
    }

    pub(super) fn scroll_target(&self) -> usize {
        let at = self.cursor.unwrap_or(0);
        if self.view == ViewMode::Grid {
            at / self.grid_cols()
        } else {
            at
        }
    }

    pub fn cursor_file(&self) -> Option<PathBuf> {
        let (name, is_dir) = self.cursor_entry()?;
        (!is_dir).then(|| self.op_dir().join(name))
    }

    pub fn step_file(&mut self, delta: isize, cx: &mut Context<Self>) -> Option<PathBuf> {
        if self.view == ViewMode::Columns {
            self.col_step(delta, cx);
        } else {
            let mut i = self.cursor.map_or(
                if delta > 0 {
                    -1
                } else {
                    self.rows.len() as isize
                },
                |c| c as isize,
            );
            loop {
                i += delta;
                let row = self.rows.get(usize::try_from(i).ok()?)?;
                if !row.is_dir {
                    break;
                }
            }
            self.set_cursor(i as usize, cx);
        }
        self.cursor_file()
    }

    pub fn folder_targets(&self) -> Vec<PathBuf> {
        let dir = self.op_dir();
        let (_, selection) = self.marks();
        if selection.is_empty() {
            return self
                .cursor_entry()
                .filter(|(_, is_dir)| *is_dir)
                .map(|(name, _)| vec![dir.join(name)])
                .unwrap_or_default();
        }
        self.shown_rows()
            .iter()
            .filter(|r| r.is_dir && selection.contains(r.name.as_ref()))
            .map(|r| dir.join(r.name.as_ref()))
            .collect()
    }

    fn shown_rows(&self) -> &[Row] {
        match self.column.list.get(self.column.ix) {
            Some(col) if self.view == ViewMode::Columns && self.column.ix > 0 => &col.rows,
            _ => &self.rows,
        }
    }

    pub(super) fn cursor_dir(&self) -> &Path {
        self.column
            .list
            .get(self.column.ix)
            .filter(|_| self.view == ViewMode::Columns)
            .map_or(&self.path, |c| &c.path)
    }
}
