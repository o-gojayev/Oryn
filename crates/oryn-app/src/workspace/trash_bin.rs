use oryn_core::trash_view::{self, OnClash, TrashEntry};

use super::Workspace;
use super::dialog::{Choice, Dialog};
use crate::tools::trash::TrashTool;
use gpui_kit::*;

impl Workspace {
    fn trash_tool_entity(&self) -> Option<Entity<TrashTool>> {
        self.tool.as_ref()?.view::<TrashTool>()
    }

    pub(super) fn ask_restore(
        &mut self,
        entries: Vec<TrashEntry>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let names = trash_view::clashes(&entries);
        if names.is_empty() {
            return self.restore_chosen(entries, Choice::Skip, window, cx);
        }
        self.open_dialog(Dialog::TrashClash { entries, names }, "", window, cx);
    }

    pub(super) fn ask_purge(
        &mut self,
        entries: Vec<TrashEntry>,
        all: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_dialog(Dialog::TrashPurge { entries, all }, "", window, cx);
    }

    pub(super) fn restore_chosen(
        &mut self,
        entries: Vec<TrashEntry>,
        choice: Choice,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let policy = match choice {
            Choice::Overwrite => OnClash::Replace,
            Choice::Skip => OnClash::Skip,
            _ => OnClash::KeepBoth,
        };
        self.trash_work(
            move || trash_view::restore(&entries, policy).map(|n| format!("Restored {n}")),
            window,
            cx,
        );
    }

    pub(super) fn purge_chosen(
        &mut self,
        entries: Vec<TrashEntry>,
        all: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let count = entries.len();
        self.trash_work(
            move || {
                if all {
                    trash_view::empty()
                } else {
                    trash_view::purge(&entries)
                }
                .map(|()| format!("Deleted {count}"))
            },
            window,
            cx,
        );
    }

    fn trash_work(
        &mut self,
        work: impl FnOnce() -> Result<String, String> + Send + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.close_prompt(window, cx);
        self.trash_tool_entity()
            .map(|tool| tool.update(cx, |t, cx| t.busy(cx)))
            .unwrap_or_default();
        let task = cx.background_spawn(async move { work() });
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            let _ = this.update_in(cx, |ws, window, cx| ws.finish_trash(result, window, cx));
        })
        .detach();
    }

    fn finish_trash(
        &mut self,
        result: Result<String, String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.refresh_all(None, cx);
        self.trash_tool_entity()
            .map(|tool| {
                let focus = tool.read(cx).focus.clone();
                window.focus(&focus, cx);
                tool.update(cx, |t, cx| match result {
                    Ok(text) => t.done(text, cx),
                    Err(e) => t.fail(e, cx),
                });
            })
            .unwrap_or_default();
    }
}
