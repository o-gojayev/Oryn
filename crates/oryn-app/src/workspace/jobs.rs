use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;

use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::scale::px;
use oryn_core::batch::{self, BatchKind, BatchReport, Progress, RetryItem};
use oryn_core::format::{fmt_duration, fmt_size};
use oryn_core::group_folder::{Grouped, group_into_folder};
use oryn_core::job_queue::{DriveKey, JobId, job_drive};
use oryn_core::plain_error::plain_error;
use oryn_core::services::fs_transfer::sink::ProgressSink;
use oryn_core::services::fs_transfer::{OverwritePolicy, copy};
use oryn_core::services::remote::{mount, transfer};
use oryn_core::services::zip_lock::{self, Cipher, Locked, ZipLock};
use oryn_core::ui::rename::duplicate_name;
use oryn_core::undo::{Change, Journal};

use super::Workspace;
use super::dialog::{Dialog, Unlocked};
use super::extras::SERVER_FOLDER_NO_CHANGES;
use super::pack::PACK_CHOICES;
use crate::actions::*;
use crate::theme::{Palette, black_alpha};
use oryn_core::services::archive_format::Packing;

const SERVER_BETWEEN_COPY: &str = "Copying between server folders is not supported yet.";
const SERVER_ARCHIVE_UPLOAD: &str = "Extract the files first to copy them to a server.";
const ARCHIVE_ONLY_COPY: &str = "Files inside an archive can only be copied out.";

fn name_of(path: &std::path::Path) -> String {
    path.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default()
}

pub(super) fn items(n: usize) -> String {
    if n == 1 {
        "1 item".into()
    } else {
        format!("{n} items")
    }
}

fn history_label(kind: BatchKind, n: usize) -> String {
    let noun = match kind {
        BatchKind::Copy => "Copy",
        BatchKind::Move => "Move",
        _ => "Move to Trash",
    };
    format!("{noun} of {}", items(n))
}

fn copy_out_of_archive(
    sources: &[PathBuf],
    dest: &std::path::Path,
    policy: OverwritePolicy,
    renames: &[(PathBuf, String)],
    p: &Progress,
) -> (BatchReport, Vec<PathBuf>) {
    use oryn_core::vfs::{VfsRouter, VirtualFileSystem};
    let router = VfsRouter::new();
    let mut report = BatchReport::default();
    let mut landed = Vec::new();
    p.total.store(sources.len() as u64, Ordering::Relaxed);
    for src in sources {
        p.wait_if_paused();
        if p.is_cancelled() {
            report.cancelled = true;
            break;
        }
        let name = src
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        let target_name = renames
            .iter()
            .find(|(path, _)| path == src)
            .map_or_else(|| name.clone(), |(_, new)| new.clone());
        let target = batch::destination(dest, src, &target_name, policy);
        let overwrite = !policy.keeps_existing();
        let existed = target.symlink_metadata().is_ok();
        let kept = !overwrite && existed;
        let result = if super::dialog::virtual_dir(src) {
            router
                .copy_dir_out_counted(&src.to_string_lossy(), &target, overwrite, &|| {
                    p.is_cancelled()
                })
                .map(|count| count.kept)
        } else if kept {
            Ok(1)
        } else {
            router
                .extract_to_with(&src.to_string_lossy(), &target, &|| p.is_cancelled())
                .map(|()| 0)
        };
        if p.is_cancelled() {
            report.cancelled = true;
            break;
        }
        match result {
            Ok(0) => {
                report.done += 1;
                landed.push(src.clone());
            }
            Ok(kept) => report.skipped += kept,
            Err(e) => {
                if let Some(locked) = e.downcast_ref::<Locked>() {
                    if !existed {
                        let _ = std::fs::remove_dir_all(&target);
                    }
                    report.retry.push(RetryItem {
                        src: src.clone(),
                        dst: target,
                    });
                    report.locked.get_or_insert_with(|| locked.clone());
                }
                report.failed.push((name, e.to_string()))
            }
        }
    }
    (report, landed)
}

fn retry_job(
    kind: BatchKind,
    retry: &[RetryItem],
    policy: OverwritePolicy,
    p: &Progress,
) -> BatchReport {
    match retry.first() {
        Some(first) if oryn_core::vfs::is_virtual(&first.src) => {
            let sources: Vec<PathBuf> = retry.iter().map(|item| item.src.clone()).collect();
            let renames: Vec<(PathBuf, String)> = retry
                .iter()
                .map(|item| (item.src.clone(), name_of(&item.dst)))
                .collect();
            let dest = first.dst.parent().unwrap_or(&first.dst);
            copy_out_job(kind, &sources, dest, policy, &renames, p)
        }
        _ => batch::retry(kind, retry, policy, p),
    }
}

fn copy_out_job(
    kind: BatchKind,
    sources: &[PathBuf],
    dest: &std::path::Path,
    policy: OverwritePolicy,
    renames: &[(PathBuf, String)],
    p: &Progress,
) -> BatchReport {
    let (mut report, landed) = copy_out_of_archive(sources, dest, policy, renames, p);
    if kind == BatchKind::Move {
        for src in &landed {
            let Some((id, remote)) = mount::parse(src) else {
                continue;
            };
            let name = name_of(src);
            for (_, err) in transfer::remove(&id, &[remote]) {
                report.failed.push((name.clone(), err));
            }
        }
    }
    report
}

fn upload_job(
    kind: BatchKind,
    id: &str,
    dir: &str,
    sources: &[PathBuf],
    policy: OverwritePolicy,
    renames: &[(PathBuf, String)],
    p: &dyn ProgressSink,
) -> BatchReport {
    let outcome = transfer::upload(id, sources, dir, policy, renames, p);
    let mut report = outcome.report;
    if kind == BatchKind::Move {
        for sent in &outcome.sent {
            for err in sent.remove() {
                report.failed.push((name_of(&sent.item), err));
            }
        }
    }
    report
}

#[derive(Clone)]
pub struct Target {
    key: DriveKey,
    subject: String,
    destination: String,
    paths: Vec<PathBuf>,
    cut: Option<Vec<PathBuf>>,
}

pub(super) fn target_of(dest: Option<&std::path::Path>, sources: &[PathBuf]) -> Target {
    Target {
        cut: None,
        key: job_drive(dest, sources),
        subject: match sources {
            [only] => name_of(only),
            many => items(many.len()),
        },
        destination: dest
            .map(|d| d.to_string_lossy().into_owned())
            .unwrap_or_default(),
        paths: dest
            .into_iter()
            .chain(sources.iter().map(|s| s.as_path()))
            .map(PathBuf::from)
            .collect(),
    }
}

type Work = Box<dyn FnOnce(&Progress) -> BatchReport + Send>;

pub struct Queued {
    label: String,
    kind: BatchKind,
    policy: OverwritePolicy,
    target: Target,
    retrying: bool,
    work: Work,
}

pub struct Job {
    id: JobId,
    label: String,
    text: String,
    paths: Vec<PathBuf>,
    cut: Option<Vec<PathBuf>>,
    key: DriveKey,
    progress: Arc<Progress>,
}

#[cfg(test)]
static HELD: parking_lot::Mutex<
    std::collections::VecDeque<futures::channel::oneshot::Receiver<()>>,
> = parking_lot::Mutex::new(std::collections::VecDeque::new());

#[cfg(test)]
pub fn hold_next_job() -> futures::channel::oneshot::Sender<()> {
    let (release, gate) = futures::channel::oneshot::channel();
    HELD.lock().push_back(gate);
    release
}

#[cfg(test)]
async fn hold_job() {
    let gate = HELD.lock().pop_front();
    if let Some(gate) = gate {
        let _ = gate.await;
    }
}

#[cfg(test)]
type AfterJob = Box<dyn FnOnce() + Send>;

#[cfg(test)]
static AFTER: parking_lot::Mutex<Option<AfterJob>> = parking_lot::Mutex::new(None);

#[cfg(test)]
pub fn after_next_job(run: impl FnOnce() + Send + 'static) {
    *AFTER.lock() = Some(Box::new(run));
}

#[cfg(test)]
fn job_ended() {
    let run = AFTER.lock().take();
    if let Some(run) = run {
        run();
    }
}

const SHOWN_FAILURES: usize = 50;

