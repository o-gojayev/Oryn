use std::path::{Path, PathBuf};

use oryn_core::git::query::GitBlameLine;
use oryn_core::tools::repo::{self, DiffLine, FileCommit};

use super::git::diff_view;
use super::*;
use crate::theme::{mono_font, palette};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tab {
    History,
    Blame,
    Changes,
}

pub struct FileHistoryTool {
    file: Option<PathBuf>,
    target: String,
    problem: Option<String>,
    tab: Tab,
    history: Option<Result<Vec<FileCommit>, String>>,
    selected: Option<usize>,
    shown: Option<Result<Vec<DiffLine>, String>>,
    blame: Option<Result<Vec<GitBlameLine>, String>>,
    changes: Option<Result<Vec<DiffLine>, String>>,
    tasks: Vec<Task<()>>,
    shown_task: Option<Task<()>>,
    focus: FocusHandle,
}

impl EventEmitter<ToolEvent> for FileHistoryTool {}

impl FileHistoryTool {
    pub fn new(ctx: &ToolContext, cx: &mut Context<Self>) -> Self {
        let target = ctx
            .targets
            .first()
            .map(|p| p.display().to_string())
            .unwrap_or_default();
        let mut tool = Self {
            file: None,
            target,
            problem: None,
            tab: Tab::History,
            history: None,
            selected: None,
            shown: None,
            blame: None,
            changes: None,
            tasks: Vec::new(),
            shown_task: None,
            focus: cx.focus_handle(),
        };
        match ctx.targets.as_slice() {
            [file] if file.is_dir() => {
                tool.problem = Some("This is a folder. File History works on one file.".into())
            }
            [file] => tool.resolve(file.clone(), cx),
            _ => tool.problem = Some("Select one file to see its history.".into()),
        }
        tool
    }

    fn resolve(&mut self, file: PathBuf, cx: &mut Context<Self>) {
        let check = file.clone();
        self.load(
            cx,
            move || check_repo(&check),
            move |t, res, cx| match res {
                Ok(()) => {
                    t.file = Some(file);
                    t.show(Tab::History, cx);
                }
                Err(e) => t.problem = Some(e),
            },
        );
    }

