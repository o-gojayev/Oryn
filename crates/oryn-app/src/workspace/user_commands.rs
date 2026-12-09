use std::time::Duration;

use gpui_kit::*;
use oryn_core::user_commands::Place;

use super::Workspace;
use crate::actions::RunCommand;

pub(crate) const RUN_ICON: &str = "play";
const BLOCKED: &str = "Commands can't run inside an archive or on a server.";
#[cfg(not(test))]
const WAIT: Duration = Duration::from_secs(2);
#[cfg(test)]
const WAIT: Duration = Duration::from_secs(60);

pub(crate) fn run_label(name: &str) -> String {
    format!("Run: {name}")
}

impl Workspace {
    pub(super) fn command_blocked(&self, cx: &App) -> Option<&'static str> {
        let pane = self.active_pane().read(cx);
        (pane.in_archive() || pane.in_remote()).then_some(BLOCKED)
    }

    pub(super) fn run_command(&mut self, run: &RunCommand, _: &mut Window, cx: &mut Context<Self>) {
        let Some(command) = self.commands.list.iter().find(|c| c.name == run.0).cloned() else {
            return;
        };
        if let Some(reason) = self.command_blocked(cx) {
            return self.report(reason.into(), cx);
        }
        let pane = self.active_pane().read(cx);
        let other = self.other_pane().read(cx);
        let dir = pane.op_dir();
        let place = Place {
            file: pane.cursor_entry().map(|(name, _)| dir.join(name)),
            selected: pane.targets(),
            other: (!other.in_archive() && !other.in_remote()).then(|| other.op_dir()),
            dir,
        };
        let task = cx.background_spawn(async move { command.run(&place, WAIT) });
        cx.spawn(async move |this, cx| {
            if let Err(text) = task.await {
                this.update(cx, |this, cx| this.report(text, cx)).ok();
            }
        })
        .detach();
    }
}
