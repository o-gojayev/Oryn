use std::path::PathBuf;
use std::time::SystemTime;

use gpui_kit::*;
use oryn_core::set_date;

use super::Workspace;
use super::dialog::{Dialog, count};
use crate::actions::*;

impl Workspace {
    pub(super) fn set_date(&mut self, _: &SetDate, window: &mut Window, cx: &mut Context<Self>) {
        if self.read_only(cx) {
            return;
        }
        let Some(sources) = self.sources(cx) else {
            return;
        };
        let value = self.cursor_date(cx);
        self.open_dialog(Dialog::SetDate { sources }, &value, window, cx);
    }

    fn cursor_date(&self, cx: &App) -> String {
        let pane = self.active_pane().read(cx);
        pane.cursor_entry()
            .and_then(|(name, _)| set_date::modified(&pane.op_dir().join(name)).ok())
            .map(set_date::show_local)
            .unwrap_or_default()
    }

    pub(super) fn set_dates(
        &mut self,
        sources: Vec<PathBuf>,
        time: SystemTime,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (changes, failed) = set_date::set_all(&sources, time);
        let made = sources.len() - failed.len();
        self.record_changes(
            format!("Set Modified Date of {}", count(changes.len())),
            changes,
        );
        self.close_prompt(window, cx);
        self.refresh_all(None, cx);
        let text = match (failed.is_empty(), made) {
            (true, _) => format!("Set the date of {}.", count(made)),
            (false, 0) => failed.join(" "),
            (false, _) => format!("{} {} got the date.", failed.join(" "), count(made)),
        };
        self.report(text, cx);
    }
}