    fn load<R: Send + 'static>(
        &mut self,
        cx: &mut Context<Self>,
        work: impl FnOnce() -> R + Send + 'static,
        done: impl FnOnce(&mut Self, R, &mut Context<Self>) + 'static,
    ) {
        let task = run_bg(cx, work, done);
        self.tasks.push(task);
    }

    fn show(&mut self, tab: Tab, cx: &mut Context<Self>) {
        self.tab = tab;
        if let Some(file) = self.file.clone() {
            match tab {
                Tab::History if self.history.is_none() => self.load(
                    cx,
                    move || repo::file_log(&file, 300),
                    |t, res, cx| {
                        if t.history.is_some() {
                            return;
                        }
                        let first = matches!(&res, Ok(log) if !log.is_empty());
                        t.history = Some(res);
                        if first {
                            t.select(0, cx);
                        }
                    },
                ),
                Tab::Blame if self.blame.is_none() => self.load(
                    cx,
                    move || repo::blame(&file),
                    |t, res, _| t.blame = Some(res),
                ),
                Tab::Changes if self.changes.is_none() => self.load(
                    cx,
                    move || repo::diff_head(&file),
                    |t, res, _| t.changes = Some(res),
                ),
                _ => {}
            }
        }
        cx.notify();
    }

    fn select(&mut self, ix: usize, cx: &mut Context<Self>) {
        let Some(file) = self.file.clone() else {
            return;
        };
        let Some(Ok(log)) = &self.history else {
            return;
        };
        let Some(commit) = log.get(ix) else {
            return;
        };
        let commit = commit.clone();
        self.selected = Some(ix);
        self.shown = None;
        self.shown_task = Some(run_bg(
            cx,
            move || repo::show_file_at(&file, &commit),
            |t, res, _| t.shown = Some(res),
        ));
        cx.notify();
    }

    fn history_body(&self, p: &Palette, cx: &mut Context<Self>) -> AnyElement {
        let log = match &self.history {
            None => return waiting(p),
            Some(Err(e)) => return failed(e, p),
            Some(Ok(log)) => log,
        };
        if log.is_empty() {
            return list_box(p)
                .id("file-history-empty")
                .debug_selector(|| "file-history-empty".to_string())
                .child(empty("file-clock", "No commit has changed this file.", p))
                .into_any_element();
        }
        let rows = log.iter().enumerate().map(|(ix, c)| {
            let selected = self.selected == Some(ix);
            div()
                .id(("file-history-commit", ix))
                .debug_selector(move || format!("file-history-commit-{ix}"))
                .flex()
                .flex_col()
                .gap(px(2.0))
                .px(px(12.0))
                .py(px(6.0))
                .border_b_1()
                .border_color(white_alpha(0.05))
                .cursor_pointer()
                .when(selected, |d| d.bg(with_alpha(p.accent, 0.18)))
                .when(!selected, |d| d.hover(|s| s.bg(white_alpha(0.05))))
                .on_click(cx.listener(move |this, _, _, cx| this.select(ix, cx)))
                .child(
                    div()
                        .text_size(px(12.0))
                        .text_color(p.text_strong)
                        .truncate()
                        .child(c.commit.subject.clone()),
                )
                .child(
                    div()
                        .flex()
                        .gap(px(8.0))
                        .text_size(px(11.0))
                        .text_color(p.text_muted)
                        .child(
                            div()
                                .font_family(mono_font())
                                .text_color(p.accent)
                                .child(c.commit.hash.clone()),
                        )
                        .child(format!("{}, {}", c.commit.author, c.commit.when)),
                )
        });
        let log_box = list_box(p).flex_none().w(px(320.0)).child(
            div()
                .id("file-history-log")
                .debug_selector(|| "file-history-log".to_string())
                .flex_1()
                .overflow_y_scroll()
                .children(rows),
        );
        let diff = match &self.shown {
            None => waiting(p),
            Some(Err(e)) => div()
                .id("file-history-diff-failed")
                .debug_selector(|| "file-history-diff-failed".to_string())
                .flex_1()
                .child(failed(e, p))
                .into_any_element(),
            Some(Ok(lines)) => list_box(p)
                .child(diff_view(lines, "file-history-diff", p))
                .into_any_element(),
        };
        div()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .flex()
            .gap(px(12.0))
            .child(log_box)
            .child(diff)
            .into_any_element()
    }

    fn blame_body(&self, p: &Palette) -> AnyElement {
        match &self.blame {
            None => waiting(p),
            Some(Err(e)) => failed(e, p),
            Some(Ok(lines)) => list_box(p)
                .child(
                    div()
                        .id("file-history-blame")
                        .debug_selector(|| "file-history-blame".to_string())
                        .flex_1()
                        .overflow_y_scroll()
                        .py(px(4.0))
                        .font_family(mono_font())
                        .text_size(px(12.0))
                        .children(lines.iter().map(|l| blame_row(l, p))),
                )
                .into_any_element(),
        }
    }

    fn changes_body(&self, p: &Palette) -> AnyElement {
        match &self.changes {
            None => waiting(p),
            Some(Err(e)) => failed(e, p),
            Some(Ok(lines)) if lines.is_empty() => list_box(p)
                .id("file-history-no-changes")
                .debug_selector(|| "file-history-no-changes".to_string())
                .child(empty(
                    "file-clock",
                    "This file matches HEAD. No changes.",
                    p,
                ))
                .into_any_element(),
            Some(Ok(lines)) => list_box(p)
                .child(diff_view(lines, "file-history-changes", p))
                .into_any_element(),
        }
    }

    #[cfg(test)]
    pub fn tab(&self) -> Tab {
        self.tab
    }

    #[cfg(test)]
    pub fn message(&self) -> Option<&str> {
        self.problem.as_deref().or(match self.tab {
            Tab::History => failure(&self.history),
            Tab::Blame => failure(&self.blame),
            Tab::Changes => failure(&self.changes),
        })
    }

    #[cfg(test)]
    pub fn commits(&self) -> &[FileCommit] {
        match &self.history {
            Some(Ok(v)) => v.as_slice(),
            _ => &[],
        }
    }

    #[cfg(test)]
    pub fn shown(&self) -> &[DiffLine] {
        match &self.shown {
            Some(Ok(v)) => v.as_slice(),
            _ => &[],
        }
    }

    #[cfg(test)]
    pub fn blame_lines(&self) -> &[GitBlameLine] {
        match &self.blame {
            Some(Ok(v)) => v.as_slice(),
            _ => &[],
        }
    }

    #[cfg(test)]
    pub fn changes(&self) -> &[DiffLine] {
        match &self.changes {
            Some(Ok(v)) => v.as_slice(),
            _ => &[],
        }
    }
}

fn check_repo(file: &Path) -> Result<(), String> {
    let dir = match file.parent() {
        Some(p) if !p.as_os_str().is_empty() => p,
        _ => Path::new("."),
    };
    if repo::root(dir).is_some() {
        return Ok(());
    }
    repo::run(dir, &["--version"])?;
    Err("This file isn't inside a Git repository.".into())
}

#[cfg(test)]
fn failure<T>(r: &Option<Result<T, String>>) -> Option<&str> {
    match r {
        Some(Err(e)) => Some(e.as_str()),
        _ => None,
    }
}