pub struct Failed {
    id: JobId,
    kind: BatchKind,
    policy: OverwritePolicy,
    target: Target,
    items: Vec<(String, String)>,
    retry: Vec<RetryItem>,
    verify: bool,
}

pub struct JobView {
    pub title: String,
    pub file: String,
    pub bytes: String,
    pub speed: Option<String>,
    pub eta: Option<String>,
    pub paused: bool,
}

fn job_view(label: &str, progress: &Progress) -> JobView {
    let paused = progress.is_paused();
    let done = progress.done.load(Ordering::Relaxed);
    let total = progress.total.load(Ordering::Relaxed);
    let bytes_total = progress.bytes_total.load(Ordering::Relaxed);
    let title = if paused {
        "Paused".to_string()
    } else if progress.is_verifying() {
        "Verifying".to_string()
    } else {
        format!("{label}\u{2026}")
    };
    let bytes = if bytes_total > 0 {
        format!(
            "{} of {}",
            fmt_size(Some(progress.bytes_done().min(bytes_total))),
            fmt_size(Some(bytes_total))
        )
    } else {
        format!("{done} of {total}")
    };
    let moving = bytes_total > 0 && !paused;
    JobView {
        title,
        file: progress.current.lock().clone(),
        bytes,
        speed: progress
            .speed()
            .filter(|_| moving)
            .map(|s| format!("{}/s", fmt_size(Some(s)))),
        eta: progress
            .time_left()
            .filter(|_| moving)
            .map(|left| format!("{} left", fmt_duration(left))),
        paused,
    }
}

fn job_text(label: &str, target: &Target) -> String {
    let Target {
        subject,
        destination,
        ..
    } = target;
    if destination.is_empty() {
        format!("{label} {subject}")
    } else {
        format!("{label} {subject} to {destination}")
    }
}

fn queue_text(queued: &Queued) -> String {
    job_text(&queued.label, &queued.target)
}

fn failed_selector(index: usize, base: &str) -> String {
    if index == 0 {
        base.to_string()
    } else {
        format!("{base}-{index}")
    }
}

fn job_selector(index: usize, suffix: &str) -> String {
    if index == 0 {
        format!("job-{suffix}")
    } else {
        format!("job-{index}-{suffix}")
    }
}

fn pill(p: &Palette, id: String, label: &'static str, dim: bool) -> Stateful<Div> {
    let selector = id.clone();
    div()
        .id(SharedString::from(id))
        .debug_selector(move || selector.clone())
        .role(Role::Button)
        .aria_label(label)
        .px(px(10.0))
        .py(px(3.0))
        .rounded(px(6.0))
        .text_size(px(12.0))
        .bg(p.ink(0.08))
        .border_1()
        .border_color(p.ink(0.1))
        .text_color(p.text_sidebar)
        .cursor_pointer()
        .hover(|s| s.bg(p.ink(0.14)))
        .when(dim, |d| d.opacity(0.5))
        .child(label)
}

fn failure_lines(items: &[(String, String)]) -> Vec<String> {
    let mut lines: Vec<String> = items
        .iter()
        .take(SHOWN_FAILURES)
        .map(|(name, error)| format!("{name}: {}", plain_error(error)))
        .collect();
    if items.len() > SHOWN_FAILURES {
        lines.push(format!("and {} more", items.len() - SHOWN_FAILURES));
    }
    lines
}

impl Workspace {
    pub(super) fn refresh_all(&mut self, focus: Option<&str>, cx: &mut Context<Self>) {
        let active = self.active;
        for side in 0..2 {
            let pane = self.pane(side).clone();
            let f = if side == active { focus } else { None };
            pane.update(cx, |p, cx| p.refresh(f, cx));
        }
    }

    pub(super) fn notify_active(&mut self, text: String, cx: &mut Context<Self>) {
        self.active_pane()
            .clone()
            .update(cx, |p, cx| p.report(text, cx));
    }

    pub(super) fn job_paths(&self) -> Vec<(String, Vec<PathBuf>)> {
        let running = self.jobs.iter().map(|j| (j.text.clone(), j.paths.clone()));
        let waiting = self
            .queue
            .waiting()
            .into_iter()
            .map(|(_, q)| (queue_text(q), q.target.paths.clone()));
        running.chain(waiting).collect()
    }

    pub(super) fn has_jobs(&self) -> bool {
        !self.jobs.is_empty() || !self.queue.is_empty()
    }

