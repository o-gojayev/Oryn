use parking_lot::{Condvar, Mutex};
use serde_json::Value;
use std::cell::Cell;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, Instant};

use crate::disk_space::disk_space;
use crate::format::{fmt_size, plural};
use crate::job_queue::{drive_key, DriveKey};
use crate::open_in::{explain, Budget, Need};
use crate::services::archive_format::{kind_of, stem_of, Format, Packing};
use crate::services::fs_archive::Cancelled;
use crate::services::fs_delete::delete_path;
use crate::services::fs_rename::{entry_id, EntryId};
use crate::services::fs_size::{path_size, paths_size, DirSizeSummary};
use crate::services::fs_transfer::sink::ProgressSink;
use crate::services::fs_transfer::{
    copy, move_path_then, FileFailure, OverwritePolicy, TransferOut,
};
use crate::services::zip_lock::{Locked, ZipLock};
use crate::ui::rename::numbered_name_from;
use crate::undo::Change;

#[cfg(test)]
thread_local! {
    static FAKE_OTHER_DISK: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    static FAKE_FREE: std::cell::Cell<Option<Option<u64>>> = const { std::cell::Cell::new(None) };
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BatchKind {
    Copy,
    Move,
    Trash,
    Delete,
    Compress,
    Extract,
    Encrypt,
    Decrypt,
}

impl BatchKind {
    pub fn verb(self) -> &'static str {
        match self {
            BatchKind::Copy => "Copying",
            BatchKind::Move => "Moving",
            BatchKind::Trash => "Moving to Trash",
            BatchKind::Delete => "Deleting",
            BatchKind::Compress => "Compressing",
            BatchKind::Extract => "Extracting",
            BatchKind::Encrypt => "Encrypting",
            BatchKind::Decrypt => "Decrypting",
        }
    }

    pub fn past(self) -> &'static str {
        match self {
            BatchKind::Copy => "Copied",
            BatchKind::Move => "Moved",
            BatchKind::Trash => "Moved to Trash",
            BatchKind::Delete => "Deleted",
            BatchKind::Compress => "Compressed",
            BatchKind::Extract => "Extracted",
            BatchKind::Encrypt => "Encrypted",
            BatchKind::Decrypt => "Decrypted",
        }
    }
}

pub fn speed(bytes: u64, active: Duration) -> Option<u64> {
    if bytes == 0 || active.is_zero() {
        return None;
    }
    Some((bytes as f64 / active.as_secs_f64()) as u64).filter(|s| *s > 0)
}

pub fn time_left(remaining: u64, speed: u64) -> Option<Duration> {
    if speed == 0 {
        return None;
    }
    Some(Duration::from_secs(remaining.div_ceil(speed)))
}

struct Bucket {
    rate: f64,
    tokens: f64,
    last: Instant,
}

impl Bucket {
    fn new(bytes_per_sec: u64, now: Instant) -> Self {
        Self {
            rate: bytes_per_sec as f64,
            tokens: 0.0,
            last: now,
        }
    }

    fn take(&mut self, bytes: u64, now: Instant) -> Duration {
        let refill = now.saturating_duration_since(self.last).as_secs_f64() * self.rate;
        self.tokens = (self.tokens + refill).min(self.rate) - bytes as f64;
        self.last = now;
        Duration::from_secs_f64((-self.tokens).max(0.0) / self.rate)
    }
}

struct Gate {
    started: Instant,
    paused_at: Option<Instant>,
    paused_for: Duration,
}

impl Gate {
    fn active(&self, now: Instant) -> Duration {
        self.paused_at
            .unwrap_or(now)
            .saturating_duration_since(self.started)
            .saturating_sub(self.paused_for)
    }
}

type CopiedHook = Box<dyn Fn(&Path) + Send + Sync>;

pub struct Progress {
    pub total: AtomicU64,
    pub done: AtomicU64,
    pub bytes_total: AtomicU64,
    bytes_finished: AtomicU64,
    bytes_file: AtomicU64,
    file_total: AtomicU64,
    pub current: Mutex<String>,
    abort: AtomicBool,
    verify: AtomicBool,
    verifying: AtomicBool,
    gate: Mutex<Gate>,
    resumed: Condvar,
    copied_hook: Mutex<Option<CopiedHook>>,
    bucket: Mutex<Option<Bucket>>,
}

impl Default for Progress {
    fn default() -> Self {
        Self {
            total: AtomicU64::default(),
            done: AtomicU64::default(),
            bytes_total: AtomicU64::default(),
            bytes_finished: AtomicU64::default(),
            bytes_file: AtomicU64::default(),
            file_total: AtomicU64::default(),
            current: Mutex::default(),
            abort: AtomicBool::default(),
            verify: AtomicBool::default(),
            verifying: AtomicBool::default(),
            gate: Mutex::new(Gate {
                started: Instant::now(),
                paused_at: None,
                paused_for: Duration::ZERO,
            }),
            resumed: Condvar::new(),
            copied_hook: Mutex::new(None),
            bucket: Mutex::new(None),
        }
    }
}

impl Progress {
    pub fn cancel(&self) {
        self.abort.store(true, Ordering::SeqCst);
        let _gate = self.gate.lock();
        self.resumed.notify_all();
    }

    pub fn is_cancelled(&self) -> bool {
        self.abort.load(Ordering::SeqCst)
    }

    pub fn pause(&self) {
        let mut gate = self.gate.lock();
        gate.paused_at.get_or_insert_with(Instant::now);
    }

    pub fn resume(&self) {
        let mut gate = self.gate.lock();
        if let Some(since) = gate.paused_at.take() {
            gate.paused_for += since.elapsed();
        }
        self.resumed.notify_all();
    }

    pub fn is_paused(&self) -> bool {
        self.gate.lock().paused_at.is_some()
    }

    pub fn wait_if_paused(&self) {
        let mut gate = self.gate.lock();
        while gate.paused_at.is_some() && !self.is_cancelled() {
            self.resumed.wait(&mut gate);
        }
    }

    pub fn active_time(&self) -> Duration {
        self.gate.lock().active(Instant::now())
    }

    pub fn speed(&self) -> Option<u64> {
        speed(self.bytes_done(), self.active_time())
    }

    pub fn time_left(&self) -> Option<Duration> {
        let remaining = self
            .bytes_total
            .load(Ordering::Relaxed)
            .saturating_sub(self.bytes_done());
        time_left(remaining, self.speed()?)
    }

    pub fn set_verify(&self, on: bool) {
        self.verify.store(on, Ordering::Relaxed);
    }

    pub fn set_limit(&self, mb_per_sec: u32) {
        *self.bucket.lock() = (mb_per_sec > 0)
            .then(|| Bucket::new(u64::from(mb_per_sec) * 1024 * 1024, Instant::now()));
    }

    pub fn is_verifying(&self) -> bool {
        self.verifying.load(Ordering::Relaxed)
    }

    pub fn on_copied(&self, hook: impl Fn(&Path) + Send + Sync + 'static) {
        *self.copied_hook.lock() = Some(Box::new(hook));
    }

    pub fn bytes_done(&self) -> u64 {
        self.bytes_finished.load(Ordering::Relaxed) + self.bytes_file.load(Ordering::Relaxed)
    }

    pub fn fraction(&self) -> f32 {
        let bytes = self.bytes_total.load(Ordering::Relaxed);
        if bytes > 0 {
            return (self.bytes_done() as f32 / bytes as f32).min(1.0);
        }
        let total = self.total.load(Ordering::Relaxed);
        if total == 0 {
            return 0.0;
        }
        (self.done.load(Ordering::Relaxed) as f32 / total as f32).min(1.0)
    }

    pub(crate) fn abort_flag(&self) -> &AtomicBool {
        &self.abort
    }

    pub(crate) fn file_total(&self) -> u64 {
        self.file_total.load(Ordering::Relaxed)
    }

    fn set_current(&self, name: &str) {
        *self.current.lock() = name.to_string();
    }
}

impl ProgressSink for Progress {
    fn emit(&self, payload: Value) {
        let kind = payload.get("type").and_then(Value::as_str);
        let get = |k| payload.get(k).and_then(Value::as_u64).unwrap_or(0);
        if kind == Some("start") {
            self.total.store(get("files").max(1), Ordering::Relaxed);
            self.bytes_total.store(get("bytes"), Ordering::Relaxed);
        }
        if kind == Some("file") {
            self.bytes_file.store(get("bytes"), Ordering::Relaxed);
            self.file_total.store(get("total"), Ordering::Relaxed);
        }
        if matches!(kind, Some("verify") | Some("verified")) {
            self.verifying
                .store(kind == Some("verify"), Ordering::Relaxed);
        }
        if matches!(kind, Some("done") | Some("skip")) {
            self.done.fetch_add(1, Ordering::Relaxed);
            let finished = self.file_total.swap(0, Ordering::Relaxed);
            self.bytes_file.store(0, Ordering::Relaxed);
            self.bytes_finished.fetch_add(finished, Ordering::Relaxed);
        }
        if let Some(path) = payload.get("path").and_then(Value::as_str) {
            self.set_current(path);
        }
    }

    fn is_aborted(&self) -> bool {
        self.is_cancelled()
    }

    fn wait_if_paused(&self) {
        Progress::wait_if_paused(self);
    }

    fn verify_copies(&self) -> bool {
        self.verify.load(Ordering::Relaxed)
    }

    fn copied(&self, dst: &Path) {
        if let Some(hook) = &*self.copied_hook.lock() {
            hook(dst);
        }
    }