fn waiting(p: &Palette) -> AnyElement {
    list_box(p)
        .child(empty("file-clock", "Loading\u{2026}", p))
        .into_any_element()
}

fn failed(message: &str, p: &Palette) -> AnyElement {
    list_box(p)
        .child(empty("file-clock", message.to_string(), p))
        .into_any_element()
}

fn blame_row(l: &GitBlameLine, p: &Palette) -> Div {
    let uncommitted = l.commit_hash.chars().all(|c| c == '0');
    let hash = if uncommitted {
        "uncommitted".to_string()
    } else {
        l.commit_short.clone()
    };
    div()
        .flex()
        .gap(px(10.0))
        .px(px(12.0))
        .h(px(19.0))
        .items_center()
        .child(
            div()
                .w(px(84.0))
                .flex_none()
                .text_color(p.accent)
                .child(hash),
        )
        .child(
            div()
                .w(px(120.0))
                .flex_none()
                .truncate()
                .text_color(p.text_strong)
                .child(l.author.clone()),
        )
        .child(
            div()
                .w(px(84.0))
                .flex_none()
                .text_color(p.text_muted)
                .child(repo::ymd(l.author_time)),
        )
        .child(
            div()
                .w(px(40.0))
                .flex_none()
                .text_right()
                .text_color(p.text_dim)
                .child(l.line_num.to_string()),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .whitespace_nowrap()
                .text_color(p.text)
                .child(l.content.replace('\t', "    ")),
        )
}

fn tab_chip(
    id: &'static str,
    label: &'static str,
    tab: Tab,
    current: Tab,
    p: &Palette,
    cx: &mut Context<FileHistoryTool>,
) -> Stateful<Div> {
    chip(id, label, current == tab, p)
        .debug_selector(move || id.to_string())
        .on_click(cx.listener(move |this, _, _, cx| this.show(tab, cx)))
}

