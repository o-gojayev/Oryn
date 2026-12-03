use super::*;

impl FilePane {
    pub(super) fn thumb_key(
        &self,
        row: &Row,
        dir: &Path,
        edge: u32,
    ) -> Option<oryn_core::thumbs::Key> {
        (!row.is_dir && !row.is_parent && row.cloud != CloudState::Placeholder)
            .then(|| {
                crate::thumbs::key_for(&dir.join(row.name.as_ref()), row.size, row.mtime_ms, edge)
            })
            .flatten()
    }

    pub(super) fn ready_thumb(
        &self,
        row: &Row,
        dir: &Path,
        edge: u32,
    ) -> Option<std::sync::Arc<gpui_kit::RenderImage>> {
        self.thumb_key(row, dir, edge)
            .and_then(|k| self.thumbs.ready(&k))
    }

    pub(super) fn grid_edge(&self) -> u32 {
        crate::thumbs::grid_edge(self.icon)
    }

    pub(super) fn want_grid_thumbs(
        &mut self,
        lines: std::ops::Range<usize>,
        cols: usize,
        cx: &mut Context<Self>,
    ) {
        let mut keys: Vec<_> = lines
            .flat_map(|line| line * cols..((line + 1) * cols).min(self.rows.len()))
            .filter_map(|ix| self.thumb_key(&self.rows[ix], &self.path, self.grid_edge()))
            .collect();
        keys.extend(self.panel_thumb_key());
        self.thumbs.want(keys);
        self.start_thumbs(cx);
    }

    fn panel_thumb_key(&self) -> Option<oryn_core::thumbs::Key> {
        let Target::File(row) = self.preview_target() else {
            return None;
        };
        let dir = self.cursor_dir();
        (self.preview.shown && listing_is_local(dir))
            .then(|| self.thumb_key(&row, dir, crate::thumbs::INSPECTOR_EDGE))
            .flatten()
    }

    #[cfg(test)]
    pub(crate) fn panel_thumb_ready(&self) -> bool {
        self.panel_thumb_key()
            .is_some_and(|k| self.thumbs.ready(&k).is_some())
    }

    pub(super) fn want_inspector_thumb(&mut self, cx: &mut Context<Self>) {
        let keys: Vec<_> = self
            .column
            .list
            .last()
            .and_then(|c| {
                c.selected()
                    .and_then(|r| self.thumb_key(r, &c.path, crate::thumbs::INSPECTOR_EDGE))
            })
            .into_iter()
            .chain(self.panel_thumb_key())
            .collect();
        self.thumbs.want(keys);
        self.start_thumbs(cx);
    }

    pub(super) fn start_thumbs(&mut self, cx: &mut Context<Self>) {
        while let Some(key) = self.thumbs.next() {
            let dir = self.thumbs.dir().map(Path::to_path_buf);
            let job = key.clone();
            cx.spawn(async move |this, cx| {
                let loaded = cx
                    .background_spawn(async move { crate::thumbs::load(&job, dir.as_deref()) })
                    .await;
                this.update(cx, |pane, cx| {
                    pane.thumbs.finish(key, loaded);
                    pane.start_thumbs(cx);
                    cx.notify();
                })
                .ok();
            })
            .detach();
        }
    }

    #[cfg(test)]
    pub fn thumb_pixel(&self, path: &Path) -> Option<[u8; 4]> {
        self.thumbs.pixel(path)
    }
}