    fn throttle(&self, bytes: u64) {
        let Some(wait) = self
            .bucket
            .lock()
            .as_mut()
            .map(|b| b.take(bytes, Instant::now()))
        else {
            return;
        };
        let mut gate = self.gate.lock();
        if !wait.is_zero() && !self.is_cancelled() {
            self.resumed.wait_for(&mut gate, wait);
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RetryItem {
    pub src: PathBuf,
    pub dst: PathBuf,
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct BatchReport {
    pub done: usize,
    pub skipped: u64,
    pub failed: Vec<(String, String)>,
    pub retry: Vec<RetryItem>,
    pub cancelled: bool,
    pub changes: Vec<Change>,
    pub moved_over: Vec<(PathBuf, PathBuf)>,
    pub note: Option<String>,
    pub locked: Option<Locked>,
}

impl BatchReport {
    pub fn summary(&self, kind: BatchKind) -> String {
        if let Some(note) = &self.note {
            return note.clone();
        }
        let mut text = if self.cancelled {
            format!("Cancelled after {}.", plural(self.done, "item"))
        } else {
            format!("{} {}.", kind.past(), plural(self.done, "item"))
        };
        if self.skipped > 0 {
            text.push_str(&format!(" Skipped {} existing.", self.skipped));
        }
        if !self.failed.is_empty() {
            text.push_str(&format!(" {} failed.", self.failed.len()));
        }
        text
    }
}

fn landed(kind: BatchKind, src: &Path, to: Option<&Path>, was: Option<u64>) -> Option<Change> {
    let to = to?;
    if kind == BatchKind::Copy {
        Change::copied(src, to)
    } else {
        Change::moved_was(src, to, was)
    }
}

fn name_of(path: &Path) -> String {
    path.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| path.display().to_string())
}

pub fn conflicts(sources: &[PathBuf], dest_dir: &Path) -> Vec<String> {
    sources
        .iter()
        .map(|s| name_of(s))
        .filter(|n| dest_dir.join(n).symlink_metadata().is_ok())
        .collect()
}

pub fn same_place(sources: &[PathBuf], dest_dir: &Path) -> bool {
    sources.iter().all(|s| s.parent() == Some(dest_dir))
}

pub fn destination(dir: &Path, src: &Path, name: &str, policy: OverwritePolicy) -> PathBuf {
    let dst = dir.join(name);
    if policy != OverwritePolicy::KeepBoth || dst.symlink_metadata().is_err() {
        return dst;
    }
    free_beside(dir, is_folder(src), name, 2).0
}

fn is_folder(path: &Path) -> bool {
    path.symlink_metadata().is_ok_and(|m| m.is_dir())
}

fn free_beside(dir: &Path, is_dir: bool, name: &str, from: u64) -> (PathBuf, u64) {
    let (free, n) = numbered_name_from(name, is_dir, from, |n| {
        dir.join(n).symlink_metadata().is_ok()
    });
    (dir.join(free), n)
}

pub fn run(
    kind: BatchKind,
    sources: &[PathBuf],
    dest_dir: Option<&Path>,
    policy: OverwritePolicy,
    progress: &Progress,
) -> BatchReport {
    run_renamed(kind, sources, dest_dir, policy, &[], progress)
}

struct Step<'a> {
    src: &'a Path,
    dir: Option<&'a Path>,
    target: String,
}

pub fn run_renamed(
    kind: BatchKind,
    sources: &[PathBuf],
    dest_dir: Option<&Path>,
    policy: OverwritePolicy,
    renames: &[(PathBuf, String)],
    progress: &Progress,
) -> BatchReport {
    if kind == BatchKind::Compress {
        return compress(sources, dest_dir, None, progress);
    }
    let steps: Vec<Step> = sources
        .iter()
        .map(|src| Step {
            src,
            dir: dest_dir,
            target: renames
                .iter()
                .find(|(path, _)| path == src)
                .map_or_else(|| name_of(src), |(_, new)| new.clone()),
        })
        .collect();
    run_steps(kind, &steps, policy, progress, true)
}

pub fn retry(
    kind: BatchKind,
    items: &[RetryItem],
    policy: OverwritePolicy,
    progress: &Progress,
) -> BatchReport {
    let steps: Vec<Step> = items
        .iter()
        .map(|item| Step {
            src: &item.src,
            dir: item.dst.parent(),
            target: name_of(&item.dst),
        })
        .collect();
    run_steps(kind, &steps, policy, progress, false)
}

fn other_disk(from: &DriveKey, to: &DriveKey) -> bool {
    #[cfg(test)]
    if FAKE_OTHER_DISK.with(std::cell::Cell::get) {
        return true;
    }
    from != to
        && !matches!(from, DriveKey::Unknown | DriveKey::Server(_))
        && !matches!(to, DriveKey::Unknown | DriveKey::Server(_))
}

fn keyed<'a>(keys: &mut HashMap<&'a Path, DriveKey>, path: &'a Path) -> DriveKey {
    keys.entry(path).or_insert_with(|| drive_key(path)).clone()
}

fn remote_steps(steps: &[Step]) -> Vec<bool> {
    let mut keys = HashMap::new();
    steps
        .iter()
        .map(|step| {
            let Some(dir) = step.dir else { return false };
            let from = keyed(&mut keys, step.src.parent().unwrap_or(step.src));
            let to = keyed(&mut keys, dir);
            other_disk(&from, &to)
        })
        .collect()
}

fn free_on(dir: &Path) -> Option<u64> {
    #[cfg(test)]
    if let Some(free) = FAKE_FREE.with(std::cell::Cell::get) {
        return free;
    }
    disk_space(dir).map(|space| space.free)
}

fn short_of_space<'a>(
    steps: &[Step<'a>],
    bytes: &[u64],
    remote: &[bool],
    policy: OverwritePolicy,
) -> Option<(&'a Path, u64, u64)> {
    let mut needed = 0;
    let mut target = None;
    for ((step, &size), &far) in steps.iter().zip(bytes).zip(remote) {
        let Some(dir) = step.dir else { continue };
        let taken = policy != OverwritePolicy::KeepBoth
            && dir.join(&step.target).symlink_metadata().is_ok();
        if taken || !far {
            continue;
        }
        needed += size;
        target.get_or_insert(dir);
    }
    let dir = target?;
    let free = free_on(dir)?;
    (needed > free).then_some((dir, needed, free))
}

fn source_need(kind: BatchKind) -> Need {
    if kind == BatchKind::Copy {
        Need::Read
    } else {
        Need::Change
    }
}

fn record_failures(
    report: &mut BatchReport,
    src: &Path,
    name: &str,
    failures: Vec<FileFailure>,
    src_need: Need,
    budget: &Budget,
) {
    for failure in failures {
        let inside = failure.src.strip_prefix(src).unwrap_or(&failure.src);
        let error = explain(
            &[
                (failure.src.as_path(), src_need),
                (failure.dst.as_path(), Need::Change),
            ],
            &failure.error,
            budget,
        );
        report.failed.push((
            Path::new(name).join(inside).to_string_lossy().into_owned(),
            error,
        ));
        report.retry.push(RetryItem {
            src: failure.src,
            dst: failure.dst,
        });
    }
}

fn landings_of(src: &Path, dst: &Path) -> Vec<(PathBuf, PathBuf)> {
    walkdir::WalkDir::new(src)
        .follow_links(false)
        .into_iter()
        .flatten()
        .map(|e| {
            let rel = e.path().strip_prefix(src).unwrap_or(Path::new(""));
            let to = if rel.as_os_str().is_empty() {
                dst.to_path_buf()
            } else {
                dst.join(rel)
            };
            (e, to)
        })
        .filter(|(e, to)| !e.file_type().is_dir() || to.symlink_metadata().is_err())
        .map(|(e, to)| (e.into_path(), to))
        .collect()
}

struct Claim {
    existed: bool,
    key: Option<(EntryId, String)>,
}

fn claim_of(step: &Step, kind: BatchKind) -> Claim {
    let (Some(dir), BatchKind::Copy | BatchKind::Move) = (step.dir, kind) else {
        return Claim {
            existed: false,
            key: None,
        };
    };
    let target = dir.join(&step.target);
    match target.symlink_metadata() {
        Ok(meta) => Claim {
            existed: true,
            key: entry_id(&target, &meta).map(|id| (id, step.target.to_lowercase())),
        },
        Err(_) => Claim {
            existed: false,
            key: None,
        },
    }
}

fn moved_landings(landings: &[(PathBuf, PathBuf)], report: &mut BatchReport) {
    report.moved_over.extend(
        landings
            .iter()
            .filter(|(from, _)| from.symlink_metadata().is_err())
            .cloned(),
    );
}

fn run_steps(
    kind: BatchKind,
    steps: &[Step],
    policy: OverwritePolicy,
    progress: &Progress,
    check_space: bool,
) -> BatchReport {
    let remote = remote_steps(steps);
    let claims: Vec<Claim> = steps.iter().map(|step| claim_of(step, kind)).collect();
    let quick: Vec<bool> = remote
        .iter()
        .zip(&claims)
        .map(|(far, claim)| kind == BatchKind::Move && !far && !claim.existed)
        .collect();
    let measured: Vec<&Path> = steps
        .iter()
        .zip(&quick)
        .filter(|(_, quick)| !**quick)
        .map(|(step, _)| step.src)
        .collect();
    let mut sizes = paths_size(&measured).into_iter();
    let summaries: Vec<DirSizeSummary> = quick
        .iter()
        .map(|quick| match quick {
            true => DirSizeSummary::default(),
            false => sizes.next().unwrap_or_default(),
        })
        .collect();
    if check_space && matches!(kind, BatchKind::Copy | BatchKind::Move) {
        let bytes: Vec<u64> = summaries.iter().map(|s| s.bytes).collect();
        let short =
            short_of_space(steps, &bytes, &remote, policy).filter(|_| !progress.is_cancelled());
        if let Some((dir, needed, free)) = short {
            let mut report = BatchReport::default();
            report.failed.push((
                name_of(dir),
                format!(
                    "needs {}, {} free on the target disk",
                    fmt_size(Some(needed)),
                    fmt_size(Some(free))
                ),
            ));
            report.retry = steps
                .iter()
                .filter_map(|s| {
                    let dir = s.dir?;
                    Some(RetryItem {
                        src: s.src.to_path_buf(),
                        dst: destination(dir, s.src, &s.target, policy),
                    })
                })
                .collect();
            return report;
        }
    }
    let sizes: Vec<u64> = summaries.iter().map(|s| s.files.max(1)).collect();
    if matches!(kind, BatchKind::Copy | BatchKind::Move) {
        progress
            .bytes_total
            .store(summaries.iter().map(|s| s.bytes).sum(), Ordering::Relaxed);
    }
    progress
        .total
        .store(sizes.iter().sum::<u64>().max(1), Ordering::Relaxed);
    let mut report = BatchReport::default();
    let budget = Budget::start();
    let mut taken: HashSet<(EntryId, String)> = HashSet::new();
    let mut next_number: HashMap<(&Path, &str, bool), u64> = HashMap::new();
    for ((((step, files), summary), claim), &quick_step) in steps
        .iter()
        .zip(sizes)
        .zip(&summaries)
        .zip(&claims)
        .zip(&quick)
    {
        let (src, dest_dir) = (step.src, step.dir);
        let counted = Cell::new((files, summary.bytes));
        let count_on_copy = || {
            if quick_step {
                let real = path_size(src);
                let real_files = real.files.max(1);
                progress.total.fetch_add(real_files - 1, Ordering::Relaxed);
                progress
                    .bytes_total
                    .fetch_add(real.bytes, Ordering::Relaxed);
                counted.set((real_files, real.bytes));
            }
        };
        let bytes_before = progress.bytes_finished.load(Ordering::Relaxed);
        progress.wait_if_paused();
        if progress.is_cancelled() {
            report.cancelled = true;
            break;
        }
        let name = name_of(src);
        progress.set_current(&name);
        let before = progress.done.load(Ordering::Relaxed);
        let mut moved_to: Option<PathBuf> = None;
        let mut replaced = false;
        let mut landings: Vec<(PathBuf, PathBuf)> = Vec::new();
        let mut trashed: Option<Change> = None;
        let was = (kind == BatchKind::Move)
            .then(|| crate::undo::folder_stamp_of(src))
            .flatten();
        let result: Result<Option<TransferOut>, String> = match (kind, dest_dir) {
            (BatchKind::Copy | BatchKind::Move, Some(dir)) => {
                let twin = claim.key.as_ref().is_some_and(|key| taken.contains(key));
                let made_now = !claim.existed && dir.join(&step.target).symlink_metadata().is_ok();
                let kept_both = policy == OverwritePolicy::KeepBoth
                    && dir.join(&step.target).symlink_metadata().is_ok();
                let dst = if twin || made_now || kept_both {
                    let slot = (dir, step.target.as_str(), is_folder(src));
                    let from = next_number.get(&slot).copied().unwrap_or(2);
                    let (dst, n) = free_beside(dir, slot.2, &step.target, from);
                    next_number.insert(slot, n + 1);
                    dst
                } else {
                    dir.join(&step.target)
                };
                if let (false, Some(key)) = (twin, &claim.key) {
                    taken.insert(key.clone());
                }
                if dst.starts_with(src) {
                    Err("can't put a folder inside itself".into())
                } else {
                    replaced = (claim.existed || made_now) && dst.symlink_metadata().is_ok();
                    moved_to = Some(dst.clone());
                    if replaced && kind == BatchKind::Move {
                        landings = landings_of(src, &dst);
                    }
                    let out = if kind == BatchKind::Copy {
                        copy(progress, src, &dst, policy)
                    } else {
                        move_path_then(progress, src, &dst, policy, &count_on_copy)
                    };
                    Ok(Some(out))
                }
            }
            (BatchKind::Copy | BatchKind::Move | BatchKind::Extract, None) => {
                Err("no destination".into())
            }
            (BatchKind::Extract, Some(dir)) => {
                let out = extract_target(src, dir);
                crate::services::fs_archive::extract_archive_with(src, &out, &|| {
                    progress.is_cancelled()
                })
                .map(|_| None)
                .map_err(|e| {
                    if e.is::<Cancelled>() {
                        report.cancelled = true;
                    }
                    if let Some(locked) = e.downcast_ref::<Locked>() {
                        let _ = std::fs::remove_dir_all(&out);
                        report.retry.push(RetryItem {
                            src: src.to_path_buf(),
                            dst: out,
                        });
                        report.locked.get_or_insert_with(|| locked.clone());
                    }
                    e.to_string()
                })
            }
            (BatchKind::Compress | BatchKind::Encrypt | BatchKind::Decrypt, _) => Ok(None),
            (BatchKind::Trash | BatchKind::Delete, _) => {
                if kind == BatchKind::Trash {
                    trashed = Change::trashed(src);
                }
                delete_path(&src.to_string_lossy(), kind == BatchKind::Trash, None)
                    .map(|_| None)
                    .map_err(|e| explain(&[(src, Need::Change)], &e.to_string(), &budget))
            }
        };
        moved_landings(&landings, &mut report);
        match result {
            Ok(Some(mut out)) => {
                let clean = out.failures.is_empty();
                record_failures(
                    &mut report,
                    src,
                    &name,
                    std::mem::take(&mut out.failures),
                    source_need(kind),
                    &budget,
                );
                if out.cancelled == Some(true) {
                    report.cancelled = true;
                    break;
                }
                if !out.ok {
                    let mut paths = vec![(src, source_need(kind))];
                    paths.extend(moved_to.as_deref().map(|dst| (dst, Need::Change)));
                    let error = explain(
                        &paths,
                        &out.error.unwrap_or_else(|| "failed".into()),
                        &budget,
                    );
                    report.failed.push((name, error));
                    report.retry.extend(moved_to.map(|dst| RetryItem {
                        src: src.to_path_buf(),
                        dst,
                    }));
                } else {
                    report.skipped += out.skipped.unwrap_or(0);
                    if out.src_kept != Some(true) && clean {
                        report.done += 1;
                    }
                    if out.skipped.unwrap_or(0) == 0 && out.src_kept != Some(true) && !replaced {
                        report
                            .changes
                            .extend(landed(kind, src, moved_to.as_deref(), was));
                    } else if out.src_kept == Some(true) && !replaced {
                        report.changes.extend(
                            out.moved
                                .iter()
                                .filter_map(|(from, to)| Change::moved(from, to)),
                        );
                    }
                }
            }
            Ok(None) => {
                report.done += 1;
                report.changes.extend(trashed);
            }
            Err(_) if report.cancelled => break,
            Err(err) => report.failed.push((name, err)),
        }
        let (counted_files, counted_bytes) = counted.get();
        let target = before + counted_files;
        progress.done.fetch_max(target, Ordering::Relaxed);
        progress.bytes_file.store(0, Ordering::Relaxed);
        progress
            .bytes_finished
            .fetch_max(bytes_before + counted_bytes, Ordering::Relaxed);
    }
    report
}

pub fn is_archive(path: &Path) -> bool {
    kind_of(&path.to_string_lossy()).is_some()
}

fn unique(dir: &Path, stem: &str, ext: &str) -> PathBuf {
    let mut n = 1;
    loop {
        let name = if n == 1 {
            format!("{stem}{ext}")
        } else {
            format!("{stem} {n}{ext}")
        };
        let p = dir.join(name);
        if p.symlink_metadata().is_err() {
            return p;
        }
        n += 1;
    }
}

fn archive_stem(path: &Path) -> String {
    stem_of(&name_of(path)).to_string()
}

pub fn extract_target(archive: &Path, dir: &Path) -> PathBuf {
    unique(dir, &archive_stem(archive), "")
}

pub fn archive_target(sources: &[PathBuf], dir: &Path) -> PathBuf {
    archive_target_as(sources, dir, Format::Zip)
}

pub fn archive_target_as(sources: &[PathBuf], dir: &Path, format: Format) -> PathBuf {
    let stem = match sources {
        [one] => {
            let name = name_of(one);
            if one.is_dir() {
                name
            } else {
                match name.rfind('.') {
                    Some(i) if i > 0 => name[..i].to_string(),
                    _ => name,
                }
            }
        }
        _ => "Archive".to_string(),
    };
    unique(dir, &stem, format.extension())
}

pub fn compress(
    sources: &[PathBuf],
    dest_dir: Option<&Path>,
    lock: Option<&ZipLock>,
    progress: &Progress,
) -> BatchReport {
    pack(sources, dest_dir, Packing::default(), progress, |target| {
        crate::services::fs_archive::compress_zip_locked(sources, target, lock)
    })
}

pub fn compress_as(
    sources: &[PathBuf],
    dest_dir: Option<&Path>,
    packing: Packing,
    progress: &Progress,
) -> BatchReport {
    pack(sources, dest_dir, packing, progress, |target| {
        crate::services::fs_archive::compress_as(sources, target, packing, &|| {
            progress.is_cancelled()
        })
    })
}

fn pack(
    sources: &[PathBuf],
    dest_dir: Option<&Path>,
    packing: Packing,
    progress: &Progress,
    write: impl FnOnce(&Path) -> anyhow::Result<()>,
) -> BatchReport {
    let mut report = BatchReport::default();
    progress.total.store(1, Ordering::Relaxed);
    let Some(dir) = dest_dir.or_else(|| sources.first().and_then(|s| s.parent())) else {
        report
            .failed
            .push(("archive".into(), "no destination".into()));
        return report;
    };
    let target = archive_target_as(sources, dir, packing.format);
    progress.set_current(&name_of(&target));
    match write(&target) {
        Ok(()) => report.done = sources.len(),
        Err(e) if e.is::<Cancelled>() => report.cancelled = true,
        Err(e) => {
            report.failed.push((name_of(&target), e.to_string()));
        }
    }
    progress.done.store(1, Ordering::Relaxed);
    report
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::sync::Arc;

    use crate::services::fs_transfer::REFUSE_RENAME;

    fn tree() -> (tempfile::TempDir, PathBuf, PathBuf) {
        let tmp = tempfile::tempdir().unwrap();
        let src = tmp.path().join("src");
        let dst = tmp.path().join("dst");
        fs::create_dir_all(src.join("folder/inner")).unwrap();
        fs::create_dir_all(&dst).unwrap();
        fs::write(src.join("a.txt"), "a").unwrap();
        fs::write(src.join("folder/b.txt"), "bb").unwrap();
        fs::write(src.join("folder/inner/c.txt"), "ccc").unwrap();
        (tmp, src, dst)
    }

    #[test]
    fn copies_with_progress() {
        let (_tmp, src, dst) = tree();
        let p = Progress::default();
        let items = vec![src.join("a.txt"), src.join("folder")];
        let report = run(
            BatchKind::Copy,
            &items,
            Some(&dst),
            OverwritePolicy::Overwrite,
            &p,
        );
        assert_eq!(report.done, 2);
        assert!(report.failed.is_empty());
        assert_eq!(
            fs::read_to_string(dst.join("folder/inner/c.txt")).unwrap(),
            "ccc"
        );
        assert_eq!(p.total.load(Ordering::Relaxed), 3);
        assert_eq!(p.fraction(), 1.0);
        assert!(src.join("a.txt").exists());
        assert_eq!(report.summary(BatchKind::Copy), "Copied 2 items.");
    }

    #[test]
    fn moves_and_reports_conflicts() {
        let (_tmp, src, dst) = tree();
        fs::write(dst.join("a.txt"), "old").unwrap();
        let items = vec![src.join("a.txt"), src.join("folder")];
        assert_eq!(conflicts(&items, &dst), vec!["a.txt".to_string()]);
        assert!(!same_place(&items, &dst));
        assert!(same_place(&items, &src));
        let p = Progress::default();
        let report = run(
            BatchKind::Move,
            &items,
            Some(&dst),
            OverwritePolicy::Skip,
            &p,
        );
        assert_eq!(report.done, 1);
        assert_eq!(report.skipped, 1);
        assert!(src.join("a.txt").exists());
        assert!(!src.join("folder").exists());
        assert_eq!(fs::read_to_string(dst.join("a.txt")).unwrap(), "old");
        assert!(report
            .summary(BatchKind::Move)
            .contains("Skipped 1 existing"));
    }

    #[test]
    fn a_transfer_that_replaced_a_file_is_not_recorded_for_undo() {
        let (_tmp, src, dst) = tree();
        fs::write(dst.join("a.txt"), "old").unwrap();
        for kind in [BatchKind::Copy, BatchKind::Move] {
            fs::write(src.join("a.txt"), "new").unwrap();
            let report = run(
                kind,
                &[src.join("a.txt")],
                Some(&dst),
                OverwritePolicy::Overwrite,
                &Progress::default(),
            );
            assert_eq!(report.done, 1);
            assert!(report.changes.is_empty());
            assert_eq!(fs::read_to_string(dst.join("a.txt")).unwrap(), "new");
        }
        let fresh = run(
            BatchKind::Copy,
            &[src.join("folder")],
            Some(&dst),
            OverwritePolicy::Overwrite,
            &Progress::default(),
        );
        assert_eq!(fresh.changes.len(), 1);
    }

    #[test]
    fn a_trash_batch_that_fails_records_nothing_for_undo() {
        #[cfg(target_os = "macos")]
        let _trash = crate::trash_view::tests::lock();
        let (_tmp, src, _dst) = tree();
        let report = run(
            BatchKind::Trash,
            &[src.join("missing.txt")],
            None,
            OverwritePolicy::Overwrite,
            &Progress::default(),
        );
        assert_eq!(report.failed.len(), 1);
        assert!(report.changes.is_empty());
    }

    #[test]
    fn refuses_folder_into_itself() {
        let (_tmp, src, _dst) = tree();
        let p = Progress::default();
        let items = vec![src.join("folder")];
        let inside = src.join("folder/inner");
        let report = run(
            BatchKind::Copy,
            &items,
            Some(&inside),
            OverwritePolicy::Overwrite,
            &p,
        );
        assert_eq!(report.done, 0);
        assert_eq!(report.failed.len(), 1);
        assert_eq!(report.summary(BatchKind::Copy), "Copied 0 items. 1 failed.");
        assert_eq!(
            report.summary(BatchKind::Trash),
            "Moved to Trash 0 items. 1 failed."
        );
        let none = run(
            BatchKind::Move,
            &items,
            None,
            OverwritePolicy::Overwrite,
            &p,
        );
        assert_eq!(none.failed[0].1, "no destination");
    }

    #[test]
    fn deletes_permanently() {
        let (_tmp, src, _dst) = tree();
        let p = Progress::default();
        let items = vec![src.join("a.txt"), src.join("folder")];
        let report = run(
            BatchKind::Delete,
            &items,
            None,
            OverwritePolicy::Overwrite,
            &p,
        );
        assert_eq!(report.done, 2);
        assert!(!src.join("folder").exists());
        assert_eq!(BatchKind::Delete.verb(), "Deleting");
        assert_eq!(BatchKind::Trash.past(), "Moved to Trash");
        assert_eq!(BatchKind::Copy.verb(), "Copying");
        assert_eq!(BatchKind::Move.verb(), "Moving");
        assert_eq!(BatchKind::Trash.verb(), "Moving to Trash");
    }

    #[test]
    fn cancel_stops_before_next_item() {
        let (_tmp, src, dst) = tree();
        let p = Progress::default();
        p.cancel();
        assert!(p.is_aborted());
        let report = run(
            BatchKind::Copy,
            &[src.join("a.txt")],
            Some(&dst),
            OverwritePolicy::Overwrite,
            &p,
        );
        assert!(report.cancelled);
        assert_eq!(report.summary(BatchKind::Copy), "Cancelled after 0 items.");
        assert_eq!(Progress::default().fraction(), 0.0);
    }

    #[test]
    fn sink_counts_done_and_skip() {
        let p = Progress::default();
        p.emit(serde_json::json!({"type": "done", "path": "x"}));
        p.emit(serde_json::json!({"type": "skip", "path": "y"}));
        p.emit(serde_json::json!({"type": "file", "path": "z"}));
        assert_eq!(p.done.load(Ordering::Relaxed), 2);
        p.bytes_total.store(100, Ordering::Relaxed);
        p.emit(serde_json::json!({"type": "file", "path": "z", "bytes": 25, "total": 50}));
        assert_eq!(p.bytes_done(), 25);
        assert_eq!(p.fraction(), 0.25);
        p.emit(serde_json::json!({"type": "done", "path": "z"}));
        assert_eq!(p.bytes_done(), 50);
        assert_eq!(*p.current.lock(), "z");
    }

    #[test]
    fn start_event_sets_the_totals() {
        let p = Progress::default();
        p.emit(serde_json::json!({"type": "start", "files": 4, "bytes": 800}));
        assert_eq!(p.total.load(Ordering::Relaxed), 4);
        assert_eq!(p.bytes_total.load(Ordering::Relaxed), 800);
        p.emit(serde_json::json!({"type": "start", "files": 0, "bytes": 0}));
        assert_eq!(p.total.load(Ordering::Relaxed), 1);
    }

    #[test]
    fn keep_both_on_many_files_and_a_folder_with_one_name_numbers_each_kind_from_two() {
        let tmp = tempfile::tempdir().unwrap();
        let dst = tmp.path().join("dst");
        fs::create_dir(&dst).unwrap();
        fs::write(dst.join("same.txt"), "old").unwrap();
        let mut items = Vec::new();
        for i in 0..40 {
            let dir = tmp.path().join(format!("s{i:02}"));
            fs::create_dir(&dir).unwrap();
            fs::write(dir.join("same.txt"), i.to_string()).unwrap();
            items.push(dir.join("same.txt"));
        }
        let folder = tmp.path().join("f").join("same.txt");
        fs::create_dir_all(&folder).unwrap();
        items.insert(20, folder);
        let report = run(
            BatchKind::Copy,
            &items,
            Some(&dst),
            OverwritePolicy::KeepBoth,
            &Progress::default(),
        );
        assert_eq!(report.done, 41);
        assert_eq!(fs::read_to_string(dst.join("same.txt")).unwrap(), "old");
        for i in 0..40 {
            let name = format!("same ({}).txt", i + 2);
            assert_eq!(fs::read_to_string(dst.join(name)).unwrap(), i.to_string());
        }
        assert!(dst.join("same.txt (2)").is_dir());
        assert_eq!(fs::read_dir(&dst).unwrap().count(), 42);
    }

    #[test]
    fn keep_both_copies_beside_existing_file_and_folder() {
        let (_tmp, src, dst) = tree();
        fs::write(dst.join("a.txt"), "old").unwrap();
        fs::create_dir_all(dst.join("folder")).unwrap();
        fs::write(dst.join("folder/keep.txt"), "keep").unwrap();
        let items = vec![src.join("a.txt"), src.join("folder")];
        let report = run(
            BatchKind::Copy,
            &items,
            Some(&dst),
            OverwritePolicy::KeepBoth,
            &Progress::default(),
        );
        assert_eq!(report.done, 2);
        assert_eq!(report.skipped, 0);
        assert!(report.failed.is_empty());
        assert_eq!(fs::read_to_string(dst.join("a.txt")).unwrap(), "old");
        assert_eq!(fs::read_to_string(dst.join("a (2).txt")).unwrap(), "a");
        assert_eq!(
            fs::read_to_string(dst.join("folder/keep.txt")).unwrap(),
            "keep"
        );
        assert_eq!(
            fs::read_to_string(dst.join("folder (2)/inner/c.txt")).unwrap(),
            "ccc"
        );
        assert!(src.join("folder/inner/c.txt").exists());
    }

    #[test]
    fn keep_both_moves_beside_existing_file() {
        let (_tmp, src, dst) = tree();
        fs::write(dst.join("a.txt"), "old").unwrap();
        let items = vec![src.join("a.txt")];
        let report = run(
            BatchKind::Move,
            &items,
            Some(&dst),
            OverwritePolicy::KeepBoth,
            &Progress::default(),
        );
        assert_eq!(report.done, 1);
        assert!(!src.join("a.txt").exists());
        assert_eq!(fs::read_to_string(dst.join("a.txt")).unwrap(), "old");
        assert_eq!(fs::read_to_string(dst.join("a (2).txt")).unwrap(), "a");
    }

    #[test]
    fn engine_never_overwrites_under_keep_both() {
        let (_tmp, src, dst) = tree();
        fs::write(dst.join("a.txt"), "old").unwrap();
        let out = copy(
            &Progress::default(),
            &src.join("a.txt"),
            &dst.join("a.txt"),
            OverwritePolicy::KeepBoth,
        );
        assert!(out.ok);
        assert_eq!(out.skipped, Some(1));
        assert_eq!(fs::read_to_string(dst.join("a.txt")).unwrap(), "old");
    }

    #[test]
    fn renamed_source_lands_under_its_new_name() {
        let (_tmp, src, dst) = tree();
        fs::write(dst.join("a.txt"), "old").unwrap();
        let items = vec![src.join("a.txt"), src.join("folder")];
        let renames = vec![(src.join("a.txt"), "renamed.txt".to_string())];
        let report = run_renamed(
            BatchKind::Copy,
            &items,
            Some(&dst),
            OverwritePolicy::Skip,
            &renames,
            &Progress::default(),
        );
        assert_eq!(report.done, 2);
        assert!(report.failed.is_empty());
        assert_eq!(fs::read_to_string(dst.join("renamed.txt")).unwrap(), "a");
        assert_eq!(fs::read_to_string(dst.join("a.txt")).unwrap(), "old");
        assert_eq!(
            fs::read_to_string(dst.join("folder/inner/c.txt")).unwrap(),
            "ccc"
        );
    }

    #[test]
    fn replace_if_newer_applies_one_choice_to_every_clash_in_the_job() {
        let tmp = tempfile::tempdir().unwrap();
        let src = tmp.path().join("src");
        let dst = tmp.path().join("dst");
        fs::create_dir_all(src.join("folder")).unwrap();
        fs::create_dir_all(dst.join("folder")).unwrap();
        let stamp = |path: PathBuf, body: &str, secs: i64| {
            fs::write(&path, body).unwrap();
            filetime::set_file_mtime(path, filetime::FileTime::from_unix_time(secs, 0)).unwrap();
        };
        stamp(src.join("one.txt"), "new one", 3_000);
        stamp(dst.join("one.txt"), "old one", 1_000);
        stamp(src.join("two.txt"), "old two", 1_000);
        stamp(dst.join("two.txt"), "new two", 3_000);
        stamp(src.join("folder/deep.txt"), "new deep", 3_000);
        stamp(dst.join("folder/deep.txt"), "old deep", 1_000);
        stamp(src.join("folder/kept.txt"), "old kept", 1_000);
        stamp(dst.join("folder/kept.txt"), "new kept", 3_000);
        let items = vec![src.join("one.txt"), src.join("two.txt"), src.join("folder")];

        let report = run(
            BatchKind::Copy,
            &items,
            Some(&dst),
            OverwritePolicy::ReplaceIfNewer,
            &Progress::default(),
        );

        assert!(report.failed.is_empty());
        assert_eq!(fs::read_to_string(dst.join("one.txt")).unwrap(), "new one");
        assert_eq!(fs::read_to_string(dst.join("two.txt")).unwrap(), "new two");
        assert_eq!(
            fs::read_to_string(dst.join("folder/deep.txt")).unwrap(),
            "new deep"
        );
        assert_eq!(
            fs::read_to_string(dst.join("folder/kept.txt")).unwrap(),
            "new kept"
        );
        assert_eq!(report.skipped, 2);
    }

    #[test]
    fn compress_then_extract_round_trips() {
        let (_tmp, src, dst) = tree();
        let p = Progress::default();
        let sources = vec![src.join("a.txt"), src.join("folder")];
        let r = run(
            BatchKind::Compress,
            &sources,
            Some(&dst),
            OverwritePolicy::Skip,
            &p,
        );
        assert_eq!(r.done, 2);
        let zip = dst.join("Archive.zip");
        assert!(zip.is_file());
        assert_eq!(archive_target(&sources, &dst), dst.join("Archive 2.zip"));
        assert!(is_archive(&zip));
        let r = run(
            BatchKind::Extract,
            std::slice::from_ref(&zip),
            Some(&dst),
            OverwritePolicy::Skip,
            &p,
        );
        assert_eq!(r.done, 1, "{:?}", r.failed);
        let out = dst.join("Archive");
        assert_eq!(fs::read_to_string(out.join("a.txt")).unwrap(), "a");
        assert_eq!(
            fs::read_to_string(out.join("folder/inner/c.txt")).unwrap(),
            "ccc"
        );
        assert_eq!(extract_target(&zip, &dst), dst.join("Archive 2"));
        assert_eq!(
            archive_target(&[src.join("a.txt")], &dst),
            dst.join("a.zip")
        );
    }

    #[test]
    fn compress_as_each_format_then_extract_round_trips() {
        let (_tmp, src, dst) = tree();
        let p = Progress::default();
        for format in Format::ALL {
            let packing = Packing {
                format,
                level: crate::services::archive_format::Level::Fast,
            };
            let r = compress_as(&[src.join("folder")], Some(&dst), packing, &p);
            assert_eq!(r.done, 1, "{:?}", r.failed);
            let made = dst.join(format!("folder{}", format.extension()));
            assert!(is_archive(&made));
            assert_eq!(extract_target(&made, &dst), dst.join("folder"));
            let r = run(
                BatchKind::Extract,
                std::slice::from_ref(&made),
                Some(&dst),
                OverwritePolicy::Skip,
                &p,
            );
            assert_eq!(r.done, 1, "{:?}", r.failed);
            let out = dst.join("folder");
            assert_eq!(
                fs::read_to_string(out.join("folder/inner/c.txt")).unwrap(),
                "ccc"
            );
            fs::remove_dir_all(out).unwrap();
        }
    }

    #[test]
    fn a_cancelled_compress_or_extract_reports_cancelled_and_leaves_nothing() {
        let (_tmp, src, dst) = tree();
        let p = Progress::default();
        p.cancel();
        let packing = Packing {
            format: Format::TarZst,
            level: crate::services::archive_format::Level::Fast,
        };
        let r = compress_as(&[src.join("folder")], Some(&dst), packing, &p);
        assert!(r.cancelled);
        assert!(r.failed.is_empty());
        assert!(!dst.join("folder.tar.zst").exists());

        let many = src.join("many");
        fs::create_dir_all(&many).unwrap();
        for i in 0..3000 {
            fs::write(many.join(format!("{i}.txt")), [b'x'; 1024]).unwrap();
        }
        let packed = dst.join("many.tar.zst");
        let quiet = Progress::default();
        assert_eq!(compress_as(&[many], Some(&dst), packing, &quiet).done, 1);
        let p = Progress::default();
        let out = dst.join("many");
        let done = std::sync::atomic::AtomicBool::new(false);
        let r = std::thread::scope(|scope| {
            scope.spawn(|| {
                while !out.join("many").exists() && !done.load(Ordering::SeqCst) {
                    std::thread::sleep(Duration::from_millis(1));
                }
                p.cancel();
            });
            let r = run(
                BatchKind::Extract,
                std::slice::from_ref(&packed),
                Some(&dst),
                OverwritePolicy::Skip,
                &p,
            );
            done.store(true, Ordering::SeqCst);
            r
        });
        assert!(r.cancelled);
        assert!(r.failed.is_empty(), "{:?}", r.failed);
        assert!(!out.exists());
    }

    #[test]
    fn a_zip_that_needs_another_password_leaves_no_output_and_extracts_on_retry() {
        use crate::services::zip_lock::{self, tests::made_up, tests::two_lock_zip};
        let _serial = zip_lock::tests::serial();
        let (_tmp, src, dst) = tree();
        let p = Progress::default();
        let plain = run(
            BatchKind::Compress,
            &[src.join("a.txt")],
            Some(&src),
            OverwritePolicy::Skip,
            &p,
        );
        assert_eq!(plain.done, 1);
        let zip = src.join("two.zip");
        let (small, big) = (made_up(), made_up());
        two_lock_zip(&zip, &small, &big);
        zip_lock::remember(&zip, &small);

        let report = run(
            BatchKind::Extract,
            &[zip.clone(), src.join("a.zip")],
            Some(&dst),
            OverwritePolicy::Skip,
            &p,
        );
        let locked = Locked {
            archive: zip.clone(),
            entry: Some("big.txt".into()),
        };
        assert_eq!(report.locked, Some(locked.clone()));
        assert_eq!(report.failed, [("two.zip".to_string(), locked.to_string())]);
        assert_eq!(
            report.retry,
            [RetryItem {
                src: zip.clone(),
                dst: dst.join("two"),
            }]
        );
        assert!(!dst.join("two").exists());
        assert_eq!(report.done, 1);
        assert_eq!(
            fs::read_to_string(dst.join("a").join("a.txt")).unwrap(),
            "a"
        );

        zip_lock::remember(&zip, &big);
        let again = retry(BatchKind::Extract, &report.retry, OverwritePolicy::Skip, &p);
        assert!(again.failed.is_empty(), "{:?}", again.failed);
        assert_eq!(again.locked, None);
        assert_eq!(
            fs::read(dst.join("two").join("small.txt")).unwrap(),
            b"small words"
        );
        assert_eq!(
            fs::read(dst.join("two").join("big.txt")).unwrap(),
            [b'y'; 4096]
        );
        zip_lock::keep_only(&[]);
    }

    fn flat(names: &[&str]) -> (tempfile::TempDir, PathBuf, PathBuf) {
        let tmp = tempfile::tempdir().unwrap();
        let src = tmp.path().join("src");
        let dst = tmp.path().join("dst");
        fs::create_dir_all(src.join("folder")).unwrap();
        fs::create_dir_all(dst.join("folder")).unwrap();
        for name in names {
            fs::write(src.join("folder").join(name), format!("data of {name}")).unwrap();
        }
        (tmp, src, dst)
    }

    fn age(path: &Path) {
        filetime::set_file_mtime(path, filetime::FileTime::from_unix_time(1_000_000_000, 0))
            .unwrap();
    }

    fn mtime(path: &Path) -> i64 {
        filetime::FileTime::from_last_modification_time(&fs::metadata(path).unwrap()).unix_seconds()
    }

    #[test]
    fn speed_is_bytes_over_active_time() {
        assert_eq!(speed(0, Duration::from_secs(1)), None);
        assert_eq!(speed(100, Duration::ZERO), None);
        assert_eq!(speed(1, Duration::from_secs(10)), None);
        assert_eq!(speed(1000, Duration::from_secs(2)), Some(500));
        assert_eq!(speed(1000, Duration::from_millis(500)), Some(2000));
    }

    #[test]
    fn time_left_is_remaining_bytes_over_speed_rounded_up() {
        assert_eq!(time_left(1000, 0), None);
        assert_eq!(time_left(0, 100), Some(Duration::ZERO));
        assert_eq!(time_left(1000, 100), Some(Duration::from_secs(10)));
        assert_eq!(time_left(1001, 100), Some(Duration::from_secs(11)));
    }

    #[test]
    fn active_time_leaves_out_the_time_spent_paused() {
        let start = Instant::now();
        let running = Gate {
            started: start,
            paused_at: None,
            paused_for: Duration::from_secs(3),
        };
        assert_eq!(
            running.active(start + Duration::from_secs(10)),
            Duration::from_secs(7)
        );
        let paused = Gate {
            started: start,
            paused_at: Some(start + Duration::from_secs(10)),
            paused_for: Duration::from_secs(2),
        };
        assert_eq!(
            paused.active(start + Duration::from_secs(100)),
            Duration::from_secs(8)
        );
        assert_eq!(running.active(start), Duration::ZERO);
    }

    #[test]
    fn pause_freezes_the_clock_and_resume_restarts_it() {
        let p = Progress::default();
        assert!(!p.is_paused());
        p.pause();
        p.pause();
        assert!(p.is_paused());
        let frozen = p.active_time();
        std::thread::sleep(Duration::from_millis(30));
        assert_eq!(p.active_time(), frozen);
        p.resume();
        assert!(!p.is_paused());
        std::thread::sleep(Duration::from_millis(30));
        assert!(p.active_time() > frozen);
        p.resume();
        assert!(!p.is_paused());
    }

    #[test]
    fn speed_and_time_left_follow_the_bytes_done() {
        let p = Progress::default();
        assert_eq!(p.speed(), None);
        assert_eq!(p.time_left(), None);
        p.bytes_total.store(4_000_000, Ordering::Relaxed);
        p.emit(serde_json::json!({"type": "file", "path": "x", "bytes": 1_000_000, "total": 4_000_000}));
        std::thread::sleep(Duration::from_millis(20));
        let speed = p.speed().unwrap();
        assert!(speed > 0);
        let left = p.time_left().unwrap();
        assert!(left >= Duration::from_secs(3_000_000 / speed));
        p.emit(serde_json::json!({"type": "file", "path": "x", "bytes": 9_000_000, "total": 4_000_000}));
        assert_eq!(p.time_left(), Some(Duration::ZERO));
    }

    #[test]
    fn a_bucket_starts_empty_refills_at_its_rate_and_holds_at_most_one_second() {
        let start = Instant::now();
        let mut bucket = Bucket::new(1_000, start);
        assert_eq!(bucket.take(500, start), Duration::from_millis(500));
        assert_eq!(
            bucket.take(0, start + Duration::from_millis(500)),
            Duration::ZERO
        );
        assert_eq!(
            bucket.take(2_000, start + Duration::from_secs(60)),
            Duration::from_secs(1)
        );
    }

    #[test]
    fn a_speed_limit_slows_the_copy_and_none_leaves_it_alone() {
        let p = Progress::default();
        let quick = Instant::now();
        p.throttle(1 << 30);
        assert!(quick.elapsed() < Duration::from_millis(50));

        p.set_limit(1);
        let slow = Instant::now();
        p.throttle(100 * 1024);
        assert!(slow.elapsed() >= Duration::from_millis(80));

        p.set_limit(0);
        let off = Instant::now();
        p.throttle(1 << 30);
        assert!(off.elapsed() < Duration::from_millis(50));
    }

    #[test]
    fn the_largest_limit_and_the_largest_chunk_neither_overflow_nor_stall() {
        let p = Progress::default();
        p.set_limit(u32::MAX);
        let quick = Instant::now();
        p.throttle(64 << 20);
        assert!(quick.elapsed() < Duration::from_millis(50));
        let start = Instant::now();
        let mut bucket = Bucket::new(1 << 20, start);
        let wait = bucket.take(u64::MAX, start);
        assert!(wait > Duration::from_secs(1 << 40));
    }

    #[test]
    fn cancel_cuts_a_speed_limit_wait_short() {
        let p = Arc::new(Progress::default());
        p.set_limit(1);
        let waiter = {
            let p = p.clone();
            std::thread::spawn(move || p.throttle(100 << 20))
        };
        std::thread::sleep(Duration::from_millis(50));
        assert!(!waiter.is_finished());
        p.cancel();
        waiter.join().unwrap();
        let after = Instant::now();
        p.throttle(100 << 20);
        assert!(after.elapsed() < Duration::from_millis(50));
    }

    #[test]
    fn wait_if_paused_blocks_until_resume_and_returns_at_once_when_running() {
        let p = Arc::new(Progress::default());
        p.wait_if_paused();
        p.pause();
        let waiter = {
            let p = p.clone();
            std::thread::spawn(move || p.wait_if_paused())
        };
        std::thread::sleep(Duration::from_millis(50));
        assert!(!waiter.is_finished());
        p.resume();
        waiter.join().unwrap();
    }

    #[test]
    fn cancel_wakes_a_paused_wait() {
        let p = Arc::new(Progress::default());
        p.pause();
        let waiter = {
            let p = p.clone();
            std::thread::spawn(move || ProgressSink::wait_if_paused(&*p))
        };
        std::thread::sleep(Duration::from_millis(50));
        assert!(!waiter.is_finished());
        p.cancel();
        waiter.join().unwrap();
        assert!(p.is_paused());
    }

    #[test]
    fn a_paused_batch_copies_nothing_until_resumed() {
        let (_tmp, src, dst) = tree();
        let p = Progress::default();
        p.pause();
        let items = vec![src.join("a.txt"), src.join("folder")];
        let report = std::thread::scope(|scope| {
            let job = scope.spawn(|| {
                run(
                    BatchKind::Copy,
                    &items,
                    Some(&dst),
                    OverwritePolicy::Overwrite,
                    &p,
                )
            });
            std::thread::sleep(Duration::from_millis(80));
            assert!(!job.is_finished());
            assert_eq!(fs::read_dir(&dst).unwrap().count(), 0);
            p.resume();
            job.join().unwrap()
        });
        assert_eq!(report.done, 2);
        assert_eq!(fs::read_to_string(dst.join("a.txt")).unwrap(), "a");
        assert_eq!(
            fs::read_to_string(dst.join("folder/inner/c.txt")).unwrap(),
            "ccc"
        );
    }

    #[test]
    fn a_batch_paused_between_items_holds_nothing_open_and_reports_vanished_sources() {
        let (_tmp, src, dst) = tree();
        let p = Progress::default();
        p.pause();
        let items = vec![src.join("a.txt"), src.join("folder")];
        let report = std::thread::scope(|scope| {
            let job = scope.spawn(|| {
                run(
                    BatchKind::Copy,
                    &items,
                    Some(&dst),
                    OverwritePolicy::Overwrite,
                    &p,
                )
            });
            std::thread::sleep(Duration::from_millis(50));
            fs::rename(src.join("a.txt"), src.join("moved.txt")).unwrap();
            fs::remove_dir_all(src.join("folder")).unwrap();
            p.resume();
            job.join().unwrap()
        });
        assert_eq!(report.done, 0);
        assert_eq!(report.failed.len(), 2);
        assert!(!report.cancelled);
        assert!(src.join("moved.txt").exists());
    }

    struct PauseAfterFirstFile {
        finished: AtomicBool,
        renamed: AtomicBool,
        folder: PathBuf,
        moved: PathBuf,
    }

    impl ProgressSink for PauseAfterFirstFile {
        fn emit(&self, payload: Value) {
            if payload["type"] == "done" {
                self.finished.store(true, Ordering::SeqCst);
            }
        }

        fn is_aborted(&self) -> bool {
            false
        }

        fn wait_if_paused(&self) {
            if self.finished.load(Ordering::SeqCst) && !self.renamed.swap(true, Ordering::SeqCst) {
                fs::rename(&self.folder, &self.moved).unwrap();
            }
        }
    }

    #[test]
    fn a_job_paused_between_files_of_one_folder_holds_no_handle_on_it() {
        let (_tmp, src, dst) = flat(&["a.txt", "b.txt", "c.txt"]);
        let sink = PauseAfterFirstFile {
            finished: AtomicBool::new(false),
            renamed: AtomicBool::new(false),
            folder: src.join("folder"),
            moved: src.join("renamed"),
        };
        let out = copy(
            &sink,
            &src.join("folder"),
            &dst.join("folder"),
            OverwritePolicy::Overwrite,
        );
        assert!(sink.renamed.load(Ordering::SeqCst));
        assert!(out.ok);
        assert_eq!(out.failures.len(), 2);
        assert_eq!(fs::read_dir(dst.join("folder")).unwrap().count(), 1);
        assert!(src.join("renamed").is_dir());
    }

    #[test]
    fn cancel_while_paused_stops_the_batch() {
        let (_tmp, src, dst) = tree();
        let p = Progress::default();
        p.pause();
        let items = vec![src.join("a.txt")];
        let report = std::thread::scope(|scope| {
            let job = scope.spawn(|| {
                run(
                    BatchKind::Copy,
                    &items,
                    Some(&dst),
                    OverwritePolicy::Overwrite,
                    &p,
                )
            });
            std::thread::sleep(Duration::from_millis(50));
            p.cancel();
            job.join().unwrap()
        });
        assert!(report.cancelled);
        assert_eq!(fs::read_dir(&dst).unwrap().count(), 0);
    }

    #[test]
    fn a_failed_file_in_a_folder_does_not_stop_the_others_and_carries_what_retry_needs() {
        let (_tmp, src, dst) = flat(&["a.txt", "b.txt", "c.txt"]);
        fs::create_dir_all(dst.join("folder/b.txt")).unwrap();
        let report = run(
            BatchKind::Copy,
            &[src.join("folder")],
            Some(&dst),
            OverwritePolicy::Overwrite,
            &Progress::default(),
        );
        assert_eq!(report.done, 0);
        assert_eq!(report.failed.len(), 1);
        assert_eq!(
            report.failed[0].0,
            Path::new("folder").join("b.txt").to_string_lossy()
        );
        assert_eq!(
            report.retry,
            vec![RetryItem {
                src: src.join("folder/b.txt"),
                dst: dst.join("folder/b.txt"),
            }]
        );
        assert_eq!(
            fs::read_to_string(dst.join("folder/a.txt")).unwrap(),
            "data of a.txt"
        );
        assert_eq!(
            fs::read_to_string(dst.join("folder/c.txt")).unwrap(),
            "data of c.txt"
        );
    }

    #[test]
    fn retry_copies_only_the_failed_files() {
        let (_tmp, src, dst) = flat(&["a.txt", "b.txt", "c.txt"]);
        fs::create_dir_all(dst.join("folder/b.txt")).unwrap();
        let first = run(
            BatchKind::Copy,
            &[src.join("folder")],
            Some(&dst),
            OverwritePolicy::Overwrite,
            &Progress::default(),
        );
        assert_eq!(first.retry.len(), 1);
        age(&dst.join("folder/a.txt"));
        age(&dst.join("folder/c.txt"));
        fs::remove_dir(dst.join("folder/b.txt")).unwrap();

        let second = retry(
            BatchKind::Copy,
            &first.retry,
            OverwritePolicy::Overwrite,
            &Progress::default(),
        );

        assert_eq!(second.done, 1);
        assert!(second.failed.is_empty(), "{:?}", second.failed);
        assert_eq!(
            fs::read_to_string(dst.join("folder/b.txt")).unwrap(),
            "data of b.txt"
        );
        assert_eq!(mtime(&dst.join("folder/a.txt")), 1_000_000_000);
        assert_eq!(mtime(&dst.join("folder/c.txt")), 1_000_000_000);
    }

    #[test]
    fn a_failed_top_level_file_is_retried_into_the_same_place_under_a_new_name() {
        let (_tmp, src, dst) = flat(&[]);
        fs::write(src.join("a.txt"), "a").unwrap();
        fs::create_dir_all(dst.join("renamed.txt")).unwrap();
        let first = run_renamed(
            BatchKind::Copy,
            &[src.join("a.txt")],
            Some(&dst),
            OverwritePolicy::Overwrite,
            &[(src.join("a.txt"), "renamed.txt".into())],
            &Progress::default(),
        );
        assert_eq!(first.failed.len(), 1);
        assert_eq!(
            first.retry,
            vec![RetryItem {
                src: src.join("a.txt"),
                dst: dst.join("renamed.txt"),
            }]
        );
        fs::remove_dir(dst.join("renamed.txt")).unwrap();
        let second = retry(
            BatchKind::Copy,
            &first.retry,
            OverwritePolicy::Overwrite,
            &Progress::default(),
        );
        assert_eq!(second.done, 1);
        assert_eq!(fs::read_to_string(dst.join("renamed.txt")).unwrap(), "a");
    }

    #[test]
    fn a_failed_move_keeps_only_the_failed_file_and_retry_moves_it() {
        let (_tmp, src, dst) = flat(&["a.txt", "b.txt"]);
        fs::write(dst.join("folder/keep.txt"), "keep").unwrap();
        fs::create_dir_all(dst.join("folder/b.txt")).unwrap();
        let first = run(
            BatchKind::Move,
            &[src.join("folder")],
            Some(&dst),
            OverwritePolicy::Overwrite,
            &Progress::default(),
        );
        assert_eq!(first.done, 0);
        assert_eq!(first.failed.len(), 1);
        assert!(first.changes.is_empty());
        assert!(!src.join("folder/a.txt").exists());
        assert_eq!(
            fs::read_to_string(dst.join("folder/a.txt")).unwrap(),
            "data of a.txt"
        );
        assert!(src.join("folder/b.txt").exists());
        fs::remove_dir(dst.join("folder/b.txt")).unwrap();

        let second = retry(
            BatchKind::Move,
            &first.retry,
            OverwritePolicy::Overwrite,
            &Progress::default(),
        );

        assert_eq!(second.done, 1);
        assert!(!src.join("folder/b.txt").exists());
        assert_eq!(
            fs::read_to_string(dst.join("folder/b.txt")).unwrap(),
            "data of b.txt"
        );
    }

    #[test]
    fn a_failure_that_has_no_destination_is_not_retried() {
        let (_tmp, src, _dst) = tree();
        let report = run(
            BatchKind::Copy,
            &[src.join("folder")],
            Some(&src.join("folder/inner")),
            OverwritePolicy::Overwrite,
            &Progress::default(),
        );
        assert_eq!(report.failed.len(), 1);
        assert!(report.retry.is_empty());
    }

    fn corrupt_after_copy(p: &Progress, name: &'static str) {
        p.on_copied(move |dst| {
            let landed = name_of(dst);
            if landed == name
                || (landed.starts_with(&format!(".{name}.")) && landed.ends_with(".oryn-part"))
            {
                fs::write(dst, "corrupted").unwrap();
            }
        });
    }

    #[test]
    fn verify_passes_good_copies() {
        let (_tmp, src, dst) = flat(&["a.txt", "b.txt"]);
        let p = Progress::default();
        p.set_verify(true);
        let report = run(
            BatchKind::Copy,
            &[src.join("folder")],
            Some(&dst),
            OverwritePolicy::Overwrite,
            &p,
        );
        assert_eq!(report.done, 1);
        assert!(report.failed.is_empty());
        assert!(!p.is_verifying());
    }

    #[test]
    fn verify_reports_a_corrupted_copy_and_retry_fixes_it() {
        let (_tmp, src, dst) = flat(&["a.txt", "b.txt"]);
        let p = Progress::default();
        p.set_verify(true);
        corrupt_after_copy(&p, "b.txt");
        let report = run(
            BatchKind::Copy,
            &[src.join("folder")],
            Some(&dst),
            OverwritePolicy::Skip,
            &p,
        );
        assert_eq!(report.done, 0);
        assert_eq!(report.failed.len(), 1);
        assert_eq!(report.failed[0].1, "the copy does not match the original");
        assert!(!dst.join("folder/b.txt").exists());
        assert_eq!(report.retry.len(), 1);

        let again = Progress::default();
        again.set_verify(true);
        let second = retry(
            BatchKind::Copy,
            &report.retry,
            OverwritePolicy::Skip,
            &again,
        );
        assert_eq!(second.done, 1);
        assert_eq!(
            fs::read_to_string(dst.join("folder/b.txt")).unwrap(),
            "data of b.txt"
        );
    }

    fn flip_a_byte_after_copy(p: &Progress) {
        p.on_copied(|dst| {
            let mut bytes = fs::read(dst).unwrap();
            let middle = bytes.len() / 2;
            bytes[middle] ^= 1;
            fs::write(dst, bytes).unwrap();
        });
    }

    fn one_big_file() -> (tempfile::TempDir, PathBuf, PathBuf, Vec<u8>) {
        let (tmp, src, dst) = flat(&[]);
        let body: Vec<u8> = (0..3 << 20).map(|i| (i % 253) as u8).collect();
        fs::write(src.join("folder/big.bin"), &body).unwrap();
        (tmp, src, dst, body)
    }

    #[test]
    fn verify_catches_one_flipped_byte_and_leaves_no_copy() {
        let (_tmp, src, dst, _) = one_big_file();
        let p = Progress::default();
        p.set_verify(true);
        flip_a_byte_after_copy(&p);
        let report = run(
            BatchKind::Copy,
            &[src.join("folder")],
            Some(&dst),
            OverwritePolicy::Overwrite,
            &p,
        );
        assert_eq!(report.failed.len(), 1);
        assert_eq!(report.failed[0].1, "the copy does not match the original");
        assert_eq!(fs::read_dir(dst.join("folder")).unwrap().count(), 0);
    }

    #[test]
    fn a_failed_verify_leaves_the_old_target_in_place() {
        let (_tmp, src, dst, _) = one_big_file();
        fs::write(dst.join("folder/big.bin"), "old").unwrap();
        let p = Progress::default();
        p.set_verify(true);
        flip_a_byte_after_copy(&p);
        let report = run(
            BatchKind::Copy,
            &[src.join("folder")],
            Some(&dst),
            OverwritePolicy::Overwrite,
            &p,
        );
        assert_eq!(report.failed.len(), 1);
        assert_eq!(fs::read(dst.join("folder/big.bin")).unwrap(), b"old");
        assert_eq!(fs::read_dir(dst.join("folder")).unwrap().count(), 1);
    }

    #[test]
    fn a_move_with_one_flipped_byte_keeps_the_source() {
        let (_tmp, src, dst, body) = one_big_file();
        fs::write(dst.join("folder/keep.txt"), "keep").unwrap();
        let p = Progress::default();
        p.set_verify(true);
        flip_a_byte_after_copy(&p);
        let report = run(
            BatchKind::Move,
            &[src.join("folder")],
            Some(&dst),
            OverwritePolicy::Overwrite,
            &p,
        );
        assert_eq!(report.failed.len(), 1);
        assert_eq!(fs::read(src.join("folder/big.bin")).unwrap(), body);
        assert!(!dst.join("folder/big.bin").exists());
    }

    #[test]
    fn without_verify_a_corrupted_copy_goes_unnoticed() {
        let (_tmp, src, dst) = flat(&["a.txt"]);
        let p = Progress::default();
        corrupt_after_copy(&p, "a.txt");
        let report = run(
            BatchKind::Copy,
            &[src.join("folder")],
            Some(&dst),
            OverwritePolicy::Overwrite,
            &p,
        );
        assert!(report.failed.is_empty());
        assert_eq!(
            fs::read_to_string(dst.join("folder/a.txt")).unwrap(),
            "corrupted"
        );
    }

    #[test]
    fn a_move_that_fails_verify_keeps_only_the_failed_file() {
        let (_tmp, src, dst) = flat(&["a.txt", "b.txt"]);
        fs::write(dst.join("folder/keep.txt"), "keep").unwrap();
        let p = Progress::default();
        p.set_verify(true);
        corrupt_after_copy(&p, "a.txt");
        let report = run(
            BatchKind::Move,
            &[src.join("folder")],
            Some(&dst),
            OverwritePolicy::Overwrite,
            &p,
        );
        assert_eq!(report.done, 0);
        assert_eq!(report.failed.len(), 1);
        assert_eq!(
            fs::read_to_string(src.join("folder/a.txt")).unwrap(),
            "data of a.txt"
        );
        assert!(!src.join("folder/b.txt").exists());
        assert_eq!(
            fs::read_to_string(dst.join("folder/b.txt")).unwrap(),
            "data of b.txt"
        );
    }

    #[test]
    fn the_verify_events_set_and_clear_the_verifying_flag() {
        let p = Progress::default();
        assert!(!p.is_verifying());
        p.emit(serde_json::json!({"type": "verify", "path": "x"}));
        assert!(p.is_verifying());
        p.emit(serde_json::json!({"type": "verified"}));
        assert!(!p.is_verifying());
    }

    #[test]
    fn a_cancel_in_the_middle_of_a_folder_ends_the_batch_as_cancelled() {
        let (_tmp, src, dst) = flat(&["a.txt", "b.txt", "c.txt"]);
        let p = Arc::new(Progress::default());
        let hook = p.clone();
        p.on_copied(move |_| hook.cancel());
        let report = run(
            BatchKind::Copy,
            &[src.join("folder")],
            Some(&dst),
            OverwritePolicy::Overwrite,
            &p,
        );
        assert!(report.cancelled);
        assert_eq!(report.done, 0);
        assert!(report.failed.is_empty());
        assert_eq!(fs::read_dir(dst.join("folder")).unwrap().count(), 1);
    }

    #[test]
    fn retry_replaces_only_when_the_source_is_newer_under_replace_if_newer() {
        let (_tmp, src, dst) = flat(&["new.txt", "old.txt"]);
        let items: Vec<RetryItem> = ["new.txt", "old.txt"]
            .iter()
            .map(|name| RetryItem {
                src: src.join("folder").join(name),
                dst: dst.join("folder").join(name),
            })
            .collect();
        fs::write(dst.join("folder/new.txt"), "stale").unwrap();
        fs::write(dst.join("folder/old.txt"), "kept").unwrap();
        age(&dst.join("folder/new.txt"));
        age(&src.join("folder/old.txt"));

        let report = retry(
            BatchKind::Copy,
            &items,
            OverwritePolicy::ReplaceIfNewer,
            &Progress::default(),
        );

        assert_eq!(report.skipped, 1);
        assert_eq!(
            fs::read_to_string(dst.join("folder/new.txt")).unwrap(),
            "data of new.txt"
        );
        assert_eq!(
            fs::read_to_string(dst.join("folder/old.txt")).unwrap(),
            "kept"
        );
    }

    fn folder_with_three_files() -> (tempfile::TempDir, PathBuf, PathBuf) {
        let tmp = tempfile::tempdir().unwrap();
        let (src, dst) = (tmp.path().join("src"), tmp.path().join("dst"));
        fs::create_dir_all(src.join("folder")).unwrap();
        fs::create_dir_all(&dst).unwrap();
        for name in ["a.txt", "b.txt", "c.txt"] {
            fs::write(src.join("folder").join(name), "data").unwrap();
        }
        (tmp, src, dst)
    }

    #[test]
    fn a_move_to_a_free_name_on_the_same_disk_counts_the_folder_as_one_item() {
        let (_tmp, src, dst) = folder_with_three_files();
        let progress = Progress::default();
        let report = run(
            BatchKind::Move,
            &[src.join("folder")],
            Some(&dst),
            OverwritePolicy::Overwrite,
            &progress,
        );
        assert_eq!(report.done, 1);
        assert!(report.failed.is_empty());
        assert_eq!(
            fs::read_to_string(dst.join("folder/c.txt")).unwrap(),
            "data"
        );
        assert_eq!(progress.total.load(Ordering::Relaxed), 1);
        assert_eq!(progress.bytes_total.load(Ordering::Relaxed), 0);
    }

    #[test]
    fn a_move_that_has_to_copy_counts_the_folder_before_it_copies() {
        let (_tmp, src, dst) = folder_with_three_files();
        let _refused = refuse_renames();
        let progress = Progress::default();
        let report = run(
            BatchKind::Move,
            &[src.join("folder")],
            Some(&dst),
            OverwritePolicy::Overwrite,
            &progress,
        );
        assert_eq!(report.done, 1);
        assert!(report.failed.is_empty());
        assert!(!src.join("folder").exists());
        assert_eq!(
            fs::read_to_string(dst.join("folder/c.txt")).unwrap(),
            "data"
        );
        assert_eq!(progress.total.load(Ordering::Relaxed), 3);
        assert_eq!(progress.bytes_total.load(Ordering::Relaxed), 12);
        assert_eq!(progress.done.load(Ordering::Relaxed), 3);
    }

    #[cfg(unix)]
    #[test]
    fn two_names_of_one_file_both_leave_the_source_of_a_move_to_another_disk() {
        let (_tmp, src, dst) = folder_with_three_files();
        fs::hard_link(src.join("folder/a.txt"), src.join("folder/a-link.txt")).unwrap();
        let _refused = refuse_renames();
        let report = run(
            BatchKind::Move,
            &[src.join("folder")],
            Some(&dst),
            OverwritePolicy::Overwrite,
            &Progress::default(),
        );
        assert!(report.failed.is_empty());
        assert!(!src.join("folder").exists());
        assert!(dst.join("folder/a.txt").exists());
        assert!(dst.join("folder/a-link.txt").exists());
    }

    #[cfg(unix)]
    #[test]
    fn a_partial_move_to_a_new_folder_leaves_undo_a_step_for_the_files_that_moved() {
        use std::os::unix::fs::PermissionsExt;
        let (_tmp, src, dst) = folder_with_three_files();
        let locked = src.join("folder/c.txt");
        fs::create_dir(src.join("folder/sub")).unwrap();
        fs::write(src.join("folder/sub/d.txt"), "data").unwrap();
        fs::set_permissions(&locked, fs::Permissions::from_mode(0o000)).unwrap();
        let _refused = refuse_renames();
        let mut report = run(
            BatchKind::Move,
            &[src.join("folder")],
            Some(&dst),
            OverwritePolicy::Overwrite,
            &Progress::default(),
        );
        fs::set_permissions(&locked, fs::Permissions::from_mode(0o644)).unwrap();
        assert_eq!(report.failed.len(), 1);
        assert!(dst.join("folder/a.txt").exists() && locked.exists());
        assert!(!src.join("folder/a.txt").exists());
        let mut journal = crate::undo::Journal::default();
        journal.record("Move", std::mem::take(&mut report.changes));
        journal.undo().unwrap();
        assert!(src.join("folder/a.txt").exists());
        assert!(src.join("folder/sub/d.txt").exists());
        assert!(!dst.join("folder/a.txt").exists());
        assert!(!dst.join("folder/sub/d.txt").exists());
    }

    fn hop(journal: &mut crate::undo::Journal, folder: &Path, into: &Path) -> PathBuf {
        fs::create_dir_all(into).unwrap();
        let mut report = run(
            BatchKind::Move,
            &[folder.to_path_buf()],
            Some(into),
            OverwritePolicy::Skip,
            &Progress::default(),
        );
        assert!(report.failed.is_empty());
        journal.record("Move", std::mem::take(&mut report.changes));
        into.join(folder.file_name().unwrap())
    }

    fn swap_for_new_folder(path: &Path) {
        fs::rename(path, path.with_extension("old")).unwrap();
        fs::create_dir(path).unwrap();
        fs::write(path.join("new.txt"), "new").unwrap();
    }

    fn one_folder() -> (tempfile::TempDir, PathBuf) {
        let tmp = tempfile::tempdir().unwrap();
        let start = tmp.path().join("d0/x");
        fs::create_dir_all(&start).unwrap();
        fs::write(start.join("f.txt"), "data").unwrap();
        (tmp, start)
    }

    #[test]
    fn a_rename_then_a_copied_move_of_a_folder_undoes_and_redoes_step_by_step() {
        let (tmp, start) = one_folder();
        let mut journal = crate::undo::Journal::default();
        let renamed = tmp.path().join("d0/y");
        fs::rename(&start, &renamed).unwrap();
        journal.record(
            "Rename",
            vec![crate::undo::Change::moved(&start, &renamed).unwrap()],
        );
        let _refused = refuse_renames();
        let landed = hop(&mut journal, &renamed, &tmp.path().join("d1"));
        assert!(landed.join("f.txt").exists() && !renamed.exists());
        journal.undo().unwrap();
        assert!(renamed.join("f.txt").exists() && !landed.exists());
        journal.undo().unwrap();
        assert!(start.join("f.txt").exists() && !renamed.exists());
        journal.redo().unwrap();
        journal.redo().unwrap();
        assert!(landed.join("f.txt").exists());
        assert!(!start.exists() && !renamed.exists());
    }

    #[test]
    fn three_copied_moves_of_a_folder_undo_and_redo_all_the_way() {
        let (tmp, start) = one_folder();
        let mut journal = crate::undo::Journal::default();
        let _refused = refuse_renames();
        let one = hop(&mut journal, &start, &tmp.path().join("d1"));
        let two = hop(&mut journal, &one, &tmp.path().join("d2"));
        let three = hop(&mut journal, &two, &tmp.path().join("d3"));
        for _ in 0..2 {
            journal.undo().unwrap();
            journal.undo().unwrap();
            journal.undo().unwrap();
            assert!(start.join("f.txt").exists());
            assert!(!one.exists() && !two.exists() && !three.exists());
            journal.redo().unwrap();
            journal.redo().unwrap();
            journal.redo().unwrap();
            assert!(three.join("f.txt").exists());
            assert!(!start.exists() && !one.exists() && !two.exists());
        }
    }

    #[test]
    fn a_folder_replaced_between_two_copied_moves_stops_the_earlier_undo() {
        let (tmp, start) = one_folder();
        let mut journal = crate::undo::Journal::default();
        let _refused = refuse_renames();
        let one = hop(&mut journal, &start, &tmp.path().join("d1"));
        swap_for_new_folder(&one);
        let two = hop(&mut journal, &one, &tmp.path().join("d2"));
        journal.undo().unwrap();
        assert!(one.join("new.txt").exists() && !two.exists());
        let err = journal.undo().unwrap_err();
        assert!(err.contains("changed"), "{err}");
        assert!(one.join("new.txt").exists() && !start.exists());
    }

    #[test]
    fn a_folder_replaced_after_a_copied_move_is_undone_stops_the_earlier_undo() {
        let (tmp, start) = one_folder();
        let mut journal = crate::undo::Journal::default();
        let _refused = refuse_renames();
        let one = hop(&mut journal, &start, &tmp.path().join("d1"));
        let two = hop(&mut journal, &one, &tmp.path().join("d2"));
        journal.undo().unwrap();
        swap_for_new_folder(&one);
        let err = journal.undo().unwrap_err();
        assert!(err.contains("changed"), "{err}");
        assert!(one.join("new.txt").exists() && !start.exists() && !two.exists());
    }

    #[test]
    fn a_folder_replaced_after_a_copied_move_stops_its_undo() {
        let (tmp, start) = one_folder();
        let mut journal = crate::undo::Journal::default();
        let _refused = refuse_renames();
        let one = hop(&mut journal, &start, &tmp.path().join("d1"));
        let two = hop(&mut journal, &one, &tmp.path().join("d2"));
        swap_for_new_folder(&two);
        assert!(journal.undo().unwrap_err().contains("changed"));
        assert!(two.join("new.txt").exists() && !one.exists());
    }

    #[test]
    fn a_moved_file_keeps_no_folder_stamp_so_files_never_follow_a_new_identity() {
        let tmp = tempfile::tempdir().unwrap();
        let file = tmp.path().join("f.txt");
        fs::write(&file, "data").unwrap();
        let _refused = refuse_renames();
        fs::create_dir(tmp.path().join("d1")).unwrap();
        let report = run(
            BatchKind::Move,
            &[file],
            Some(&tmp.path().join("d1")),
            OverwritePolicy::Skip,
            &Progress::default(),
        );
        assert!(matches!(
            report.changes[..],
            [crate::undo::Change::Moved { was: None, .. }]
        ));
    }

    struct RefusedRenames;

    fn refuse_renames() -> RefusedRenames {
        REFUSE_RENAME.with(|f| f.set(true));
        RefusedRenames
    }

    impl Drop for RefusedRenames {
        fn drop(&mut self) {
            REFUSE_RENAME.with(|f| f.set(false));
        }
    }

    struct FakeDisks;

    fn fake_disks(other_disk: bool, free: Option<Option<u64>>) -> FakeDisks {
        FAKE_OTHER_DISK.with(|f| f.set(other_disk));
        FAKE_FREE.with(|f| f.set(free));
        FakeDisks
    }

    impl Drop for FakeDisks {
        fn drop(&mut self) {
            FAKE_OTHER_DISK.with(|f| f.set(false));
            FAKE_FREE.with(|f| f.set(None));
        }
    }

    #[test]
    fn a_copy_to_another_disk_that_is_too_small_writes_nothing_and_says_how_much_is_needed() {
        let (_tmp, src, dst) = flat(&["a.txt", "b.txt"]);
        let _disks = fake_disks(true, Some(Some(1)));
        let report = run(
            BatchKind::Copy,
            &[src.join("folder/a.txt"), src.join("folder/b.txt")],
            Some(&dst),
            OverwritePolicy::Overwrite,
            &Progress::default(),
        );
        assert_eq!(report.done, 0);
        assert_eq!(
            report.failed,
            vec![(
                "dst".to_string(),
                "needs 26 B, 1 B free on the target disk".to_string()
            )]
        );
        assert_eq!(
            report.retry,
            vec![
                RetryItem {
                    src: src.join("folder/a.txt"),
                    dst: dst.join("a.txt"),
                },
                RetryItem {
                    src: src.join("folder/b.txt"),
                    dst: dst.join("b.txt"),
                },
            ]
        );
        assert!(!dst.join("a.txt").exists());
        assert!(!dst.join("b.txt").exists());
    }

    #[test]
    fn a_copy_that_fits_on_the_other_disk_runs() {
        let (_tmp, src, dst) = flat(&["a.txt"]);
        let _disks = fake_disks(true, None);
        let report = run(
            BatchKind::Copy,
            &[src.join("folder/a.txt")],
            Some(&dst),
            OverwritePolicy::Overwrite,
            &Progress::default(),
        );
        assert_eq!(report.done, 1);
        assert!(report.failed.is_empty(), "{:?}", report.failed);
        assert_eq!(
            fs::read_to_string(dst.join("a.txt")).unwrap(),
            "data of a.txt"
        );
    }

    #[test]
    fn a_cancelled_copy_to_a_full_disk_is_reported_as_cancelled() {
        let (_tmp, src, dst) = flat(&["a.txt"]);
        let _disks = fake_disks(true, Some(Some(1)));
        let progress = Progress::default();
        progress.cancel();
        let report = run(
            BatchKind::Copy,
            &[src.join("folder/a.txt")],
            Some(&dst),
            OverwritePolicy::Overwrite,
            &progress,
        );
        assert!(report.cancelled);
        assert!(report.failed.is_empty(), "{:?}", report.failed);
        assert!(report.retry.is_empty());
        assert!(!dst.join("a.txt").exists());
    }

    #[test]
    fn retry_runs_the_same_copy_without_the_space_check() {
        let (_tmp, src, dst) = flat(&["a.txt", "b.txt"]);
        let _disks = fake_disks(true, Some(Some(1)));
        let first = run(
            BatchKind::Copy,
            &[src.join("folder/a.txt"), src.join("folder/b.txt")],
            Some(&dst),
            OverwritePolicy::Overwrite,
            &Progress::default(),
        );
        assert_eq!(first.done, 0);
        let second = retry(
            BatchKind::Copy,
            &first.retry,
            OverwritePolicy::Overwrite,
            &Progress::default(),
        );
        assert_eq!(second.done, 2);
        assert!(second.failed.is_empty(), "{:?}", second.failed);
        assert_eq!(
            fs::read_to_string(dst.join("a.txt")).unwrap(),
            "data of a.txt"
        );
    }

    #[test]
    fn a_copy_or_move_on_the_same_disk_is_never_refused() {
        let (_tmp, src, dst) = flat(&["a.txt", "b.txt"]);
        let _disks = fake_disks(false, Some(Some(0)));
        let copied = run(
            BatchKind::Copy,
            &[src.join("folder/a.txt")],
            Some(&dst),
            OverwritePolicy::Overwrite,
            &Progress::default(),
        );
        let moved = run(
            BatchKind::Move,
            &[src.join("folder/b.txt")],
            Some(&dst),
            OverwritePolicy::Overwrite,
            &Progress::default(),
        );
        assert_eq!((copied.done, moved.done), (1, 1));
        assert!(copied.failed.is_empty() && moved.failed.is_empty());
        assert!(dst.join("b.txt").exists());
    }

    #[test]
    fn an_item_already_at_the_target_does_not_count_toward_the_space_needed() {
        let (_tmp, src, dst) = flat(&["a.txt"]);
        fs::write(dst.join("a.txt"), "old").unwrap();
        let _disks = fake_disks(true, Some(Some(0)));
        let report = run(
            BatchKind::Copy,
            &[src.join("folder/a.txt")],
            Some(&dst),
            OverwritePolicy::Skip,
            &Progress::default(),
        );
        assert!(report.failed.is_empty(), "{:?}", report.failed);
        assert_eq!(report.skipped, 1);
        assert_eq!(fs::read_to_string(dst.join("a.txt")).unwrap(), "old");
    }

    #[test]
    fn keep_both_counts_the_new_copy_and_retry_writes_it_under_its_new_name() {
        let (_tmp, src, dst) = flat(&["a.txt"]);
        fs::write(dst.join("a.txt"), "old").unwrap();
        let _disks = fake_disks(true, Some(Some(1)));
        let first = run(
            BatchKind::Copy,
            &[src.join("folder/a.txt")],
            Some(&dst),
            OverwritePolicy::KeepBoth,
            &Progress::default(),
        );
        assert_eq!(
            first.failed,
            vec![(
                "dst".to_string(),
                "needs 13 B, 1 B free on the target disk".to_string()
            )]
        );
        assert_eq!(
            first.retry,
            vec![RetryItem {
                src: src.join("folder/a.txt"),
                dst: dst.join("a (2).txt"),
            }]
        );
        let second = retry(
            BatchKind::Copy,
            &first.retry,
            OverwritePolicy::KeepBoth,
            &Progress::default(),
        );
        assert_eq!(second.done, 1);
        assert_eq!(fs::read_to_string(dst.join("a.txt")).unwrap(), "old");
        assert_eq!(
            fs::read_to_string(dst.join("a (2).txt")).unwrap(),
            "data of a.txt"
        );
    }

    #[test]
    fn without_a_readable_free_space_the_copy_runs_as_before() {
        let (_tmp, src, dst) = flat(&["a.txt"]);
        let _disks = fake_disks(true, Some(None));
        let report = run(
            BatchKind::Copy,
            &[src.join("folder/a.txt")],
            Some(&dst),
            OverwritePolicy::Overwrite,
            &Progress::default(),
        );
        assert_eq!(report.done, 1);
        assert!(report.failed.is_empty(), "{:?}", report.failed);
        assert_eq!(
            fs::read_to_string(dst.join("a.txt")).unwrap(),
            "data of a.txt"
        );
    }

    #[test]
    fn a_move_that_merges_reports_each_item_it_landed() {
        let tmp = tempfile::tempdir().unwrap();
        let (src, dst) = (tmp.path().join("src"), tmp.path().join("dst"));
        fs::create_dir_all(src.join("folder/sub")).unwrap();
        fs::create_dir_all(dst.join("folder")).unwrap();
        fs::write(src.join("folder/new.txt"), "n").unwrap();
        fs::write(src.join("folder/clash.txt"), "c").unwrap();
        fs::write(dst.join("folder/clash.txt"), "old").unwrap();
        fs::write(dst.join("folder/keep.txt"), "k").unwrap();
        let report = run(
            BatchKind::Move,
            &[src.join("folder")],
            Some(&dst),
            OverwritePolicy::Overwrite,
            &Progress::default(),
        );
        let mut landed = report.moved_over.clone();
        landed.sort();
        assert_eq!(
            landed,
            [
                (src.join("folder/clash.txt"), dst.join("folder/clash.txt")),
                (src.join("folder/new.txt"), dst.join("folder/new.txt")),
                (src.join("folder/sub"), dst.join("folder/sub")),
            ]
        );
        assert!(report.changes.is_empty());
    }

    #[test]
    fn a_skipped_move_reports_nothing_for_tags() {
        let tmp = tempfile::tempdir().unwrap();
        let (src, dst) = (tmp.path().join("src"), tmp.path().join("dst"));
        fs::create_dir_all(&src).unwrap();
        fs::create_dir_all(&dst).unwrap();
        fs::write(src.join("a.txt"), "new").unwrap();
        fs::write(dst.join("a.txt"), "old").unwrap();
        let report = run(
            BatchKind::Move,
            &[src.join("a.txt")],
            Some(&dst),
            OverwritePolicy::Skip,
            &Progress::default(),
        );
        assert!(report.moved_over.is_empty());
    }

    #[test]
    fn a_copy_over_a_file_reports_nothing_for_tags() {
        let tmp = tempfile::tempdir().unwrap();
        let (src, dst) = (tmp.path().join("src"), tmp.path().join("dst"));
        fs::create_dir_all(&src).unwrap();
        fs::create_dir_all(&dst).unwrap();
        fs::write(src.join("a.txt"), "new").unwrap();
        fs::write(dst.join("a.txt"), "old").unwrap();
        let report = run(
            BatchKind::Copy,
            &[src.join("a.txt")],
            Some(&dst),
            OverwritePolicy::Overwrite,
            &Progress::default(),
        );
        assert!(report.moved_over.is_empty());
    }

    #[test]
    fn a_failed_compress_names_the_item_and_leaves_no_zip() {
        let (_tmp, src, dst) = tree();
        let p = Progress::default();
        let sources = vec![src.join("a.txt"), src.join("gone.txt")];
        let r = run(
            BatchKind::Compress,
            &sources,
            Some(&dst),
            OverwritePolicy::Skip,
            &p,
        );
        assert_eq!(r.done, 0);
        assert_eq!(r.failed.len(), 1);
        assert_eq!(r.failed[0].0, "Archive.zip");
        assert!(r.failed[0].1.contains("gone.txt"), "{:?}", r.failed);
        assert!(!dst.join("Archive.zip").exists());
    }

    fn write_at(path: &Path, text: &str) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    #[test]
    fn a_twin_of_an_earlier_source_arrives_under_a_free_name_for_every_policy() {
        for kind in [BatchKind::Copy, BatchKind::Move] {
            for policy in [
                OverwritePolicy::Overwrite,
                OverwritePolicy::Skip,
                OverwritePolicy::KeepBoth,
                OverwritePolicy::ReplaceIfNewer,
            ] {
                let tmp = tempfile::tempdir().unwrap();
                let (a, b, dst) = (
                    tmp.path().join("a/x.txt"),
                    tmp.path().join("b/x.txt"),
                    tmp.path().join("dst"),
                );
                write_at(&a, "from a");
                write_at(&b, "from b");
                fs::create_dir(&dst).unwrap();
                let report = run(kind, &[a, b], Some(&dst), policy, &Progress::default());
                let mut texts: Vec<String> = fs::read_dir(&dst)
                    .unwrap()
                    .map(|e| fs::read_to_string(e.unwrap().path()).unwrap())
                    .collect();
                texts.sort();
                assert_eq!(texts, ["from a", "from b"], "{kind:?} {policy:?}");
                assert_eq!(report.done, 2, "{kind:?} {policy:?}");
                assert!(report.failed.is_empty(), "{kind:?} {policy:?}");
            }
        }
    }

    #[test]
    fn a_twin_of_a_replaced_entry_gets_a_number_and_the_old_entry_is_replaced_once() {
        for (policy, first) in [
            (OverwritePolicy::Overwrite, "from a"),
            (OverwritePolicy::Skip, "old"),
            (OverwritePolicy::ReplaceIfNewer, "from a"),
        ] {
            let tmp = tempfile::tempdir().unwrap();
            let (a, b, dst) = (
                tmp.path().join("a/x.txt"),
                tmp.path().join("b/x.txt"),
                tmp.path().join("dst"),
            );
            write_at(&a, "from a");
            write_at(&b, "from b");
            write_at(&dst.join("x.txt"), "old");
            let stamp = filetime::FileTime::from_unix_time(1_000, 0);
            filetime::set_file_mtime(dst.join("x.txt"), stamp).unwrap();
            let report = run(
                BatchKind::Copy,
                &[a, b],
                Some(&dst),
                policy,
                &Progress::default(),
            );
            assert_eq!(
                fs::read_to_string(dst.join("x.txt")).unwrap(),
                first,
                "{policy:?}"
            );
            let numbered: Vec<String> = fs::read_dir(&dst)
                .unwrap()
                .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
                .filter(|n| n != "x.txt")
                .collect();
            assert_eq!(numbered.len(), 1, "{policy:?} {numbered:?}");
            assert_eq!(
                fs::read_to_string(dst.join(&numbered[0])).unwrap(),
                "from b",
                "{policy:?}"
            );
            assert!(report.failed.is_empty(), "{policy:?}");
        }
    }

    #[cfg(unix)]
    #[test]
    fn hard_links_with_different_names_are_each_replaced() {
        let tmp = tempfile::tempdir().unwrap();
        let (a, b, dst) = (
            tmp.path().join("a/x.txt"),
            tmp.path().join("b/y.txt"),
            tmp.path().join("dst"),
        );
        write_at(&a, "from a");
        write_at(&b, "from b");
        write_at(&dst.join("x.txt"), "old");
        fs::hard_link(dst.join("x.txt"), dst.join("y.txt")).unwrap();
        let report = run(
            BatchKind::Move,
            &[a, b],
            Some(&dst),
            OverwritePolicy::Overwrite,
            &Progress::default(),
        );
        assert_eq!(fs::read_to_string(dst.join("x.txt")).unwrap(), "from a");
        assert_eq!(fs::read_to_string(dst.join("y.txt")).unwrap(), "from b");
        assert_eq!(fs::read_dir(&dst).unwrap().count(), 2);
        assert!(report.failed.is_empty());
    }

    #[test]
    fn a_folder_twin_of_an_earlier_folder_arrives_under_a_free_name() {
        let tmp = tempfile::tempdir().unwrap();
        let (a, b, dst) = (
            tmp.path().join("a/sub"),
            tmp.path().join("b/sub"),
            tmp.path().join("dst"),
        );
        write_at(&a.join("1"), "from a");
        write_at(&b.join("x"), "from b");
        fs::create_dir(&dst).unwrap();
        let report = run(
            BatchKind::Copy,
            &[a, b],
            Some(&dst),
            OverwritePolicy::Overwrite,
            &Progress::default(),
        );
        assert_eq!(fs::read_to_string(dst.join("sub/1")).unwrap(), "from a");
        let second: Vec<String> = walkdir::WalkDir::new(&dst)
            .into_iter()
            .flatten()
            .filter(|e| e.file_type().is_file())
            .map(|e| fs::read_to_string(e.path()).unwrap())
            .collect();
        assert!(second.contains(&"from b".to_string()), "{second:?}");
        assert_eq!(report.done, 2);
        assert!(report.failed.is_empty());
    }

    #[test]
    fn ten_thousand_sources_with_one_clashing_name_all_arrive() {
        let tmp = tempfile::tempdir().unwrap();
        let src = tmp.path().join("src");
        let dst = tmp.path().join("dst");
        fs::create_dir_all(&src).unwrap();
        fs::create_dir(&dst).unwrap();
        let mut sources: Vec<PathBuf> = (0..9_998)
            .map(|i| {
                let path = src.join(format!("f{i}.txt"));
                fs::write(&path, "x").unwrap();
                path
            })
            .collect();
        write_at(&tmp.path().join("a/x.txt"), "from a");
        write_at(&tmp.path().join("b/x.txt"), "from b");
        sources.push(tmp.path().join("a/x.txt"));
        sources.push(tmp.path().join("b/x.txt"));
        let report = run(
            BatchKind::Copy,
            &sources,
            Some(&dst),
            OverwritePolicy::Overwrite,
            &Progress::default(),
        );
        assert_eq!(report.done, 10_000);
        assert!(report.failed.is_empty());
        assert_eq!(fs::read_dir(&dst).unwrap().count(), 10_000);
        assert_eq!(fs::read_to_string(dst.join("x.txt")).unwrap(), "from a");
    }
}
