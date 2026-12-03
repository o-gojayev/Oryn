use std::path::{Path, PathBuf};

use gpui_kit::*;
use oryn_core::links::{link_name, link_target, make_link};
use oryn_core::undo::Change;

use super::Workspace;
use crate::actions::*;

const NOT_A_LINK: &str = "This item is not a link.";
const NO_LINKS_THERE: &str =
    "The other pane is inside an archive or on a server, so a link can't be made there.";

fn plural(count: usize) -> String {
    match count {
        1 => "1 link".into(),
        n => format!("{n} links"),
    }
}

fn leaf(path: &Path) -> String {
    path.file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned()
}

impl Workspace {
    pub(super) fn make_link(&mut self, _: &MakeLink, _: &mut Window, cx: &mut Context<Self>) {
        if self.read_only(cx) {
            return;
        }
        let other = self.other_pane().read(cx);
        if other.in_remote() || other.in_archive() {
            return self.report(NO_LINKS_THERE.into(), cx);
        }
        let Some(sources) = self.sources(cx) else {
            return;
        };
        let dir = self.other_dir(cx);
        let mut changes = Vec::new();
        let mut failure = None;
        for src in &sources {
            let target = std::path::absolute(src).unwrap_or_else(|_| src.clone());
            let name = link_name(&leaf(src), src.is_dir(), |n| {
                dir.join(n).symlink_metadata().is_ok()
            });
            let link = dir.join(name);
            match make_link(&target, &link) {
                Ok(()) => changes.extend(Change::linked(&target, &link)),
                Err(e) => {
                    failure = Some(e);
                    break;
                }
            }
        }
        let made = changes.len();
        if made > 0 {
            self.record_changes(format!("Make {}", plural(made)), changes);
            self.refresh_all(None, cx);
        }
        let text = failure.unwrap_or_else(|| format!("Made {}", plural(made)));
        self.report(text, cx);
    }

    pub(super) fn show_link_target(
        &mut self,
        _: &ShowLinkTarget,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(sources) = self.sources(cx) else {
            return;
        };
        let target: Option<(PathBuf, bool)> = sources.iter().find_map(|s| link_target(s));
        match target {
            None => self.report(NOT_A_LINK.into(), cx),
            Some((target, false)) => self.report(
                format!(
                    "The link target \u{201c}{}\u{201d} is gone.",
                    target.display()
                ),
                cx,
            ),
            Some((target, true)) => {
                let pane = self.active_pane().clone();
                pane.update(cx, |p, cx| p.reveal(&target, cx));
            }
        }
    }
}
