use notify::{Config, Event, RecommendedWatcher, RecursiveMode, Watcher};
use parking_lot::Mutex;
use serde::Serialize;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use crate::events::EventSink;

#[derive(Clone, Serialize)]
pub struct FsChangeEvent {
    pub path: String,
}

pub struct FsWatcherService {
    watcher: Mutex<Option<RecommendedWatcher>>,
    watched_dirs: Arc<Mutex<HashSet<PathBuf>>>,
    sink: Mutex<Option<Arc<dyn EventSink>>>,
}

impl Default for FsWatcherService {
    fn default() -> Self {
        Self {
            watcher: Mutex::new(None),
            watched_dirs: Arc::new(Mutex::new(HashSet::new())),
            sink: Mutex::new(None),
        }
    }
}

impl FsWatcherService {
    pub fn set_sink(&self, sink: Arc<dyn EventSink>) {
        *self.sink.lock() = Some(sink);
    }

    pub fn watch_dirs(&self, paths: Vec<String>) -> Result<(), String> {
        let mut watcher_lock = self.watcher.lock();
        let mut watched_dirs_lock = self.watched_dirs.lock();

        *watcher_lock = None;
        watched_dirs_lock.clear();

        if paths.is_empty() {
            return Ok(());
        }

        let sink_opt = self.sink.lock().clone();
        let watched_dirs_clone = Arc::clone(&self.watched_dirs);

        let event_handler = move |res: Result<Event, notify::Error>| {
            if let Ok(event) = res {
                if let Some(sink) = &sink_opt {
                    let watched = watched_dirs_clone.lock();
                    let mut affected_dirs = HashSet::new();

                    for event_path in &event.paths {
                        if watched.contains(event_path) {
                            affected_dirs.insert(event_path.clone());
                        }
                        if let Some(parent) = event_path.parent() {
                            if watched.contains(parent) {
                                affected_dirs.insert(parent.to_path_buf());
                            }
                        }
                    }

                    for dir in affected_dirs {
                        let path_str = dir.to_string_lossy().to_string();
                        sink.emit(
                            "fs:change",
                            serde_json::to_value(FsChangeEvent { path: path_str })
                                .unwrap_or_default(),
                        );
                    }
                }
            }
        };

        let mut watcher = RecommendedWatcher::new(event_handler, Config::default())
            .map_err(|e| format!("Failed to create watcher: {e}"))?;

        for p_str in paths {
            let p = PathBuf::from(&p_str);
            if p.exists() && p.is_dir() {
                if let Err(e) = watcher.watch(Path::new(&p), RecursiveMode::NonRecursive) {
                    tracing::warn!("Failed to watch path {:?}: {}", p, e);
                } else {
                    watched_dirs_lock.insert(p);
                }
            }
        }

        *watcher_lock = Some(watcher);
        Ok(())
    }

    pub fn watch_tree(&self, root: &str) -> Result<(), String> {
        let mut watcher_lock = self.watcher.lock();
        let mut watched_dirs_lock = self.watched_dirs.lock();

        *watcher_lock = None;
        watched_dirs_lock.clear();

        let sink_opt = self.sink.lock().clone();
        let root = PathBuf::from(root);
        let watched_root = root.clone();
        let event_handler = move |res: Result<Event, notify::Error>| {
            let paths = tree_paths(res, &watched_root);
            for sink in sink_opt.iter() {
                for path in &paths {
                    let changed = FsChangeEvent {
                        path: path.to_string_lossy().to_string(),
                    };
                    sink.emit(
                        "fs:change",
                        serde_json::to_value(changed).unwrap_or_default(),
                    );
                }
            }
        };

        let watcher = start_tree(&root, event_handler)
            .map_err(|e| format!("Failed to watch {root:?}: {e}"))?;
        watched_dirs_lock.insert(root);
        *watcher_lock = Some(watcher);
        Ok(())
    }
}

fn tree_paths(res: Result<Event, notify::Error>, root: &Path) -> Vec<PathBuf> {
    match res {
        Ok(event) if event.need_rescan() => vec![root.to_path_buf()],
        Ok(event) if event.kind.is_access() => Vec::new(),
        Ok(event) => event.paths,
        Err(_) => vec![root.to_path_buf()],
    }
}

fn start_tree(
    root: &Path,
    handler: impl notify::EventHandler,
) -> notify::Result<RecommendedWatcher> {
    let mut watcher = RecommendedWatcher::new(handler, Config::default())?;
    watcher.watch(root, RecursiveMode::Recursive)?;
    Ok(watcher)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn watch_empty_dirs_clears_state() {
        let service = FsWatcherService::default();
        let r = service.watch_dirs(vec![]);
        assert!(r.is_ok());
        assert!(service.watched_dirs.lock().is_empty());
    }

    #[test]
    fn watch_valid_directory() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().to_string_lossy().to_string();

        let service = FsWatcherService::default();
        let r = service.watch_dirs(vec![path.clone()]);
        assert!(r.is_ok());
        assert!(service.watched_dirs.lock().contains(&PathBuf::from(&path)));
    }

    #[test]
    fn watch_nonexistent_directory_is_skipped_without_error() {
        let service = FsWatcherService::default();
        let r = service.watch_dirs(vec!["/nonexistent_path_xyz123".to_string()]);
        assert!(r.is_ok());
        assert!(service.watched_dirs.lock().is_empty());
    }

    struct Collect(Mutex<Vec<String>>);

    impl EventSink for Collect {
        fn emit(&self, _: &str, payload: serde_json::Value) {
            self.0
                .lock()
                .push(payload["path"].as_str().unwrap().to_string());
        }
    }

    fn wait_for(seen: &Collect, tail: &str) -> bool {
        (0..200).any(|_| {
            std::thread::sleep(std::time::Duration::from_millis(50));
            seen.0.lock().iter().any(|p| p.ends_with(tail))
        })
    }

    #[test]
    fn watch_tree_reports_changes_in_nested_folders() {
        let tmp = tempfile::tempdir().unwrap();
        let deep = tmp.path().join("a").join("b");
        std::fs::create_dir_all(&deep).unwrap();
        let seen = Arc::new(Collect(Mutex::new(Vec::new())));
        let service = FsWatcherService::default();
        service.set_sink(seen.clone());
        service.watch_tree(tmp.path().to_str().unwrap()).unwrap();
        assert!(service.watched_dirs.lock().contains(tmp.path()));
        std::fs::write(deep.join("fresh.txt"), "x").unwrap();
        assert!(wait_for(&seen, "fresh.txt"));
    }

    #[test]
    fn tree_events_name_their_paths_and_a_lost_event_names_the_root() {
        use notify::event::{AccessKind, CreateKind};
        use notify::EventKind;
        let root = Path::new("/watched");
        let made = Event::new(EventKind::Create(CreateKind::File)).add_path("/watched/a".into());
        assert_eq!(tree_paths(Ok(made), root), [PathBuf::from("/watched/a")]);
        let read = Event::new(EventKind::Access(AccessKind::Any)).add_path("/watched/a".into());
        assert!(tree_paths(Ok(read), root).is_empty());
        let lost = Event::new(EventKind::Other).set_flag(notify::event::Flag::Rescan);
        assert_eq!(tree_paths(Ok(lost), root), [root]);
        let broken = notify::Error::generic("queue overflow");
        assert_eq!(tree_paths(Err(broken), root), [root]);
    }

    #[test]
    fn watch_tree_of_a_missing_folder_is_an_error() {
        let service = FsWatcherService::default();
        let err = service.watch_tree("/nonexistent_path_xyz123").unwrap_err();
        assert!(err.starts_with("Failed to watch"));
    }
}
