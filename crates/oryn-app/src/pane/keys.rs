use super::*;

impl FilePane {
    pub(super) fn zoom_in(&mut self, _: &ZoomIn, _: &mut Window, cx: &mut Context<Self>) {
        self.zoom(1, cx);
    }

    pub(super) fn zoom_out(&mut self, _: &ZoomOut, _: &mut Window, cx: &mut Context<Self>) {
        self.zoom(-1, cx);
    }

    pub(super) fn invert_selection(
        &mut self,
        _: &InvertSelection,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (rows, selection) = self.marks_mut();
        let text = selection.invert(rows);
        self.reset_anchor();
        self.report(text, cx);
    }

    pub(super) fn clear_selection(
        &mut self,
        _: &ClearSelection,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let text = self.marks_mut().1.clear();
        self.reset_anchor();
        self.report(text, cx);
    }

    pub(super) fn on_type_key(
        &mut self,
        ev: &KeyDownEvent,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let m = ev.keystroke.modifiers;
        if m.control || m.platform || m.alt {
            return;
        }
        let typed = ev
            .keystroke
            .key_char
            .as_deref()
            .and_then(|s| s.chars().next())
            .filter(|c| !c.is_control() && *c != ' ');
        if let Some(c) = typed {
            self.type_char(c, cx);
        }
    }

    pub(super) fn type_space(&mut self, _: &TypeSpace, _: &mut Window, cx: &mut Context<Self>) {
        self.type_char(' ', cx);
    }

    pub(super) fn walk(
        &mut self,
        step: Step,
        extend: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.clear_type(cx);
        if !extend {
            step(self, window, cx);
            self.reset_anchor();
            return;
        }
        let from = self.active_cursor();
        step(self, window, cx);
        if let Some(target) = self.active_cursor() {
            self.pick(from.unwrap_or(target), target, PickMode::Extend);
        }
        self.notice = None;
        cx.notify();
    }

    fn step_up(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        if self.view == ViewMode::Columns {
            return self.col_step(-1, cx);
        }
        let step = self.vertical_step();
        match self.cursor {
            None => self.set_cursor(usize::MAX, cx),
            Some(c) if c >= step => self.set_cursor(c - step, cx),
            Some(_) => {}
        }
    }

    fn step_down(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        if self.view == ViewMode::Columns {
            return self.col_step(1, cx);
        }
        let step = self.vertical_step();
        match self.cursor {
            None => self.set_cursor(0, cx),
            Some(c) if c + step < self.rows.len() => self.set_cursor(c + step, cx),
            Some(_) => {}
        }
    }

    fn step_left(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        match self.view {
            ViewMode::Grid => match self.cursor {
                None => self.set_cursor(usize::MAX, cx),
                Some(c) => self.set_cursor(c.saturating_sub(1), cx),
            },
            ViewMode::Columns => self.col_left(cx),
            ViewMode::List => {}
        }
    }

    fn step_right(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        match self.view {
            ViewMode::Grid => self.set_cursor(self.cursor.map_or(0, |c| c + 1), cx),
            ViewMode::Columns => self.col_right(cx),
            ViewMode::List => {}
        }
    }

    fn step_page_up(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let n = self.page_rows(window);
        if self.view == ViewMode::Columns {
            return self.col_step(-(n as isize), cx);
        }
        let target = self.cursor.map_or(usize::MAX, |c| c.saturating_sub(n));
        self.set_cursor(target, cx);
    }

    fn step_page_down(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let n = self.page_rows(window);
        if self.view == ViewMode::Columns {
            return self.col_step(n as isize, cx);
        }
        self.set_cursor(self.cursor.map_or(0, |c| c + n), cx);
    }

    fn step_home(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        if self.view == ViewMode::Columns {
            return self.col_select(self.column.ix, 0, cx);
        }
        self.set_cursor(0, cx);
    }

    fn step_end(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        if self.view == ViewMode::Columns {
            return self.col_select(self.column.ix, self.col_len(), cx);
        }
        self.set_cursor(usize::MAX, cx);
    }

