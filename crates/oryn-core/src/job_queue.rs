use std::path::{Path, PathBuf};

use crate::services::remote::mount;

pub type JobId = u64;

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum DriveKey {
    Device(u64),
    Volume(String),
    Server(String),
    Unknown,
}

#[cfg(unix)]
fn local_key(path: &Path) -> DriveKey {
    use std::os::unix::fs::MetadataExt;
    path.ancestors()
        .find_map(|dir| dir.metadata().ok())
        .map_or(DriveKey::Unknown, |meta| DriveKey::Device(meta.dev()))
}

#[cfg(windows)]
fn local_key(path: &Path) -> DriveKey {
    use std::path::Component;
    match path.components().next() {
        Some(Component::Prefix(prefix)) => {
            DriveKey::Volume(prefix.as_os_str().to_string_lossy().to_uppercase())
        }
        _ => DriveKey::Unknown,
    }
}

pub fn drive_key(path: &Path) -> DriveKey {
    match mount::parse(path) {
        Some((id, _)) => DriveKey::Server(id),
        None => local_key(path),
    }
}

pub fn job_drive(dest: Option<&Path>, sources: &[PathBuf]) -> DriveKey {
    dest.or(sources.first().map(PathBuf::as_path))
        .map_or(DriveKey::Unknown, drive_key)
}

struct Entry<T> {
    id: JobId,
    key: DriveKey,
    item: T,
}

pub struct JobQueue<T> {
    next: JobId,
    entries: Vec<Entry<T>>,
}

impl<T> Default for JobQueue<T> {
    fn default() -> Self {
        Self {
            next: 0,
            entries: Vec::new(),
        }
    }
}

impl<T> JobQueue<T> {
    pub fn push(&mut self, key: DriveKey, item: T) -> JobId {
        let id = self.next;
        self.next += 1;
        self.entries.push(Entry { id, key, item });
        id
    }

    pub fn next_ready(&mut self, running: &[DriveKey]) -> Option<(JobId, DriveKey, T)> {
        let at = self
            .entries
            .iter()
            .position(|e| !running.contains(&e.key))?;
        let Entry { id, key, item } = self.entries.remove(at);
        Some((id, key, item))
    }

