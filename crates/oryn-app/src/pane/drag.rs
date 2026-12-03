use super::*;

impl FilePane {
    pub(crate) fn drag_item(&self, dir: PathBuf, row: &Row) -> DragItem {
        let paths = self
            .marked_in(&dir, &row.name)
            .then(|| self.selected_paths())
            .flatten()
            .unwrap_or_else(|| Rc::from([dir.join(row.name.as_ref())]));
        DragItem {
            paths,
            name: row.name.clone(),
            is_dir: row.is_dir,
        }
    }

    pub(crate) fn drag_preview(
        item: &DragItem,
        _: Point<Pixels>,
        _: &mut Window,
        cx: &mut App,
    ) -> Entity<DragPreview> {
        let n = item.paths.len();
        let label: SharedString = if n > 1 {
            format!("{n} items").into()
        } else {
            item.name.clone()
        };
        cx.new(|_| DragPreview {
            label,
            name: item.name.clone(),
            is_dir: item.is_dir,
        })
    }

    pub fn set_spring(&mut self, enabled: bool, delay: Delay, cx: &mut Context<Self>) {
        self.spring.enabled = enabled;
        self.spring.delay = delay;
        if !enabled {
            self.spring_end(cx);
        }
    }

    pub fn spring_target(&self) -> Option<&Path> {
        self.spring.timer.target()
    }

    pub(crate) fn spring_move(&mut self, dir: &Path, inside: bool, cx: &mut Context<Self>) {
        if !inside {
            if self.spring.timer.leave(dir) {
                self.spring.task = None;
                cx.notify();
            }
            return;
        }
        if !self.spring.enabled || !self.spring.timer.hover(dir) {
            return;
        }
        let wait = self.spring.delay.duration();
        self.spring.task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(wait).await;
            this.update(cx, |this, cx| this.spring_open(cx)).ok();
        }));
        cx.notify();
    }

    fn spring_open(&mut self, cx: &mut Context<Self>) {
        self.spring.task = None;
        if let Some(dir) = self.spring.timer.take()
            && cx.has_active_drag()
        {
            let from = (self.destination().to_path_buf(), self.back.len());
            self.spring.origin.get_or_insert(from);
            self.navigate(dir, cx);
        }
        cx.notify();
    }

    pub fn spring_end(&mut self, cx: &mut Context<Self>) {
        self.spring.timer.clear();
        self.spring.task = None;
        self.spring.origin = None;
        cx.notify();
    }

    pub fn spring_cancel(&mut self, cx: &mut Context<Self>) {
        let origin = self.spring.origin.take();
        self.spring_end(cx);
        if let Some((path, depth)) = origin {
            self.back.truncate(depth);
            self.forward.clear();
            self.load(path, None, cx);
        }
    }

    pub(super) fn drop_files(&mut self, ext: &ExternalPaths, cx: &mut Context<Self>) {
        let dir = self.op_dir();
        let paths = dropped_files(ext, cx);
        cx.emit(PaneEvent::Drop { paths, dir });
    }

    pub(super) fn emit_drop(&mut self, paths: Vec<PathBuf>, dir: PathBuf, cx: &mut Context<Self>) {
        cx.emit(PaneEvent::Drop { paths, dir });
    }

    pub(super) fn drop_into(&mut self, dir: PathBuf, item: &DragItem, cx: &mut Context<Self>) {
        let paths: Vec<PathBuf> = item.paths().into_iter().filter(|p| p != &dir).collect();
        if !paths.is_empty() {
            cx.emit(PaneEvent::Drop { paths, dir });
        }
    }
}
