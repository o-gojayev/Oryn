use std::time::Duration;

use gpui_kit::component::input::InputState;
use gpui_kit::*;
use oryn_core::user_commands::{Place, Running};

use super::Workspace;
use crate::actions::{RunCommand, StopCommand};
use crate::keys;
use crate::tools::{input, value};

pub(crate) const RUN_ICON: &str = "play";
pub(crate) const STOP_ICON: &str = "square";
const BLOCKED: &str = "Commands can't run inside an archive or on a server.";
pub(crate) const POLL: Duration = Duration::from_millis(100);

pub(super) struct CommandEdit {
    pub(super) index: Option<usize>,
    pub(super) name: Entity<InputState>,
    pub(super) line: Entity<InputState>,
    pub(super) error: Option<String>,
}

pub(crate) fn run_label(name: &str) -> String {
    format!("Run: {name}")
}

pub(crate) fn stop_label(name: &str) -> String {
    format!("Stop: {name}")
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
        match command.start(&place) {
            Err(text) => self.report(text, cx),
            Ok(running) => {
                let id = self.next_run;
                self.next_run += 1;
                self.running.push((id, running));
                self.watch_command(id, cx);
            }
        }
    }

    fn watch_command(&self, id: u64, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| -> Option<()> {
            let running = loop {
                cx.background_executor().timer(POLL).await;
                if let Some(running) = this.update(cx, |this, _| this.take_ended(id)).ok()? {
                    break running;
                }
            };
            let text = cx.background_spawn(async move { running.finish() }).await;
            this.update(cx, |this, cx| match text {
                Some(text) => this.report(text, cx),
                None => cx.notify(),
            })
            .ok()
        })
        .detach();
    }

    fn take_ended(&mut self, id: u64) -> Option<Running> {
        let ix = self.running.iter().position(|(i, _)| *i == id)?;
        self.running[ix]
            .1
            .ended()
            .then(|| self.running.remove(ix).1)
    }

    pub(super) fn running_rows(&self) -> Vec<(u64, String)> {
        let names: Vec<&str> = self.running.iter().map(|(_, r)| r.name()).collect();
        names
            .iter()
            .enumerate()
            .map(|(ix, name)| {
                let same = names.iter().filter(|n| *n == name).count();
                let nth = names[..=ix].iter().filter(|n| *n == name).count();
                let label = match same {
                    1 => name.to_string(),
                    _ => format!("{name} ({nth})"),
                };
                (self.running[ix].0, label)
            })
            .collect()
    }

    pub(super) fn stop_command(
        &mut self,
        stop: &StopCommand,
        _: &mut Window,
        _: &mut Context<Self>,
    ) {
        if let Some((_, running)) = self.running.iter_mut().find(|(id, _)| *id == stop.0) {
            running.stop();
        }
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
        self.settings_open.iter().for_each(|f| window.focus(f, cx));
        cx.notify();
    }

    pub(super) fn save_command(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.put_command(window, cx);
        cx.notify();
    }

    fn put_command(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<()> {
        let edit = self.command_edit.as_mut()?;
        let old = edit
            .index
            .map(|i| keys::run_key(&self.commands.list[i].name));
        let (name, line) = (value(&edit.name, cx), value(&edit.line, cx));
        let mut next = self.commands.clone();
        let ix = self
            .commands_locked
            .clone()
            .map_or(Ok(()), Err)
            .and_then(|()| next.put(edit.index, &name, &line))
            .and_then(|ix| next.save().map(|()| ix))
            .map_err(|e| edit.error = Some(e))
            .ok()?;
        self.commands = next;
        let new = keys::run_key(&self.commands.list[ix].name);
        self.close_command_edit(window, cx);
        let old = old.filter(|old| *old != new && keys::is_custom(old, cx))?;
        keys::change(cx, |s| {
            let strokes = s.remove(&old).unwrap_or_default();
            s.insert(new, strokes);
        });
        Some(())
    }

    #[cfg(test)]
    pub fn running_commands(&self) -> Vec<String> {
        self.running
            .iter()
            .map(|(_, r)| r.name().to_string())
            .collect()
    }

    #[cfg(test)]
    pub fn running_ids(&self) -> Vec<u64> {
        self.running_rows().into_iter().map(|(id, _)| id).collect()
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
        let mut next = self.commands.clone();
        next.remove(ix);
        if let Err(text) = next.save() {
            return self.report(text, cx);
        }
        self.commands = next;
        self.close_command_edit(window, cx);
        if keys::is_custom(&key, cx) {
            keys::change(cx, |s| {
                s.remove(&key);
            });
        }
    }
}