    pub(super) fn move_up(&mut self, _: &MoveUp, w: &mut Window, cx: &mut Context<Self>) {
        self.walk(Self::step_up, false, w, cx);
    }

    pub(super) fn move_down(&mut self, _: &MoveDown, w: &mut Window, cx: &mut Context<Self>) {
        self.walk(Self::step_down, false, w, cx);
    }

    pub(super) fn move_left(&mut self, _: &MoveLeft, w: &mut Window, cx: &mut Context<Self>) {
        self.walk(Self::step_left, false, w, cx);
    }

    pub(super) fn move_right(&mut self, _: &MoveRight, w: &mut Window, cx: &mut Context<Self>) {
        self.walk(Self::step_right, false, w, cx);
    }

    pub(super) fn page_up(&mut self, _: &PageUp, w: &mut Window, cx: &mut Context<Self>) {
        self.walk(Self::step_page_up, false, w, cx);
    }

    pub(super) fn page_down(&mut self, _: &PageDown, w: &mut Window, cx: &mut Context<Self>) {
        self.walk(Self::step_page_down, false, w, cx);
    }

    pub(super) fn home(&mut self, _: &MoveHome, w: &mut Window, cx: &mut Context<Self>) {
        self.walk(Self::step_home, false, w, cx);
    }

    pub(super) fn end(&mut self, _: &MoveEnd, w: &mut Window, cx: &mut Context<Self>) {
        self.walk(Self::step_end, false, w, cx);
    }

    pub(super) fn select_up(&mut self, _: &SelectUp, w: &mut Window, cx: &mut Context<Self>) {
        self.walk(Self::step_up, true, w, cx);
    }

    pub(super) fn select_down(&mut self, _: &SelectDown, w: &mut Window, cx: &mut Context<Self>) {
        self.walk(Self::step_down, true, w, cx);
    }

    pub(super) fn select_left(&mut self, _: &SelectLeft, w: &mut Window, cx: &mut Context<Self>) {
        if self.view == ViewMode::Grid {
            self.walk(Self::step_left, true, w, cx);
        }
    }

    pub(super) fn select_right(&mut self, _: &SelectRight, w: &mut Window, cx: &mut Context<Self>) {
        if self.view == ViewMode::Grid {
            self.walk(Self::step_right, true, w, cx);
        }
    }

    pub(super) fn select_page_up(
        &mut self,
        _: &SelectPageUp,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.walk(Self::step_page_up, true, w, cx);
    }

    pub(super) fn select_page_down(
        &mut self,
        _: &SelectPageDown,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.walk(Self::step_page_down, true, w, cx);
    }

    pub(super) fn select_home(&mut self, _: &SelectHome, w: &mut Window, cx: &mut Context<Self>) {
        self.walk(Self::step_home, true, w, cx);
    }

    pub(super) fn select_end(&mut self, _: &SelectEnd, w: &mut Window, cx: &mut Context<Self>) {
        self.walk(Self::step_end, true, w, cx);
    }

    pub(super) fn toggle_mark(&mut self, _: &ToggleMark, w: &mut Window, cx: &mut Context<Self>) {
        let Some(at) = self.active_cursor() else {
            return;
        };
        if let Some(scope) = self.scope() {
            scope.selection.toggle_at(scope.rows, at);
        }
        self.notice = None;
        self.walk(Self::step_down, false, w, cx);
        cx.notify();
    }

    pub(super) fn mark_all(&mut self, _: &MarkAll, _: &mut Window, cx: &mut Context<Self>) {
        let (rows, selection) = self.marks_mut();
        let sum = selection.summary(rows);
        if sum.sel_count == sum.total_files + sum.total_dirs {
            selection.deselect_all(rows);
        } else {
            selection.select_all(rows);
        }
        self.reset_anchor();
        cx.notify();
    }

    pub(super) fn open_entry(&mut self, _: &OpenEntry, _: &mut Window, cx: &mut Context<Self>) {
        if self.view == ViewMode::Columns {
            return self.col_open(cx);
        }
        if let Some(ix) = self.cursor {
            self.open_at(ix, cx);
        }
    }
}