impl Focusable for FileHistoryTool {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for FileHistoryTool {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = palette(cx);
        if let Some(problem) = self.problem.clone() {
            return div()
                .track_focus(&self.focus)
                .size_full()
                .flex()
                .flex_col()
                .gap(px(12.0))
                .child(header("File History", self.target.clone(), &p))
                .child(
                    list_box(&p)
                        .id("file-history-problem")
                        .debug_selector(|| "file-history-problem".to_string())
                        .child(empty("file-clock", problem, &p)),
                )
                .into_any_element();
        }
        let body = match self.tab {
            Tab::History => self.history_body(&p, cx),
            Tab::Blame => self.blame_body(&p),
            Tab::Changes => self.changes_body(&p),
        };
        div()
            .track_focus(&self.focus)
            .size_full()
            .flex()
            .flex_col()
            .gap(px(12.0))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .child(div().flex_1().min_w_0().child(header(
                        "File History",
                        self.target.clone(),
                        &p,
                    )))
                    .child(tab_chip(
                        "file-history-tab-history",
                        "History",
                        Tab::History,
                        self.tab,
                        &p,
                        cx,
                    ))
                    .child(tab_chip(
                        "file-history-tab-blame",
                        "Blame",
                        Tab::Blame,
                        self.tab,
                        &p,
                        cx,
                    ))
                    .child(tab_chip(
                        "file-history-tab-changes",
                        "Changes",
                        Tab::Changes,
                        self.tab,
                        &p,
                        cx,
                    )),
            )
            .child(div().flex_1().min_h_0().flex().gap(px(12.0)).child(body))
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};
    use std::process::Command;

    use gpui_kit::{AppContext, Entity, TestAppContext};

    use super::{FileHistoryTool, Tab, check_repo};
    use crate::tools::ToolContext;

    fn context(targets: Vec<PathBuf>) -> ToolContext {
        ToolContext {
            dir: PathBuf::new(),
            other: PathBuf::new(),
            targets,
            tag: None,
        }
    }

    fn git(dir: &Path, args: &[&str]) {
        let out = Command::new("git")
            .args(args)
            .current_dir(dir)
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "git {args:?}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
    }

    fn repo_with_file(dir: &Path) -> PathBuf {
        git(dir, &["init", "-q", "-b", "main"]);
        git(dir, &["config", "user.name", "T"]);
        git(dir, &["config", "user.email", "t@example.com"]);
        git(dir, &["config", "commit.gpgsign", "false"]);
        let file = dir.join("notes.txt");
        std::fs::write(&file, "hello\n").unwrap();
        git(dir, &["add", "-A"]);
        git(dir, &["commit", "-q", "-m", "init"]);
        file
    }

    fn loaded(cx: &mut TestAppContext, file: &Path) -> Entity<FileHistoryTool> {
        let tool = cx.new(|cx| FileHistoryTool::new(&context(vec![file.to_path_buf()]), cx));
        cx.run_until_parked();
        tool
    }

    #[gpui_kit::test]
    fn two_targets_ask_for_one_file(cx: &mut TestAppContext) {
        let tool = cx.new(|cx| {
            FileHistoryTool::new(
                &context(vec![PathBuf::from("a.txt"), PathBuf::from("b.txt")]),
                cx,
            )
        });
        cx.update(|cx| {
            let t = tool.read(cx);
            assert_eq!(t.message(), Some("Select one file to see its history."));
            assert!(t.file.is_none());
        });
    }

    #[gpui_kit::test]
    fn show_without_a_file_switches_tab_and_loads_nothing(cx: &mut TestAppContext) {
        let tool = cx.new(|cx| FileHistoryTool::new(&context(Vec::new()), cx));
        tool.update(cx, |t, cx| t.show(Tab::Blame, cx));
        cx.run_until_parked();
        cx.update(|cx| {
            let t = tool.read(cx);
            assert_eq!(t.tab(), Tab::Blame);
            assert!(t.blame.is_none());
        });
    }

    #[gpui_kit::test]
    fn select_without_a_file_selects_nothing(cx: &mut TestAppContext) {
        let tool = cx.new(|cx| FileHistoryTool::new(&context(Vec::new()), cx));
        tool.update(cx, |t, cx| t.select(0, cx));
        cx.run_until_parked();
        cx.update(|cx| assert_eq!(tool.read(cx).selected, None));
    }

    #[gpui_kit::test]
    fn select_before_the_history_loads_selects_nothing(cx: &mut TestAppContext) {
        let tool = cx.new(|cx| FileHistoryTool::new(&context(Vec::new()), cx));
        tool.update(cx, |t, cx| {
            t.file = Some(PathBuf::from("notes.txt"));
            t.select(0, cx);
            assert_eq!(t.selected, None);
            assert!(t.shown_task.is_none());
        });
    }

    #[gpui_kit::test]
    fn select_past_the_last_commit_keeps_the_current_selection(cx: &mut TestAppContext) {
        let tmp = tempfile::tempdir().unwrap();
        let file = repo_with_file(tmp.path());
        let tool = loaded(cx, &file);
        tool.update(cx, |t, cx| t.select(99, cx));
        cx.run_until_parked();
        cx.update(|cx| {
            let t = tool.read(cx);
            assert_eq!(t.selected, Some(0));
            assert_eq!(t.commits().len(), 1);
            assert!(t.shown().iter().any(|l| l.text == "hello"));
        });
    }

    #[gpui_kit::test]
    fn history_requested_twice_before_it_loads_is_kept_once(cx: &mut TestAppContext) {
        let tmp = tempfile::tempdir().unwrap();
        let file = repo_with_file(tmp.path());
        let tool = cx.new(|cx| FileHistoryTool::new(&context(Vec::new()), cx));
        tool.update(cx, |t, cx| {
            t.file = Some(file.clone());
            t.show(Tab::History, cx);
            t.show(Tab::History, cx);
        });
        cx.run_until_parked();
        cx.update(|cx| {
            let t = tool.read(cx);
            assert_eq!(t.commits().len(), 1);
            assert_eq!(t.selected, Some(0));
        });
    }

    #[gpui_kit::test]
    fn a_commit_that_cannot_be_read_shows_the_error(cx: &mut TestAppContext) {
        let tmp = tempfile::tempdir().unwrap();
        let file = repo_with_file(tmp.path());
        let tool = loaded(cx, &file);
        tool.update(cx, |t, cx| {
            let mut gone = t.commits()[0].clone();
            gone.id = "0".repeat(40);
            t.history = Some(Ok(vec![gone]));
            t.select(0, cx);
        });
        cx.run_until_parked();
        cx.update(|cx| {
            let t = tool.read(cx);
            let e = t.shown.as_ref().and_then(|r| r.as_ref().err());
            assert!(e.is_some_and(|e| e.contains("bad object")), "{e:?}");
            assert!(t.shown().is_empty());
        });
    }

    #[gpui_kit::test]
    fn a_tool_without_data_exposes_empty_views(cx: &mut TestAppContext) {
        let tool = cx.new(|cx| FileHistoryTool::new(&context(Vec::new()), cx));
        cx.update(|cx| {
            let t = tool.read(cx);
            assert!(t.commits().is_empty());
            assert!(t.shown().is_empty());
            assert!(t.blame_lines().is_empty());
            assert!(t.changes().is_empty());
        });
    }

    #[test]
    fn a_bare_file_name_is_checked_in_the_current_folder() {
        assert_eq!(
            check_repo(Path::new("notes.txt")),
            check_repo(Path::new("./notes.txt"))
        );
    }
}
