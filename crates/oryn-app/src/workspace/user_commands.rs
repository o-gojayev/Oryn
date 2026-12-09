use std::time::Duration;

use gpui_kit::component::input::InputState;
use gpui_kit::*;
use oryn_core::user_commands::Place;

use super::Workspace;
use crate::actions::RunCommand;
use crate::keys;
use crate::tools::{input, value};

pub(crate) const RUN_ICON: &str = "play";
const BLOCKED: &str = "Commands can't run inside an archive or on a server.";
#[cfg(not(test))]
const WAIT: Duration = Duration::from_secs(2);
#[cfg(test)]
const WAIT: Duration = Duration::from_secs(60);

pub(super) struct CommandEdit {
    pub(super) index: Option<usize>,
    pub(super) name: Entity<InputState>,
    pub(super) line: Entity<InputState>,
    pub(super) error: Option<String>,
}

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

    pub(super) fn edit_command(
        &mut self,
        index: Option<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let name = input("Name, like Zip selection", window, cx, Self::save_command);
        let line = input(
            "Command, like zip -r archive.zip %s",
            window,
            cx,
            Self::save_command,
        );
        if let Some(command) = index.map(|i| &self.commands.list[i]) {
            let (text, words) = (command.name.clone(), command.line());
            name.update(cx, |s, cx| s.set_value(text, window, cx));
            line.update(cx, |s, cx| s.set_value(words, window, cx));
        }
        let first = name.clone();
        cx.defer_in(window, move |_, window, cx| {
            first.update(cx, |s, cx| s.focus(window, cx));
        });
        self.command_edit = Some(CommandEdit {
            index,
            name,
            line,
            error: None,
        });
        cx.notify();
    }

    pub(super) fn close_command_edit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.command_edit = None;
        if let Some(f) = &self.settings_open {
            window.focus(f, cx);
        }
        cx.notify();
    }

    pub(super) fn save_command(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(edit) = &mut self.command_edit {
            let old = edit
                .index
                .map(|i| keys::run_key(&self.commands.list[i].name));
            let (name, line) = (value(&edit.name, cx), value(&edit.line, cx));
            match self.commands.put(edit.index, &name, &line) {
                Err(e) => edit.error = Some(e),
                Ok(ix) => {
                    let new = keys::run_key(&self.commands.list[ix].name);
                    self.commands.save();
                    self.close_command_edit(window, cx);
                    if let Some(old) = old.filter(|old| *old != new && keys::is_custom(old, cx)) {
                        keys::change(cx, |s| {
                            let strokes = s.remove(&old).unwrap_or_default();
                            s.insert(new, strokes);
                        });
                    }
                }
            }
        }
        cx.notify();
    }

    #[cfg(test)]
    pub fn command_error(&self) -> Option<String> {
        self.command_edit.as_ref()?.error.clone()
    }

    pub(super) fn remove_command(
        &mut self,
        ix: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let key = keys::run_key(&self.commands.list[ix].name);
        self.commands.remove(ix);
        self.commands.save();
        self.close_command_edit(window, cx);
        if keys::is_custom(&key, cx) {
            keys::change(cx, |s| {
                s.remove(&key);
            });
        }
    }
}
