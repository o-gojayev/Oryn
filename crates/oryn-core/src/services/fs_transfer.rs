use serde::Serialize;
use std::fs;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};

pub mod conflicts;
mod engine;
pub mod sink;

pub use engine::{is_newer, CopyError, CopyStats, FileFailure, OverwritePolicy, MISMATCH};
use engine::{should_copy_instead_of_rename, CopyEngine};
use sink::ProgressSink;

#[derive(Default)]
pub struct TransferControl {
    abort: AtomicBool,
}

impl TransferControl {
    pub fn request_abort(&self) {
        self.abort.store(true, Ordering::SeqCst);
    }

    pub fn reset(&self) {
        self.abort.store(false, Ordering::SeqCst);
    }

    pub fn is_aborted(&self) -> bool {
        self.abort.load(Ordering::SeqCst)
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TransferOut {
    pub ok: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cancelled: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub copied: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub skipped: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub src_kept: Option<bool>,
    #[serde(skip)]
    pub failures: Vec<FileFailure>,
}

impl TransferOut {
    pub fn success(stats: CopyStats) -> Self {
        Self {
            ok: true,
            cancelled: None,
            error: None,
            copied: Some(stats.copied + stats.symlinks),
            skipped: Some(stats.skipped_existing + stats.symlinks_skipped),
            src_kept: None,
            failures: Vec::new(),
        }
    }

    pub fn cancelled() -> Self {
        Self {
            ok: false,
            cancelled: Some(true),
            error: None,
            copied: None,
            skipped: None,
            src_kept: None,
            failures: Vec::new(),
        }
    }

    pub fn failed(error: String) -> Self {
        Self {
            ok: false,
            cancelled: None,
            error: Some(error),
            copied: None,
            skipped: None,
            src_kept: None,
            failures: Vec::new(),
        }
    }

    pub fn with_failures(mut self, failures: Vec<FileFailure>) -> Self {
        self.failures = failures;
        self
    }

    pub fn from_engine(result: Result<CopyStats, CopyError>) -> Self {
        match result {
            Ok(stats) => Self::success(stats),
            Err(CopyError::Aborted) => Self::cancelled(),
            Err(CopyError::Failed(error)) => Self::failed(error),
        }
    }
}

pub fn copy(
    sink: &dyn ProgressSink,
    src: &Path,
    dst: &Path,
    policy: OverwritePolicy,
) -> TransferOut {
    let (result, failures) = CopyEngine::new(sink, policy, src).run_detailed(src, dst);
    TransferOut::from_engine(result).with_failures(failures)
}

fn remove_source(src: &Path) -> Result<(), CopyError> {
    if src.is_dir() {
        fs::remove_dir_all(src)?;
    } else {
        fs::remove_file(src)?;
    }
    Ok(())
}

pub fn move_path(
    sink: &dyn ProgressSink,
    src: &Path,
    dst: &Path,
    policy: OverwritePolicy,
) -> TransferOut {
    let dst_exists = fs::symlink_metadata(dst).is_ok();
    if policy.keeps_path(src, dst) {
        let mut out = TransferOut::success(CopyStats {
            skipped_existing: 1,
            ..CopyStats::default()
        });
        out.src_kept = Some(true);
        return out;
    }

    match fs::rename(src, dst) {
        Ok(()) => {
            return TransferOut::success(CopyStats {
                copied: 1,
                ..CopyStats::default()
            })
        }
        Err(error) if !should_copy_instead_of_rename(&error) && !dst_exists => {
            return TransferOut::failed(error.to_string());
        }
        Err(_) => {}
    }

    let (result, failures) = CopyEngine::new(sink, policy, src).run_detailed(src, dst);
    let complete = |stats: &CopyStats| stats.is_complete() && failures.is_empty();
    let result = result.and_then(|stats| {
        if complete(&stats) {
            remove_source(src)?;
        }
        Ok(stats)
    });
    let kept = matches!(&result, Ok(stats) if !complete(stats));
    let mut out = TransferOut::from_engine(result).with_failures(failures);
    if kept {
        out.src_kept = Some(true);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_transfer_control_lifecycle() {
        let control = TransferControl::default();
        assert!(!control.is_aborted());
        control.request_abort();
        assert!(control.is_aborted());
        control.reset();
        assert!(!control.is_aborted());
    }

    #[test]
    fn a_finished_move_removes_a_file_or_a_folder_source() {
        let tmp = tempfile::tempdir().unwrap();
        let file = tmp.path().join("one.txt");
        let dir = tmp.path().join("folder");
        fs::write(&file, "x").unwrap();
        fs::create_dir_all(dir.join("inner")).unwrap();
        remove_source(&file).unwrap();
        remove_source(&dir).unwrap();
        assert!(!file.exists() && !dir.exists());
        assert!(remove_source(&file).is_err());
    }

    #[test]
    fn a_move_onto_a_filled_folder_copies_then_removes_the_source() {
        let tmp = tempfile::tempdir().unwrap();
        let (src, dst) = (tmp.path().join("src"), tmp.path().join("dst"));
        fs::create_dir_all(&src).unwrap();
        fs::create_dir_all(&dst).unwrap();
        fs::write(src.join("new.txt"), "new").unwrap();
        fs::write(dst.join("old.txt"), "old").unwrap();
        let out = move_path(&TransferControlSink, &src, &dst, OverwritePolicy::Overwrite);
        assert!(out.ok && out.src_kept.is_none() && out.failures.is_empty());
        assert!(!src.exists());
        assert_eq!(fs::read_to_string(dst.join("new.txt")).unwrap(), "new");
        assert_eq!(fs::read_to_string(dst.join("old.txt")).unwrap(), "old");
    }

    struct TransferControlSink;

    impl ProgressSink for TransferControlSink {
        fn emit(&self, _: serde_json::Value) {}
        fn is_aborted(&self) -> bool {
            false
        }
    }

    #[test]
    fn test_transfer_out_states() {
        let success = TransferOut::success(CopyStats {
            copied: 5,
            symlinks: 1,
            skipped_existing: 2,
            symlinks_skipped: 1,
        });
        assert!(success.ok);
        assert_eq!(success.copied, Some(6));
        assert_eq!(success.skipped, Some(3));
        assert!(success.cancelled.is_none());

        let cancelled = TransferOut::cancelled();
        assert!(!cancelled.ok);
        assert_eq!(cancelled.cancelled, Some(true));

        let failed = TransferOut::failed("disk full".into());
        assert!(!failed.ok);
        assert_eq!(failed.error.as_deref(), Some("disk full"));

        let from_engine_aborted = TransferOut::from_engine(Err(CopyError::Aborted));
        assert_eq!(from_engine_aborted.cancelled, Some(true));

        let from_engine_failed =
            TransferOut::from_engine(Err(CopyError::Failed("io error".into())));
        assert_eq!(from_engine_failed.error.as_deref(), Some("io error"));
    }

    fn stamped(path: &Path, body: &str, secs: i64) {
        fs::write(path, body).unwrap();
        filetime::set_file_mtime(path, filetime::FileTime::from_unix_time(secs, 0)).unwrap();
    }

    #[test]
    fn move_with_replace_if_newer_moves_only_over_an_older_target() {
        let tmp = tempfile::tempdir().unwrap();
        let sink = crate::batch::Progress::default();
        let dst = tmp.path().join("dst.txt");

        let newer = tmp.path().join("newer.txt");
        stamped(&newer, "incoming", 2_000);
        stamped(&dst, "existing", 1_000);
        let moved = move_path(&sink, &newer, &dst, OverwritePolicy::ReplaceIfNewer);
        assert_eq!(moved.copied, Some(1));
        assert!(!newer.exists());
        assert_eq!(fs::read_to_string(&dst).unwrap(), "incoming");

        let older = tmp.path().join("older.txt");
        stamped(&older, "stale", 500);
        let kept = move_path(&sink, &older, &dst, OverwritePolicy::ReplaceIfNewer);
        assert_eq!(kept.skipped, Some(1));
        assert_eq!(kept.src_kept, Some(true));
        assert!(older.exists());
        assert_eq!(fs::read_to_string(&dst).unwrap(), "incoming");
    }

    #[test]
    fn move_with_replace_if_newer_merges_folders_per_file() {
        let tmp = tempfile::tempdir().unwrap();
        let sink = crate::batch::Progress::default();
        let src = tmp.path().join("src");
        let dst = tmp.path().join("dst");
        fs::create_dir_all(&src).unwrap();
        fs::create_dir_all(&dst).unwrap();
        stamped(&src.join("a.txt"), "incoming-a", 3_000);
        stamped(&src.join("b.txt"), "incoming-b", 1_000);
        stamped(&dst.join("a.txt"), "existing-a", 2_000);
        stamped(&dst.join("b.txt"), "existing-b", 2_000);

        let out = move_path(&sink, &src, &dst, OverwritePolicy::ReplaceIfNewer);

        assert_eq!(out.copied, Some(1));
        assert_eq!(out.skipped, Some(1));
        assert_eq!(out.src_kept, Some(true));
        assert_eq!(fs::read_to_string(dst.join("a.txt")).unwrap(), "incoming-a");
        assert_eq!(fs::read_to_string(dst.join("b.txt")).unwrap(), "existing-b");
        assert!(src.join("b.txt").exists());
    }
}