    pub(super) fn request_quit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.quitting || matches!(self.dialog, Some(Dialog::Quit { .. })) {
            return;
        }
        if self.has_jobs() {
            let jobs = self.job_paths().len();
            self.open_dialog(Dialog::Quit { jobs }, "", window, cx);
        } else {
            self.quit_app(cx);
        }
    }

    pub(super) fn close_requested(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.has_jobs() {
            self.request_quit(window, cx);
            false
        } else {
            true
        }
    }

    pub(super) fn quit_anyway(&mut self, cx: &mut Context<Self>) {
        self.quitting = true;
        let waiting: Vec<_> = self.queue.waiting().into_iter().map(|(id, _)| id).collect();
        for id in waiting {
            self.queue.cancel(id);
        }
        for job in &self.jobs {
            job.progress.cancel();
        }
        self.quit_if_idle(cx);
    }

    pub(super) fn quit_if_idle(&mut self, cx: &mut Context<Self>) {
        if self.quitting && self.jobs.is_empty() {
            self.quit_app(cx);
        }
    }

    fn quit_app(&mut self, cx: &mut App) {
        #[cfg(test)]
        {
            self.quit_asked = true;
        }
        cx.quit();
    }

    fn busy(&mut self, cx: &mut Context<Self>) -> bool {
        if self.has_jobs() || self.grouping || self.history.is_some() {
            self.notify_active("Wait for the current operation to finish.".into(), cx);
            return true;
        }
        false
    }

    fn take_failed(&mut self, id: JobId) -> Vec<Failed> {
        let (mine, rest) = std::mem::take(&mut self.failed)
            .into_iter()
            .partition(|f| f.id == id);
        self.failed = rest;
        mine
    }

    pub(super) fn retry_failed(&mut self, id: JobId, cx: &mut Context<Self>) {
        for Failed {
            kind,
            policy,
            target,
            retry,
            verify,
            ..
        } in self.take_failed(id)
        {
            self.enqueue(
                kind.verb().into(),
                kind,
                policy,
                target,
                true,
                move |p| {
                    if verify {
                        p.set_verify(true);
                    }
                    retry_job(kind, &retry, policy, p)
                },
                cx,
            );
        }
    }

    pub(super) fn skip_failed(&mut self, id: JobId, cx: &mut Context<Self>) {
        self.take_failed(id);
        cx.notify();
    }

    #[cfg(test)]
    pub fn job_view_for_test(&self) -> Option<JobView> {
        let job = self.jobs.first()?;
        Some(job_view(&job.label, &job.progress))
    }

    #[cfg(test)]
    pub fn start_batch_for_test(
        &mut self,
        kind: BatchKind,
        sources: Vec<PathBuf>,
        cx: &mut Context<Self>,
    ) {
        self.start_batch(kind, sources, None, OverwritePolicy::Overwrite, cx);
    }

    #[cfg(test)]
    pub fn waiting_for_test(&self) -> Vec<String> {
        self.queue
            .waiting()
            .into_iter()
            .map(|(_, q)| queue_text(q))
            .collect()
    }

    #[cfg(test)]
    pub fn quit_for_test(&self) -> bool {
        self.quit_asked
    }

    #[cfg(test)]
    pub fn quit_jobs_for_test(&self) -> Option<usize> {
        match &self.dialog {
            Some(Dialog::Quit { jobs }) => Some(*jobs),
            _ => None,
        }
    }

    #[cfg(test)]
    pub fn running_for_test(&self) -> usize {
        self.jobs.len()
    }

    #[cfg(test)]
    pub fn job_progress_for_test(&self) -> Option<Arc<Progress>> {
        self.jobs.first().map(|j| j.progress.clone())
    }

    #[cfg(test)]
    pub fn failed_lines_for_test(&self) -> Option<Vec<String>> {
        self.failed.first().map(|f| failure_lines(&f.items))
    }

    #[cfg(test)]
    pub fn failed_groups_for_test(&self) -> Vec<Vec<String>> {
        self.failed
            .iter()
            .map(|f| failure_lines(&f.items))
            .collect()
    }

    pub(super) fn record(&mut self, label: String, change: Option<Change>) {
        self.record_changes(label, change.into_iter().collect());
    }

    pub(crate) fn undo_label(&self) -> Option<&str> {
        self.journal.undo_label()
    }

    pub(crate) fn redo_label(&self) -> Option<&str> {
        self.journal.redo_label()
    }

    pub(super) fn undo(&mut self, _: &Undo, _: &mut Window, cx: &mut Context<Self>) {
        if self.busy(cx) {
            return;
        }
        let moves = self.journal.undo_moves();
        self.run_history(moves, Journal::undo, cx);
    }

    pub(super) fn redo(&mut self, _: &Redo, _: &mut Window, cx: &mut Context<Self>) {
        if self.busy(cx) {
            return;
        }
        let moves = self.journal.redo_moves();
        self.run_history(moves, Journal::redo, cx);
    }

    fn run_history(
        &mut self,
        moves: Vec<(PathBuf, PathBuf)>,
        step: fn(&mut Journal) -> Result<String, String>,
        cx: &mut Context<Self>,
    ) {
        let mut journal = std::mem::take(&mut self.journal);
        self.history = Some(Vec::new());
        let task = cx.background_spawn(async move {
            #[cfg(test)]
            hold_job().await;
            let result = step(&mut journal);
            (journal, result)
        });
        cx.spawn(async move |this, cx| {
            let (journal, result) = task.await;
            let _ = this.update(cx, |ws, cx| {
                ws.journal = journal;
                for (label, changes) in ws.history.take().unwrap_or_default() {
                    ws.journal.record(label, changes);
                }
                ws.finish_history(result, &moves, cx);
            });
        })
        .detach();
    }

    fn finish_history(
        &mut self,
        result: Result<String, String>,
        moves: &[(PathBuf, PathBuf)],
        cx: &mut Context<Self>,
    ) {
        let text = match result {
            Ok(text) => {
                self.tags_follow(moves);
                text
            }
            Err(text) => {
                let committed = self.journal.committed_moves().to_vec();
                self.tags_follow(&committed);
                text
            }
        };
        self.refresh_all(None, cx);
        self.notify_active(text, cx);
    }

    pub(super) fn run_job(
        &mut self,
        label: String,
        kind: BatchKind,
        policy: OverwritePolicy,
        target: Target,
        work: impl FnOnce(&Progress) -> BatchReport + Send + 'static,
        cx: &mut Context<Self>,
    ) {
        self.enqueue(label, kind, policy, target, false, work, cx);
    }

    #[allow(clippy::too_many_arguments)]
    fn enqueue(
        &mut self,
        label: String,
        kind: BatchKind,
        policy: OverwritePolicy,
        target: Target,
        retrying: bool,
        work: impl FnOnce(&Progress) -> BatchReport + Send + 'static,
        cx: &mut Context<Self>,
    ) {
        self.queue.push(
            target.key.clone(),
            Queued {
                label,
                kind,
                policy,
                target,
                retrying,
                work: Box::new(work),
            },
        );
        self.pump(cx);
    }

    fn pump(&mut self, cx: &mut Context<Self>) {
        loop {
            let running: Vec<DriveKey> = self.jobs.iter().map(|j| j.key.clone()).collect();
            let Some((id, key, queued)) = self.queue.next_ready(&running) else {
                break;
            };
            self.start_job(id, key, queued, cx);
        }
        cx.notify();
    }

    fn start_job(&mut self, id: JobId, key: DriveKey, queued: Queued, cx: &mut Context<Self>) {
        let Queued {
            label,
            kind,
            policy,
            target,
            retrying,
            work,
        } = queued;
        if !retrying {
            self.failed.clear();
        }
        let progress = Arc::new(Progress::default());
        progress.set_verify(self.settings.verify_copies);
        progress.set_limit(self.settings.speed_limit);
        let window = self.window_handle;
        self.jobs.push(Job {
            id,
            text: job_text(&label, &target),
            paths: target.paths.clone(),
            cut: target.cut.clone(),
            label,
            key,
            progress: progress.clone(),
        });
        let task = cx.background_spawn({
            let progress = progress.clone();
            async move {
                #[cfg(test)]
                hold_job().await;
                let report = work(&progress);
                #[cfg(test)]
                job_ended();
                report
            }
        });
        cx.spawn(async move |this, cx| {
            let ticker = {
                let this = this.clone();
                let cx = cx.clone();
                async move {
                    loop {
                        cx.background_executor()
                            .timer(Duration::from_millis(120))
                            .await;
                        if this.update(&mut cx.clone(), |_, cx| cx.notify()).is_err() {
                            break;
                        }
                    }
                }
            };
            let report = futures::future::select(task, Box::pin(ticker)).await;
            let mut report = match report {
                futures::future::Either::Left((r, _)) => r,
                futures::future::Either::Right(_) => return,
            };
            let changes = std::mem::take(&mut report.changes);
            let moved_over = std::mem::take(&mut report.moved_over);
            let retry = std::mem::take(&mut report.retry);
            let verify = progress.verify_copies();
            let locked = report.locked.take();
            let cut = target.cut.clone();
            let moved: HashSet<PathBuf> = changes
                .iter()
                .flat_map(Change::moved_pairs)
                .chain(moved_over.iter().cloned())
                .map(|(from, _)| from)
                .collect();
            let _ = this.update(cx, |ws, cx| {
                ws.jobs.retain(|j| j.id != id);
                if let Some(cut) = &cut {
                    ws.forget_cut(cut, &moved, cx);
                }
                ws.pump(cx);
                ws.quit_if_idle(cx);
                if !report.failed.is_empty() {
                    ws.failed.push(Failed {
                        id,
                        kind,
                        policy,
                        target,
                        items: report.failed.clone(),
                        retry,
                        verify,
                    });
                }
                ws.forget_closed_archives(cx);
                ws.tags_follow(&moved_over);
                ws.shelf_forget_moved(&changes);
                ws.record_changes(history_label(kind, changes.len()), changes);
                ws.active_pane().clone().update(cx, |p, _| {
                    if !report.cancelled && report.failed.is_empty() {
                        p.clear_marks();
                    }
                });
                ws.refresh_all(None, cx);
                ws.notify_active(report.summary(kind), cx);
            });
            if let Some(locked) = locked {
                let _ = cx.update_window(window, |_, window, cx| {
                    this.update(cx, |ws, cx| {
                        ws.ask_password(locked, Unlocked::Retry(id), window, cx)
                    })
                });
            }
        })
        .detach();
    }

    pub(super) fn cut_moving(&self, cut: &[PathBuf]) -> bool {
        let takes = |held: &Option<Vec<PathBuf>>, paths: &[PathBuf]| {
            held.is_some() && cut.iter().any(|p| paths.contains(p))
        };
        self.jobs.iter().any(|j| takes(&j.cut, &j.paths))
            || self
                .queue
                .waiting()
                .into_iter()
                .any(|(_, q)| takes(&q.target.cut, &q.target.paths))
    }

    pub(super) fn start_batch(
        &mut self,
        kind: BatchKind,
        sources: Vec<PathBuf>,
        dest: Option<PathBuf>,
        policy: OverwritePolicy,
        cx: &mut Context<Self>,
    ) {
        self.start_batch_renamed(kind, sources, dest, policy, Vec::new(), false, cx);
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn start_batch_renamed(
        &mut self,
        kind: BatchKind,
        sources: Vec<PathBuf>,
        dest: Option<PathBuf>,
        policy: OverwritePolicy,
        renames: Vec<(PathBuf, String)>,
        verify: bool,
        cx: &mut Context<Self>,
    ) {
        let mut target = target_of(dest.as_deref(), &sources);
        let from_server = sources.iter().any(|s| mount::parse(s).is_some());
        let to_server = dest.as_deref().and_then(mount::parse);
        if from_server && to_server.is_some() {
            return self.notify_active(SERVER_BETWEEN_COPY.into(), cx);
        }
        if (from_server || to_server.is_some())
            && !matches!(kind, BatchKind::Copy | BatchKind::Move)
        {
            return self.notify_active(SERVER_FOLDER_NO_CHANGES.into(), cx);
        }
        if kind == BatchKind::Move {
            target.cut = self.cut_list_holding(&sources, cx);
        }
        if let Some((id, remote_dir)) = to_server {
            if sources.iter().any(|s| oryn_core::vfs::is_virtual(s)) {
                return self.notify_active(SERVER_ARCHIVE_UPLOAD.into(), cx);
            }
            return self.run_job(
                kind.verb().into(),
                kind,
                policy,
                target,
                move |p| upload_job(kind, &id, &remote_dir, &sources, policy, &renames, p),
                cx,
            );
        }
        if sources.iter().any(|s| oryn_core::vfs::is_virtual(s)) {
            if kind != BatchKind::Copy && !from_server {
                return self.notify_active(ARCHIVE_ONLY_COPY.into(), cx);
            }
            let Some(dest) = dest else {
                return;
            };
            return self.run_job(
                kind.verb().into(),
                kind,
                policy,
                target,
                move |p| copy_out_job(kind, &sources, &dest, policy, &renames, p),
                cx,
            );
        }
        let label = kind.verb().to_string();
        self.run_job(
            label,
            kind,
            policy,
            target,
            move |p| {
                if verify {
                    p.set_verify(true);
                }
                batch::run_renamed(kind, &sources, dest.as_deref(), policy, &renames, p)
            },
            cx,
        );
    }

    pub(super) fn other_pane(&self) -> &Entity<crate::pane::FilePane> {
        let side = if self.dual {
            1 - self.active
        } else {
            self.active
        };
        self.pane(side)
    }

    pub(super) fn other_dir(&self, cx: &App) -> PathBuf {
        self.other_pane().read(cx).op_dir()
    }

    pub(super) fn sources(&mut self, cx: &mut Context<Self>) -> Option<Vec<PathBuf>> {
        let sources = self.active_pane().read(cx).targets();
        if sources.is_empty() {
            self.notify_active("Select a file or folder first.".into(), cx);
            return None;
        }
        Some(sources)
    }

    fn transfer(&mut self, kind: BatchKind, window: &mut Window, cx: &mut Context<Self>) {
        if kind == BatchKind::Move && self.archive_refused(cx) {
            return;
        }
        let Some(sources) = self.sources(cx) else {
            return;
        };
        let dest = self.other_dir(cx).to_string_lossy().into_owned();
        self.begin_transfer(kind, sources, dest, false, window, cx);
    }

    pub(super) fn copy_to_other(
        &mut self,
        _: &CopyToOther,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.transfer(BatchKind::Copy, w, cx);
    }

    pub(super) fn move_to_other(
        &mut self,
        _: &MoveToOther,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.transfer(BatchKind::Move, w, cx);
    }

    fn delete(&mut self, permanent: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy(cx) || self.read_only(cx) {
            return;
        }
        let Some(sources) = self.sources(cx) else {
            return;
        };
        let permanent = permanent || !self.settings.use_trash;
        if !self.settings.confirm_delete {
            let kind = if permanent {
                BatchKind::Delete
            } else {
                BatchKind::Trash
            };
            return self.start_batch(kind, sources, None, OverwritePolicy::Overwrite, cx);
        }
        self.open_dialog(Dialog::Delete { sources, permanent }, "", window, cx);
    }

    pub(super) fn delete_items(&mut self, _: &DeleteItems, w: &mut Window, cx: &mut Context<Self>) {
        self.delete(false, w, cx);
    }

    pub(super) fn delete_permanently(
        &mut self,
        _: &DeletePermanently,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.delete(true, w, cx);
    }

    pub(super) fn rename_item(&mut self, _: &RenameItem, w: &mut Window, cx: &mut Context<Self>) {
        if self.read_only(cx) {
            return;
        }
        let pane = self.active_pane().read(cx);
        let dir = pane.op_dir();
        let Some((old, is_dir)) = pane.cursor_entry() else {
            return self.notify_active("Put the cursor on a file first.".into(), cx);
        };
        let rel = Path::new(&old);
        let dir = rel
            .parent()
            .filter(|inside| !inside.as_os_str().is_empty())
            .map_or(dir.clone(), |inside| dir.join(inside));
        let old = rel
            .file_name()
            .map_or(old.clone(), |n| n.to_string_lossy().into_owned());
        let value = old.clone();
        self.open_dialog(Dialog::Rename { dir, old }, &value, w, cx);
        if !is_dir {
            self.select_stem(&value, cx);
        }
    }

    pub(super) fn new_folder(&mut self, _: &NewFolder, w: &mut Window, cx: &mut Context<Self>) {
        if self.read_only(cx) {
            return;
        }
        let dir = self.active_pane().read(cx).op_dir();
        self.open_dialog(Dialog::NewFolder { dir }, "untitled folder", w, cx);
    }

    pub(super) fn new_folder_with_selection(
        &mut self,
        _: &NewFolderWithSelection,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.busy(cx) || self.read_only(cx) {
            return;
        }
        let Some(sources) = self.sources(cx) else {
            return;
        };
        let dir = self.active_pane().read(cx).op_dir();
        self.grouping = true;
        let task = cx.background_spawn({
            let dir = dir.clone();
            let sources = sources.clone();
            async move {
                #[cfg(test)]
                hold_job().await;
                group_into_folder(&dir, &sources)
            }
        });
        cx.spawn_in(w, async move |this, cx| {
            let result = task.await;
            let _ = this.update_in(cx, |ws, w, cx| {
                ws.finish_grouping(result, dir, sources.len(), w, cx)
            });
        })
        .detach();
    }

    fn finish_grouping(
        &mut self,
        result: Result<Grouped, String>,
        dir: PathBuf,
        count: usize,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.grouping = false;
        match result {
            Ok(grouped) => {
                let name = name_of(&grouped.folder);
                let label = format!(
                    "New Folder with Selection \u{201c}{name}\u{201d} ({})",
                    items(count)
                );
                self.record_changes(label, grouped.changes);
                self.active_pane().clone().update(cx, |p, cx| {
                    p.set_filter("", cx);
                    p.clear_types(cx);
                });
                self.refresh_all(Some(&name), cx);
                let old = name.clone();
                self.open_dialog(Dialog::Rename { dir, old }, &name, w, cx);
            }
            Err(e) => self.notify_active(e, cx),
        }
    }

    pub(super) fn new_file(&mut self, _: &NewFile, w: &mut Window, cx: &mut Context<Self>) {
        if self.read_only(cx) {
            return;
        }
        let dir = self.active_pane().read(cx).op_dir();
        self.open_dialog(Dialog::NewFile { dir }, "untitled.txt", w, cx);
    }

    pub(super) fn duplicate_items(
        &mut self,
        _: &DuplicateItems,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.busy(cx) || self.read_only(cx) {
            return;
        }
        let Some(sources) = self.sources(cx) else {
            return;
        };
        self.duplicate_paths(sources, cx);
    }

    pub(super) fn duplicate_paths(&mut self, sources: Vec<PathBuf>, cx: &mut Context<Self>) {
        if self.busy(cx) {
            return;
        }
        let target = target_of(None, &sources);
        self.run_job(
            "Duplicating".into(),
            BatchKind::Copy,
            OverwritePolicy::Skip,
            target,
            move |p| {
                let mut report = BatchReport::default();
                p.total.store(sources.len() as u64, Ordering::Relaxed);
                for src in &sources {
                    let (Some(dir), Some(name)) = (src.parent(), src.file_name()) else {
                        continue;
                    };
                    let name = name.to_string_lossy().into_owned();
                    let target = duplicate_name(&name, src.is_dir(), |n| {
                        dir.join(n).symlink_metadata().is_ok()
                    });
                    let out = copy(p, src, &dir.join(&target), OverwritePolicy::Skip);
                    if out.ok {
                        report.done += 1;
                        report
                            .changes
                            .extend(Change::copied(src, &dir.join(&target)));
                    } else if out.cancelled == Some(true) {
                        report.cancelled = true;
                        break;
                    } else {
                        report
                            .failed
                            .push((name, out.error.unwrap_or_else(|| "failed".into())));
                    }
                }
                report
            },
            cx,
        );
    }

    pub(super) fn compress_zip(&mut self, _: &CompressZip, _: &mut Window, cx: &mut Context<Self>) {
        if self.read_only(cx) {
            return;
        }
        let Some(sources) = self.sources(cx) else {
            return;
        };
        let dir = self.active_pane().read(cx).op_dir();
        self.start_batch(
            BatchKind::Compress,
            sources,
            Some(dir),
            OverwritePolicy::Skip,
            cx,
        );
    }

    pub(super) fn compress_zip_with_password(
        &mut self,
        _: &CompressZipWithPassword,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.read_only(cx) {
            return;
        }
        let Some(sources) = self.sources(cx) else {
            return;
        };
        let dir = self.active_pane().read(cx).op_dir();
        let dialog = Dialog::ZipPassword {
            sources,
            dir,
            cipher: Cipher::Aes256,
        };
        self.open_dialog(dialog, "", window, cx);
    }

    pub(super) fn compress_as(
        &mut self,
        _: &CompressAs,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.read_only(cx) {
            return;
        }
        let Some(sources) = self.sources(cx) else {
            return;
        };
        let dir = self.active_pane().read(cx).op_dir();
        let dialog = Dialog::Compress {
            sources,
            dir,
            packing: Packing::default(),
            focus: (0..PACK_CHOICES).map(|_| cx.focus_handle()).collect(),
        };
        self.open_dialog(dialog, "", window, cx);
    }

    pub(super) fn compress_packed(
        &mut self,
        sources: Vec<PathBuf>,
        dir: PathBuf,
        packing: Packing,
        cx: &mut Context<Self>,
    ) {
        let target = target_of(Some(&dir), &sources);
        self.run_job(
            BatchKind::Compress.verb().into(),
            BatchKind::Compress,
            OverwritePolicy::Skip,
            target,
            move |p| batch::compress_as(&sources, Some(&dir), packing, p),
            cx,
        );
    }

    pub(super) fn compress_locked(
        &mut self,
        sources: Vec<PathBuf>,
        dir: PathBuf,
        lock: ZipLock,
        cx: &mut Context<Self>,
    ) {
        let target = target_of(Some(&dir), &sources);
        self.run_job(
            BatchKind::Compress.verb().into(),
            BatchKind::Compress,
            OverwritePolicy::Skip,
            target,
            move |p| batch::compress(&sources, Some(&dir), Some(&lock), p),
            cx,
        );
    }

    pub(super) fn extract_here(
        &mut self,
        _: &ExtractHere,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.read_only(cx) {
            return;
        }
        let Some(sources) = self.sources(cx) else {
            return;
        };
        let archives: Vec<_> = sources
            .into_iter()
            .filter(|s| batch::is_archive(s))
            .collect();
        if archives.is_empty() {
            self.notify_active(
                "Select a .zip, .7z, .tar, .tar.gz, .tar.bz2, .tar.xz or .tar.zst archive first."
                    .into(),
                cx,
            );
            return;
        }
        let dir = self.active_pane().read(cx).op_dir();
        self.extract_archives(archives, dir, window, cx);
    }

    pub(super) fn extract_archives(
        &mut self,
        archives: Vec<PathBuf>,
        dir: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let task = cx.background_spawn({
            let archives = archives.clone();
            async move { archives.into_iter().find(|a| zip_lock::needs_password(a)) }
        });
        cx.spawn_in(window, async move |this, cx| {
            let locked = task.await;
            let _ = this.update_in(cx, |ws, window, cx| match locked {
                Some(archive) if ws.dialog.is_none() => {
                    let locked = Locked {
                        archive,
                        entry: None,
                    };
                    ws.ask_password(locked, Unlocked::Extract(archives, dir), window, cx);
                }
                _ => ws.start_batch(
                    BatchKind::Extract,
                    archives,
                    Some(dir),
                    OverwritePolicy::Skip,
                    cx,
                ),
            });
        })
        .detach();
    }

    pub(super) fn forget_closed_archives(&self, cx: &App) {
        let open: Vec<PathBuf> = self
            .tabs
            .iter()
            .flatten()
            .map(|pane| pane.read(cx).destination().to_path_buf())
            .chain(
                self.failed
                    .iter()
                    .flat_map(|f| f.retry.iter().map(|r| r.src.clone())),
            )
            .collect();
        if !self.has_jobs() {
            crate::opener::drop_copies(&zip_lock::keep_only(&open));
        }
    }

    pub(super) fn refresh_panes(
        &mut self,
        _: &RefreshPanes,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.refresh_all(None, cx);
    }

    pub(super) fn render_job(&self, p: &Palette, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !self.has_jobs() {
            return None;
        }
        let summary = self
            .jobs
            .iter()
            .take(1)
            .map(|job| {
                let done = job.progress.done.load(Ordering::Relaxed);
                let total = job.progress.total.load(Ordering::Relaxed);
                format!("{} {done} of {total}", job.label)
            })
            .collect::<String>();
        let waiting = self.queue.waiting();
        let count = waiting.len();
        Some(
            div()
                .id("job")
                .debug_selector(|| "job".into())
                .role(Role::Status)
                .aria_label(SharedString::from(summary))
                .w(px(340.0))
                .p(px(14.0))
                .flex()
                .flex_col()
                .gap(px(12.0))
                .rounded(px(12.0))
                .bg(p.card.opacity(0.97))
                .border_1()
                .border_color(p.ink(0.12))
                .shadow(vec![BoxShadow {
                    color: black_alpha(0.6),
                    offset: point(px(0.0), px(12.0)),
                    blur_radius: px(36.0),
                    spread_radius: px(0.0),
                    inset: false,
                }])
                .children(
                    self.jobs
                        .iter()
                        .enumerate()
                        .map(|(i, job)| self.render_running(i, job, p, cx)),
                )
                .when(count > 0, |d| {
                    d.child(
                        div()
                            .id("queue-title")
                            .debug_selector(|| "queue-title".into())
                            .text_size(px(11.5))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(p.text_muted)
                            .child("Waiting"),
                    )
                    .children(
                        waiting.into_iter().enumerate().map(|(i, (id, queued))| {
                            self.render_waiting(i, count, id, queued, p, cx)
                        }),
                    )
                })
                .into_any_element(),
        )
    }

    fn render_running(
        &self,
        i: usize,
        job: &Job,
        p: &Palette,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let name = |suffix: &str| job_selector(i, suffix);
        let id = job.id;
        let fraction = job.progress.fraction();
        let cancelling = job.progress.is_cancelled();
        let view = job_view(&job.label, &job.progress);
        let paused = view.paused;
        let stat = |suffix: &str, text: String| {
            let id = name(suffix);
            div()
                .id(SharedString::from(id.clone()))
                .debug_selector(move || id.clone())
                .text_size(px(11.0))
                .text_color(p.text_muted)
                .child(text)
        };
        let text = |suffix: &str, size: f32| {
            let id = name(suffix);
            div()
                .id(SharedString::from(id.clone()))
                .debug_selector(move || id.clone())
                .text_size(px(size))
                .text_color(p.text_muted)
        };
        div()
            .flex()
            .flex_col()
            .gap(px(8.0))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        text("title", 13.0)
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(p.text_strong)
                            .child(view.title),
                    )
                    .child(text("bytes", 11.5).child(view.bytes)),
            )
            .child(
                div()
                    .h(px(6.0))
                    .w_full()
                    .rounded_full()
                    .bg(p.ink(0.08))
                    .overflow_hidden()
                    .child(
                        div()
                            .h_full()
                            .rounded_full()
                            .bg(p.accent)
                            .w(relative(fraction.max(0.02))),
                    ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(10.0))
                    .child(
                        text("file", 11.5)
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_color(p.text_secondary)
                            .child(view.file),
                    )
                    .child(
                        pill(
                            p,
                            name("pause"),
                            if paused { "Resume" } else { "Pause" },
                            false,
                        )
                        .on_click(cx.listener(move |this, _, _, cx| {
                            for job in this.jobs.iter().filter(|j| j.id == id) {
                                if job.progress.is_paused() {
                                    job.progress.resume();
                                } else {
                                    job.progress.pause();
                                }
                            }
                            cx.notify();
                        })),
                    )
                    .child(
                        pill(
                            p,
                            name("cancel"),
                            if cancelling { "Cancelling" } else { "Cancel" },
                            cancelling,
                        )
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.jobs
                                .iter()
                                .filter(|j| j.id == id)
                                .for_each(|j| j.progress.cancel());
                            cx.notify();
                        })),
                    ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(12.0))
                    .children(view.speed.map(|t| stat("speed", t)))
                    .children(view.eta.map(|t| stat("eta", t))),
            )
            .into_any_element()
    }

    fn render_waiting(
        &self,
        i: usize,
        count: usize,
        id: JobId,
        queued: &Queued,
        p: &Palette,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let row = format!("queue-row-{i}");
        div()
            .id(SharedString::from(row.clone()))
            .debug_selector(move || row.clone())
            .flex()
            .items_center()
            .gap(px(8.0))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_size(px(11.5))
                    .text_color(p.text_secondary)
                    .child(queue_text(queued)),
            )
            .child(
                pill(p, format!("queue-up-{i}"), "Up", i == 0).on_click(cx.listener(
                    move |this, _, _, cx| {
                        this.queue.move_up(id);
                        cx.notify();
                    },
                )),
            )
            .child(
                pill(p, format!("queue-down-{i}"), "Down", i + 1 == count).on_click(cx.listener(
                    move |this, _, _, cx| {
                        this.queue.move_down(id);
                        cx.notify();
                    },
                )),
            )
            .child(
                pill(p, format!("queue-cancel-{i}"), "Cancel", false).on_click(cx.listener(
                    move |this, _, _, cx| {
                        this.queue.cancel(id);
                        cx.notify();
                    },
                )),
            )
            .into_any_element()
    }

    pub(super) fn render_failed(&self, p: &Palette, cx: &mut Context<Self>) -> Option<AnyElement> {
        if self.failed.is_empty() {
            return None;
        }
        Some(
            div()
                .w(px(340.0))
                .flex()
                .flex_col()
                .gap(px(8.0))
                .children(
                    self.failed
                        .iter()
                        .enumerate()
                        .map(|(i, failed)| self.render_failed_group(i, failed, p, cx)),
                )
                .into_any_element(),
        )
    }

    fn render_failed_group(
        &self,
        i: usize,
        failed: &Failed,
        p: &Palette,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let id = failed.id;
        let name = |base: &str| failed_selector(i, base);
        let lines = failure_lines(&failed.items);
        let root = name("job-failed");
        div()
            .id(SharedString::from(root.clone()))
            .debug_selector(move || root.clone())
            .role(Role::Status)
            .aria_label(SharedString::from(format!("{} failed", failed.items.len())))
            .w_full()
            .p(px(14.0))
            .flex()
            .flex_col()
            .gap(px(8.0))
            .rounded(px(12.0))
            .bg(p.card.opacity(0.97))
            .border_1()
            .border_color(p.ink(0.12))
            .shadow(vec![BoxShadow {
                color: black_alpha(0.6),
                offset: point(px(0.0), px(12.0)),
                blur_radius: px(36.0),
                spread_radius: px(0.0),
                inset: false,
            }])
            .child(
                div()
                    .text_size(px(13.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(p.text_strong)
                    .child(format!("{} failed", failed.items.len())),
            )
            .child(
                div()
                    .id(SharedString::from(name("job-failed-list")))
                    .max_h(px(220.0))
                    .overflow_y_scroll()
                    .flex()
                    .flex_col()
                    .gap(px(4.0))
                    .children(lines.into_iter().map(|line| {
                        div()
                            .text_size(px(11.5))
                            .text_color(p.text_secondary)
                            .child(line)
                    })),
            )
            .child(
                div()
                    .flex()
                    .justify_end()
                    .gap(px(8.0))
                    .when(!failed.retry.is_empty(), |d| {
                        d.child(
                            pill(p, name("job-retry"), "Retry", false).on_click(
                                cx.listener(move |this, _, _, cx| this.retry_failed(id, cx)),
                            ),
                        )
                    })
                    .child(
                        pill(p, name("job-skip-failed"), "Skip", false)
                            .on_click(cx.listener(move |this, _, _, cx| this.skip_failed(id, cx))),
                    ),
            )
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use gpui_kit::TestAppContext;
    use oryn_core::batch::{BatchKind, Progress};
    use oryn_core::services::fs_transfer::OverwritePolicy;
    use oryn_core::services::remote::mount;

    #[cfg(unix)]
    use crate::ui_tests::{HomeGuard, mount_server, test_server};
    use crate::ui_tests::{dirs, make_zip, open, pane_notice, serial};

    use super::copy_out_job;
    #[cfg(unix)]
    use super::upload_job;
    #[cfg(unix)]
    use oryn_core::services::fs_transfer::sink::ProgressSink;

    #[test]
    fn moving_archive_members_out_keeps_the_archive() {
        let tmp = tempfile::tempdir().unwrap();
        let zip = tmp.path().join("bundle.zip");
        make_zip(&zip);
        let dest = tmp.path().join("out");
        std::fs::create_dir(&dest).unwrap();
        let report = copy_out_job(
            BatchKind::Move,
            &[zip.join("top.txt")],
            &dest,
            OverwritePolicy::Overwrite,
            &[],
            &Progress::default(),
        );
        assert_eq!(report.done, 1);
        assert!(report.failed.is_empty());
        assert_eq!(
            std::fs::read_to_string(dest.join("top.txt")).unwrap(),
            "top"
        );
        assert!(zip.is_file());
    }

    #[cfg(unix)]
    #[test]
    fn a_move_out_of_a_server_reports_a_file_the_server_will_not_let_go_of() {
        use std::os::unix::fs::PermissionsExt;
        let _serial = serial();
        let _home = HomeGuard::new();
        let tmp = tempfile::tempdir().unwrap();
        let _ = test_server(tmp.path()).map(|server| {
            let served = tmp.path().join("served");
            std::fs::create_dir_all(&served).unwrap();
            std::fs::write(served.join("hello.txt"), "hello server").unwrap();
            let id = mount_server(&server);
            let src = mount::remote_path(&id, &served.join("hello.txt").to_string_lossy());
            let dest = tmp.path().join("out");
            std::fs::create_dir(&dest).unwrap();
            std::fs::set_permissions(&served, std::fs::Permissions::from_mode(0o555)).unwrap();
            let report = copy_out_job(
                BatchKind::Move,
                &[src],
                &dest,
                OverwritePolicy::Overwrite,
                &[],
                &Progress::default(),
            );
            std::fs::set_permissions(&served, std::fs::Permissions::from_mode(0o755)).unwrap();
            mount::unmount(&id);
            assert_eq!(report.done, 1);
            assert_eq!(report.failed.len(), 1);
            assert_eq!(report.failed[0].0, "hello.txt");
            assert_eq!(
                std::fs::read_to_string(dest.join("hello.txt")).unwrap(),
                "hello server"
            );
        });
    }

    #[test]
    fn a_locked_file_copied_over_another_leaves_it_until_the_password_is_given() {
        use oryn_core::services::zip_lock;
        use std::io::Write as _;
        let _serial = serial();
        let tmp = tempfile::tempdir().unwrap();
        let zip = tmp.path().join("vault.zip");
        let password = format!("{:x}", std::time::UNIX_EPOCH.elapsed().unwrap().as_nanos());
        let mut writer = zip::ZipWriter::new(std::fs::File::create(&zip).unwrap());
        let options = zip::write::SimpleFileOptions::default()
            .with_aes_encryption(zip::AesMode::Aes256, &password);
        writer.start_file("solo.txt", options).unwrap();
        writer.write_all(b"solo text").unwrap();
        writer.finish().unwrap();
        let dest = tmp.path().join("out");
        std::fs::create_dir(&dest).unwrap();
        std::fs::write(dest.join("solo.txt"), "old").unwrap();

        let report = copy_out_job(
            BatchKind::Copy,
            &[zip.join("solo.txt")],
            &dest,
            OverwritePolicy::Overwrite,
            &[],
            &Progress::default(),
        );
        let entry = report.locked.as_ref().and_then(|l| l.entry.as_deref());
        assert_eq!(entry, Some("solo.txt"));
        assert_eq!(
            std::fs::read_to_string(dest.join("solo.txt")).unwrap(),
            "old"
        );

        zip_lock::remember(&zip, &password);
        let retried = super::retry_job(
            BatchKind::Copy,
            &report.retry,
            OverwritePolicy::Overwrite,
            &Progress::default(),
        );
        zip_lock::keep_only(&[]);
        assert_eq!(retried.done, 1);
        assert_eq!(
            std::fs::read_to_string(dest.join("solo.txt")).unwrap(),
            "solo text"
        );
    }

    #[test]
    fn a_missing_entry_copied_out_fails_without_asking_for_a_password() {
        let tmp = tempfile::tempdir().unwrap();
        let zip = tmp.path().join("plain.zip");
        let mut writer = zip::ZipWriter::new(std::fs::File::create(&zip).unwrap());
        writer
            .start_file("a.txt", zip::write::SimpleFileOptions::default())
            .unwrap();
        writer.finish().unwrap();
        let report = copy_out_job(
            BatchKind::Copy,
            &[zip.join("gone.txt")],
            tmp.path(),
            OverwritePolicy::Skip,
            &[],
            &Progress::default(),
        );
        assert_eq!(report.failed.len(), 1);
        assert_eq!(report.locked, None);
        assert!(report.retry.is_empty());
    }

    #[test]
    fn a_folder_copied_out_with_skip_counts_the_file_it_kept() {
        let tmp = tempfile::tempdir().unwrap();
        let zip = tmp.path().join("bundle.zip");
        make_zip(&zip);
        let dest = tmp.path().join("out");
        std::fs::create_dir_all(dest.join("docs")).unwrap();
        std::fs::write(dest.join("docs/guide.txt"), "mine").unwrap();
        let report = copy_out_job(
            BatchKind::Copy,
            &[zip.join("docs")],
            &dest,
            OverwritePolicy::Skip,
            &[],
            &Progress::default(),
        );
        assert_eq!(report.done, 0);
        assert_eq!(report.skipped, 1);
        assert_eq!(
            std::fs::read_to_string(dest.join("docs/guide.txt")).unwrap(),
            "mine"
        );
    }

    #[cfg(unix)]
    #[test]
    fn a_move_out_of_a_server_keeps_a_folder_whose_file_was_skipped() {
        let _serial = serial();
        let _home = HomeGuard::new();
        let tmp = tempfile::tempdir().unwrap();
        let _ = test_server(tmp.path()).map(|server| {
            let served = tmp.path().join("served");
            std::fs::create_dir_all(served.join("box")).unwrap();
            std::fs::write(served.join("box/a.txt"), "server a").unwrap();
            std::fs::write(served.join("box/b.txt"), "server b").unwrap();
            let id = mount_server(&server);
            let src = mount::remote_path(&id, &served.join("box").to_string_lossy());
            let dest = tmp.path().join("out");
            std::fs::create_dir_all(dest.join("box")).unwrap();
            std::fs::write(dest.join("box/a.txt"), "local a").unwrap();
            let report = copy_out_job(
                BatchKind::Move,
                &[src],
                &dest,
                OverwritePolicy::Skip,
                &[],
                &Progress::default(),
            );
            mount::unmount(&id);
            assert_eq!(report.done, 0);
            assert_eq!(report.skipped, 1);
            assert_eq!(
                std::fs::read_to_string(served.join("box/a.txt")).unwrap(),
                "server a"
            );
            assert_eq!(
                std::fs::read_to_string(dest.join("box/b.txt")).unwrap(),
                "server b"
            );
        });
    }

    #[cfg(unix)]
    #[test]
    fn a_move_up_leaves_a_file_added_while_it_ran() {
        let _serial = serial();
        let _home = HomeGuard::new();
        let tmp = tempfile::tempdir().unwrap();
        let _ = test_server(tmp.path()).map(|server| {
            let served = tmp.path().join("served");
            std::fs::create_dir_all(&served).unwrap();
            let local = tmp.path().join("local");
            std::fs::create_dir_all(local.join("tree")).unwrap();
            std::fs::write(local.join("tree/sent.txt"), "sent").unwrap();
            let id = mount_server(&server);
            let added = local.join("tree/added.txt");
            let progress = Progress::default();
            let report = upload_job(
                BatchKind::Move,
                &id,
                &served.to_string_lossy(),
                &[local.join("tree")],
                OverwritePolicy::Overwrite,
                &[],
                &AddsAFile {
                    inner: &progress,
                    path: &added,
                },
            );
            mount::unmount(&id);
            assert!(report.failed.is_empty(), "{:?}", report.failed);
            assert_eq!(report.done, 1);
            assert!(!local.join("tree/sent.txt").exists());
            assert_eq!(std::fs::read_to_string(&added).unwrap(), "added");
            assert!(!served.join("tree/added.txt").exists());
        });
    }

    #[cfg(unix)]
    struct AddsAFile<'a> {
        inner: &'a Progress,
        path: &'a std::path::Path,
    }

    #[cfg(unix)]
    impl ProgressSink for AddsAFile<'_> {
        fn emit(&self, payload: serde_json::Value) {
            if payload.get("type").and_then(|t| t.as_str()) == Some("done") {
                std::fs::write(self.path, "added").unwrap();
            }
            self.inner.emit(payload);
        }

        fn is_aborted(&self) -> bool {
            self.inner.is_aborted()
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_move_up_reports_a_local_file_it_cannot_remove() {
        use std::os::unix::fs::PermissionsExt;
        let _serial = serial();
        let _home = HomeGuard::new();
        let tmp = tempfile::tempdir().unwrap();
        let _ = test_server(tmp.path()).map(|server| {
            let served = tmp.path().join("served");
            std::fs::create_dir_all(&served).unwrap();
            let local = tmp.path().join("local");
            std::fs::create_dir_all(&local).unwrap();
            std::fs::write(local.join("cut.txt"), "cut bytes").unwrap();
            let id = mount_server(&server);
            std::fs::set_permissions(&local, std::fs::Permissions::from_mode(0o555)).unwrap();
            let report = upload_job(
                BatchKind::Move,
                &id,
                &served.to_string_lossy(),
                &[local.join("cut.txt")],
                OverwritePolicy::Overwrite,
                &[],
                &Progress::default(),
            );
            std::fs::set_permissions(&local, std::fs::Permissions::from_mode(0o755)).unwrap();
            mount::unmount(&id);
            assert_eq!(report.failed.len(), 1);
            assert_eq!(report.failed[0].0, "cut.txt");
            assert_eq!(
                std::fs::read_to_string(served.join("cut.txt")).unwrap(),
                "cut bytes"
            );
        });
    }

    #[gpui_kit::test]
    fn a_server_item_cannot_be_trashed_from_the_batch_runner(cx: &mut TestAppContext) {
        let _serial = serial();
        let (_tmp, a, b) = dirs();
        let (_window, ws) = open(cx, &a, &b);
        let remote = mount::remote_path("nope", "/x/y.txt");
        cx.update(|cx| {
            ws.update(cx, |ws, cx| {
                ws.start_batch_renamed(
                    BatchKind::Trash,
                    vec![remote],
                    None,
                    OverwritePolicy::Overwrite,
                    Vec::new(),
                    false,
                    cx,
                )
            })
        });
        assert_eq!(
            pane_notice(cx, &ws).as_deref(),
            Some(
                "This is a server folder. You can copy and move to and from it, but not change it here yet."
            )
        );
    }

    #[gpui_kit::test]
    fn an_archive_member_cannot_be_moved_to_a_local_folder(cx: &mut TestAppContext) {
        let _serial = serial();
        let (_tmp, a, b) = dirs();
        make_zip(&a.join("bundle.zip"));
        let (_window, ws) = open(cx, &a, &b);
        let member = a.join("bundle.zip").join("top.txt");
        cx.update(|cx| {
            ws.update(cx, |ws, cx| {
                ws.start_batch_renamed(
                    BatchKind::Move,
                    vec![member],
                    Some(b.clone()),
                    OverwritePolicy::Overwrite,
                    Vec::new(),
                    false,
                    cx,
                )
            })
        });
        assert_eq!(
            pane_notice(cx, &ws).as_deref(),
            Some("Files inside an archive can only be copied out.")
        );
        assert!(!b.join("top.txt").exists());
    }

    #[test]
    fn the_second_running_job_has_its_own_selectors() {
        assert_eq!(super::job_selector(0, "pause"), "job-pause");
        assert_eq!(super::job_selector(1, "pause"), "job-1-pause");
        assert_eq!(super::failed_selector(0, "job-retry"), "job-retry");
        assert_eq!(super::failed_selector(2, "job-retry"), "job-retry-2");
    }

    #[cfg(unix)]
    #[gpui_kit::test]
    fn a_job_for_another_drive_runs_beside_the_first_one(cx: &mut TestAppContext) {
        use crate::ui_tests::{bounds_of, click, frame};
        let _serial = serial();
        let _home = HomeGuard::new();
        let (tmp, a, b) = dirs();
        let _ = test_server(tmp.path()).map(|server| {
            let served = tmp.path().join("served");
            std::fs::create_dir_all(&served).unwrap();
            let id = mount_server(&server);
            let (window, ws) = open(cx, &a, &b);
            let local = crate::workspace::hold_next_job();
            let remote = crate::workspace::hold_next_job();
            let start = |cx: &mut TestAppContext, dest: std::path::PathBuf| {
                cx.update(|cx| {
                    ws.update(cx, |ws, cx| {
                        ws.start_batch_renamed(
                            BatchKind::Copy,
                            vec![a.join("notes.txt")],
                            Some(dest),
                            OverwritePolicy::Overwrite,
                            Vec::new(),
                            false,
                            cx,
                        )
                    })
                });
            };
            start(cx, b.clone());
            start(cx, mount::remote_path(&id, &served.to_string_lossy()));
            start(cx, b.join("again"));
            frame(cx, window);
            assert_eq!(cx.update(|cx| ws.read(cx).running_for_test()), 2);
            assert_eq!(cx.update(|cx| ws.read(cx).waiting_for_test()).len(), 1);
            bounds_of(cx, window, "job-1-file");
            click(cx, window, "job-1-pause");
            click(cx, window, "job-1-cancel");
            remote.send(()).unwrap();
            local.send(()).unwrap();
            cx.run_until_parked();
            mount::unmount(&id);
            assert!(b.join("notes.txt").exists());
            assert!(!served.join("notes.txt").exists());
            assert!(b.join("again/notes.txt").exists());
        });
    }

    fn failing_tree(
        root: &std::path::Path,
        name: &str,
    ) -> (std::path::PathBuf, std::path::PathBuf) {
        let src = root.join(name);
        std::fs::create_dir_all(&src).unwrap();
        std::fs::write(src.join("ok.txt"), "ok").unwrap();
        std::fs::write(src.join("bad.txt"), format!("bytes of {name}")).unwrap();
        let out = root.join(format!("out-{name}"));
        std::fs::create_dir_all(out.join(name).join("bad.txt")).unwrap();
        (src, out)
    }

    fn run_copy(
        cx: &mut TestAppContext,
        ws: &gpui_kit::Entity<crate::workspace::Workspace>,
        key: u64,
        src: std::path::PathBuf,
        out: std::path::PathBuf,
    ) {
        cx.update(|cx| {
            ws.update(cx, |ws, cx| {
                let target = super::Target {
                    key: oryn_core::job_queue::DriveKey::Device(key),
                    subject: String::new(),
                    destination: out.to_string_lossy().into_owned(),
                    paths: Vec::new(),
                    cut: None,
                };
                ws.run_job(
                    "Copying".into(),
                    BatchKind::Copy,
                    OverwritePolicy::Overwrite,
                    target,
                    move |p| {
                        oryn_core::batch::run(
                            BatchKind::Copy,
                            &[src],
                            Some(&out),
                            OverwritePolicy::Overwrite,
                            p,
                        )
                    },
                    cx,
                )
            })
        });
        cx.run_until_parked();
    }

    fn groups(
        cx: &mut TestAppContext,
        ws: &gpui_kit::Entity<crate::workspace::Workspace>,
    ) -> usize {
        cx.update(|cx| ws.read(cx).failed_groups_for_test()).len()
    }

    #[gpui_kit::test]
    fn failures_of_jobs_on_two_drives_stay_apart_and_retry_only_their_own(cx: &mut TestAppContext) {
        use crate::ui_tests::{bounds_of, click, frame};
        let _serial = serial();
        let (tmp, a, b) = dirs();
        let (window, ws) = open(cx, &a, &b);
        let (one, out_one) = failing_tree(tmp.path(), "one");
        let (two, out_two) = failing_tree(tmp.path(), "two");
        let gate_one = crate::workspace::hold_next_job();
        let gate_two = crate::workspace::hold_next_job();
        run_copy(cx, &ws, 1, one, out_one.clone());
        run_copy(cx, &ws, 2, two, out_two.clone());
        assert_eq!(cx.update(|cx| ws.read(cx).running_for_test()), 2);
        gate_one.send(()).unwrap();
        cx.run_until_parked();
        gate_two.send(()).unwrap();
        cx.run_until_parked();

        let found = cx.update(|cx| ws.read(cx).failed_groups_for_test());
        assert_eq!(found.len(), 2);
        assert!(found[0][0].contains("bad.txt"));
        assert!(found[1][0].contains("bad.txt"));
        frame(cx, window);
        for selector in [
            "job-failed",
            "job-retry",
            "job-skip-failed",
            "job-failed-1",
            "job-retry-1",
            "job-skip-failed-1",
        ] {
            bounds_of(cx, window, selector);
        }

        std::fs::remove_dir(out_one.join("one/bad.txt")).unwrap();
        std::fs::remove_dir(out_two.join("two/bad.txt")).unwrap();
        click(cx, window, "job-retry-1");
        cx.run_until_parked();
        assert_eq!(groups(cx, &ws), 1);
        assert_eq!(
            std::fs::read_to_string(out_two.join("two/bad.txt")).unwrap(),
            "bytes of two"
        );
        assert!(!out_one.join("one/bad.txt").exists());

        click(cx, window, "job-retry");
        cx.run_until_parked();
        assert_eq!(groups(cx, &ws), 0);
        assert_eq!(
            std::fs::read_to_string(out_one.join("one/bad.txt")).unwrap(),
            "bytes of one"
        );
    }

    #[gpui_kit::test]
    fn skip_drops_only_its_own_group(cx: &mut TestAppContext) {
        use crate::ui_tests::{click, frame};
        let _serial = serial();
        let (tmp, a, b) = dirs();
        let (window, ws) = open(cx, &a, &b);
        let (one, out_one) = failing_tree(tmp.path(), "one");
        let (two, out_two) = failing_tree(tmp.path(), "two");
        let gate_one = crate::workspace::hold_next_job();
        let gate_two = crate::workspace::hold_next_job();
        run_copy(cx, &ws, 1, one, out_one);
        run_copy(cx, &ws, 2, two, out_two);
        gate_one.send(()).unwrap();
        cx.run_until_parked();
        gate_two.send(()).unwrap();
        cx.run_until_parked();
        frame(cx, window);
        click(cx, window, "job-skip-failed");
        assert_eq!(groups(cx, &ws), 1);
    }

    #[gpui_kit::test]
    fn a_failure_stays_until_the_next_job_starts_not_until_one_is_queued(cx: &mut TestAppContext) {
        let _serial = serial();
        let (tmp, a, b) = dirs();
        let (_window, ws) = open(cx, &a, &b);
        let (one, out_one) = failing_tree(tmp.path(), "one");
        let (two, out_two) = failing_tree(tmp.path(), "two");
        let gate_one = crate::workspace::hold_next_job();
        let gate_two = crate::workspace::hold_next_job();
        run_copy(cx, &ws, 1, one, out_one);
        run_copy(cx, &ws, 2, two, out_two);
        gate_one.send(()).unwrap();
        cx.run_until_parked();
        assert_eq!(groups(cx, &ws), 1);

        let (three, out_three) = failing_tree(tmp.path(), "three");
        run_copy(cx, &ws, 2, three, out_three);
        assert_eq!(groups(cx, &ws), 1);
        assert_eq!(cx.update(|cx| ws.read(cx).waiting_for_test()).len(), 1);

        gate_two.send(()).unwrap();
        cx.run_until_parked();
        assert_eq!(groups(cx, &ws), 2);
    }
}