    pub fn waiting(&self) -> Vec<(JobId, &T)> {
        self.entries.iter().map(|e| (e.id, &e.item)).collect()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn cancel(&mut self, id: JobId) -> Option<T> {
        let at = self.entries.iter().position(|e| e.id == id)?;
        Some(self.entries.remove(at).item)
    }

    pub fn move_up(&mut self, id: JobId) -> bool {
        match self.entries.iter().position(|e| e.id == id) {
            Some(at) if at > 0 => {
                self.entries.swap(at, at - 1);
                true
            }
            _ => false,
        }
    }

    pub fn move_down(&mut self, id: JobId) -> bool {
        match self.entries.iter().position(|e| e.id == id) {
            Some(at) if at + 1 < self.entries.len() => {
                self.entries.swap(at, at + 1);
                true
            }
            _ => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(n: u64) -> DriveKey {
        DriveKey::Device(n)
    }

    fn names(queue: &JobQueue<&'static str>) -> Vec<&'static str> {
        queue.waiting().into_iter().map(|(_, n)| *n).collect()
    }

    fn filled() -> (JobQueue<&'static str>, [JobId; 3]) {
        let mut queue = JobQueue::default();
        let a = queue.push(key(1), "a");
        let b = queue.push(key(1), "b");
        let c = queue.push(key(1), "c");
        (queue, [a, b, c])
    }

    #[test]
    fn a_job_for_a_busy_drive_waits() {
        let mut queue = JobQueue::default();
        queue.push(key(1), "a");
        assert!(queue.next_ready(&[key(1)]).is_none());
        assert_eq!(names(&queue), ["a"]);
    }

    #[test]
    fn jobs_for_different_drives_run_together() {
        let mut queue = JobQueue::default();
        queue.push(key(1), "a");
        queue.push(key(2), "b");
        let (_, first, item) = queue.next_ready(&[]).unwrap();
        assert_eq!((first, item), (key(1), "a"));
        let (_, second, item) = queue.next_ready(&[key(1)]).unwrap();
        assert_eq!((second, item), (key(2), "b"));
        assert!(queue.is_empty());
    }

    #[test]
    fn a_ready_job_goes_ahead_of_an_older_one_that_waits() {
        let mut queue = JobQueue::default();
        queue.push(key(1), "a");
        queue.push(key(2), "b");
        let (_, _, item) = queue.next_ready(&[key(1)]).unwrap();
        assert_eq!(item, "b");
        assert_eq!(names(&queue), ["a"]);
    }

    #[test]
    fn jobs_for_one_drive_come_out_in_the_order_they_went_in() {
        let (mut queue, _) = filled();
        let order: Vec<_> =
            std::iter::from_fn(|| queue.next_ready(&[]).map(|(_, _, item)| item)).collect();
        assert_eq!(order, ["a", "b", "c"]);
    }

    #[test]
    fn cancel_removes_only_that_job() {
        let (mut queue, [_, b, _]) = filled();
        assert_eq!(queue.cancel(b), Some("b"));
        assert_eq!(names(&queue), ["a", "c"]);
        assert_eq!(queue.cancel(b), None);
    }

    #[test]
    fn move_up_swaps_with_the_job_before_and_stops_at_the_top() {
        let (mut queue, [a, _, c]) = filled();
        assert!(queue.move_up(c));
        assert_eq!(names(&queue), ["a", "c", "b"]);
        assert!(!queue.move_up(a));
        assert!(!queue.move_up(99));
        assert_eq!(names(&queue), ["a", "c", "b"]);
    }

    #[test]
    fn move_down_swaps_with_the_job_after_and_stops_at_the_bottom() {
        let (mut queue, [a, b, _]) = filled();
        assert!(queue.move_down(a));
        assert_eq!(names(&queue), ["b", "a", "c"]);
        assert!(queue.move_down(a));
        assert!(!queue.move_down(a));
        assert!(!queue.move_down(99));
        assert_eq!(names(&queue), ["b", "c", "a"]);
        assert!(!queue.move_up(b));
    }

    #[test]
    fn ids_are_never_reused() {
        let mut queue = JobQueue::default();
        let a = queue.push(key(1), "a");
        queue.cancel(a);
        assert_ne!(queue.push(key(1), "b"), a);
    }

    #[test]
    fn two_folders_in_one_directory_share_a_drive() {
        let tmp = tempfile::tempdir().unwrap();
        let (one, two) = (tmp.path().join("one"), tmp.path().join("two"));
        std::fs::create_dir(&one).unwrap();
        assert_eq!(drive_key(&one), drive_key(&two));
        assert_eq!(drive_key(&one.join("deep/er")), drive_key(&one));
    }

    #[test]
    fn a_server_path_is_not_a_local_drive() {
        let tmp = tempfile::tempdir().unwrap();
        let remote = mount::remote_path("box", "/srv/files");
        assert_eq!(drive_key(&remote), DriveKey::Server("box".into()));
        assert_ne!(drive_key(&remote), drive_key(tmp.path()));
        assert_ne!(
            drive_key(&remote),
            drive_key(&mount::remote_path("other", "/srv"))
        );
    }

    #[cfg(unix)]
    #[test]
    fn a_path_with_no_existing_parent_has_an_unknown_drive() {
        assert_eq!(drive_key(Path::new("")), DriveKey::Unknown);
    }

    #[test]
    fn a_job_with_no_destination_uses_the_drive_of_its_first_source() {
        let tmp = tempfile::tempdir().unwrap();
        let source = tmp.path().join("gone.txt");
        assert_eq!(job_drive(None, &[source]), drive_key(tmp.path()));
        assert_eq!(job_drive(Some(tmp.path()), &[]), drive_key(tmp.path()));
        assert_eq!(job_drive(None, &[]), DriveKey::Unknown);
    }
}
