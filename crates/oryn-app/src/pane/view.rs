use super::*;

impl FilePane {
    pub(super) fn arrange_in_place(&mut self, keep: Option<&str>) {
        let anchor = self
            .marker
            .anchor()
            .and_then(|i| self.rows.get(i))
            .map(|r| r.name.clone());
        self.arrange_rows(keep);
        let anchor = anchor.and_then(|n| self.rows.iter().position(|r| r.name == n));
        self.marker.move_anchor(anchor);
    }

    pub(super) fn apply_filter(&mut self, focus_name: Option<&str>, cx: &mut Context<Self>) {
        self.arrange_rows(focus_name);
        self.marker.reset();
        self.scroll
            .scroll_to_item(self.scroll_target(), ScrollStrategy::Center);
        self.reset_columns(cx);
    }

    fn arrange_rows(&mut self, focus_name: Option<&str>) {
        let order = arrange(
            &self.all_rows,
            &self.filter,
            self.order,
            self.folders_on_top,
            &self.types,
        );
        self.rows = order
            .into_iter()
            .map(|i| self.all_rows[i].clone())
            .collect();
        let found = focus_name.and_then(|n| self.rows.iter().position(|r| r.name.as_ref() == n));
        self.cursor = found.or_else(|| self.cursor.filter(|_| !self.rows.is_empty()).map(|_| 0));
    }

    pub fn set_row_height(&mut self, height: RowHeight, cx: &mut Context<Self>) {
        self.row_height = height;
        self.scroll
            .scroll_to_item(self.scroll_target(), ScrollStrategy::Nearest);
        cx.notify();
    }

    pub fn set_view(&mut self, view: ViewMode, cx: &mut Context<Self>) {
        if self.view != view {
            self.view = view;
            self.marker.reset();
            self.reset_columns(cx);
        }
    }

    pub fn change_view(&mut self, view: ViewMode, cx: &mut Context<Self>) {
        self.set_view(view, cx);
        self.remember_folder_view(cx);
    }

    pub fn set_default_view(&mut self, view: ViewMode, cx: &mut Context<Self>) {
        self.default_view = view;
        if ViewStore::saved(cx, &self.path).is_some() {
            return;
        }
        match self.flat.current.as_mut() {
            Some(flat) => flat.prior_view = view,
            None => self.set_view(view, cx),
        }
    }

    pub fn zoom(&mut self, steps: i32, cx: &mut Context<Self>) {
        let icon = step_icon(self.icon, steps);
        if self.view != ViewMode::Grid || icon == self.icon {
            return;
        }
        self.icon = icon;
        self.remember_folder_view(cx);
        cx.notify();
    }

    pub(super) fn tile_min(&self) -> f32 {
        f32::from(self.icon) + TILE_SIDE
    }

    pub(super) fn tile_height(&self) -> f32 {
        f32::from(self.icon) + TILE_CHROME
    }

    fn remember_folder_view(&self, cx: &mut Context<Self>) {
        let state = FolderView {
            view: self.view,
            order: self.order,
            icon: Some(self.icon),
        };
        ViewStore::remember(cx, &self.path, state);
    }

    pub(super) fn apply_folder_view(&mut self, cx: &mut Context<Self>) {
        let state = ViewStore::saved(cx, &self.path).unwrap_or(FolderView {
            view: self.default_view,
            order: SortOrder::default(),
            icon: None,
        });
        self.view = state.view;
        self.icon = state.icon.unwrap_or(DEFAULT_ICON);
        self.order = state.order;
        self.marker.reset();
    }

    pub fn reset_folder_view(&mut self, cx: &mut Context<Self>) {
        ViewStore::forget(cx, &self.path);
        self.apply_folder_view(cx);
        let current = self.row_at_cursor().map(|r| r.name.to_string());
        self.apply_filter(current.as_deref(), cx);
        cx.notify();
    }

    pub(super) fn arranged(&self, rows: Vec<Row>) -> Vec<Row> {
        let order = arrange(&rows, "", self.order, self.folders_on_top, &[]);
        let mut slots: Vec<Option<Row>> = rows.into_iter().map(Some).collect();
        order.into_iter().filter_map(|i| slots[i].take()).collect()
    }

    pub fn set_folders_on_top(&mut self, folders: FoldersOnTop, cx: &mut Context<Self>) {
        if self.folders_on_top == folders {
            return;
        }
        self.folders_on_top = folders;
        let current = self.row_at_cursor().map(|r| r.name.to_string());
        self.apply_filter(current.as_deref(), cx);
        cx.notify();
    }

    pub fn sort_by(&mut self, field: SortField, cx: &mut Context<Self>) {
        self.order = self.order.toggled(field);
        self.remember_folder_view(cx);
        self.apply_cached_media(cx);
        let current = self.row_at_cursor().map(|r| r.name.to_string());
        self.apply_filter(current.as_deref(), cx);
        self.read_media_missing(cx);
        cx.notify();
    }

    pub fn set_filter(&mut self, text: &str, cx: &mut Context<Self>) {
        if self.filter == text {
            return;
        }
        self.filter = text.to_string();
        self.apply_filter(None, cx);
        cx.notify();
    }
}
