use std::cell::Cell;
use std::path::Path;
#[cfg(windows)]
use std::path::PathBuf;
use std::sync::mpsc;
use std::time::{Duration, Instant};

use parking_lot::Mutex;

const MAX_NAMES: usize = 3;
const LOOKUP_LIMIT: Duration = Duration::from_secs(2);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Need {
    Read,
    Change,
}

pub type Lookup = fn(&Path, Need) -> Vec<String>;

static LOOKUP: Mutex<Option<Lookup>> = Mutex::new(None);

pub fn set_lookup(lookup: Option<Lookup>) {
    *LOOKUP.lock() = lookup;
}

pub struct Budget {
    left: Cell<Duration>,
}

impl Budget {
    pub fn start() -> Self {
        Self {
            left: Cell::new(LOOKUP_LIMIT),
        }
    }

    fn left(&self) -> Duration {
        self.left.get()
    }

    fn spend(&self, used: Duration) {
        self.left.set(self.left.get().saturating_sub(used));
    }
}

#[derive(Default)]
struct Found {
    folder: bool,
    programs: Vec<String>,
}

pub fn sentence(subject: &str, programs: &[String]) -> Option<String> {
    let mut names: Vec<&str> = Vec::new();
    for name in programs {
        if !names.contains(&name.as_str()) {
            names.push(name);
        }
    }
    if names.is_empty() {
        return None;
    }
    let more = names.len().saturating_sub(MAX_NAMES);
    let shown = &names[..names.len().min(MAX_NAMES)];
    let list = match shown.split_last() {
        Some((last, rest)) if more == 0 && !rest.is_empty() => {
            format!("{} and {last}", rest.join(", "))
        }
        Some((last, _)) if more == 0 => last.to_string(),
        _ => format!("{} and {more} more", shown.join(", ")),
    };
    Some(format!("{subject} open in {list}."))
}

fn join(error: &str, sentence: &str) -> String {
    let stop = if error.ends_with(['.', '!', '?']) {
        " "
    } else {
        ". "
    };
    format!("{error}{stop}{sentence}")
}

fn subject(path: &Path, folder: bool) -> String {
    let name = path
        .file_name()
        .unwrap_or(path.as_os_str())
        .to_string_lossy();
    if folder {
        format!("Files in {name} are")
    } else {
        format!("{name} is")
    }
}

fn message(error: &str, subject: &str, programs: &[String]) -> Option<String> {
    sentence(subject, programs).map(|s| join(error, &s))
}

pub fn explain(paths: &[(&Path, Need)], error: &str, budget: &Budget) -> String {
    paths
        .iter()
        .find_map(|(path, need)| {
            let found = find(path, *need, budget);
            message(error, &subject(path, found.folder), &found.programs)
        })
        .unwrap_or_else(|| error.to_string())
}

fn find(path: &Path, need: Need, budget: &Budget) -> Found {
    let left = budget.left();
    let lookup = *LOOKUP.lock();
    let started = Instant::now();
    let answer = if left.is_zero() || (lookup.is_none() && !cfg!(windows)) {
        None
    } else {
        let (tx, rx) = mpsc::channel();
        let owned = path.to_path_buf();
        std::thread::spawn(move || {
            let folder = owned.is_dir();
            let programs = lookup.unwrap_or(platform)(&owned, need);
            let _ = tx.send(Found { folder, programs });
        });
        rx.recv_timeout(left).ok()
    };
    budget.spend(started.elapsed());
    answer.unwrap_or_default()
}

#[cfg(windows)]
fn platform(path: &Path, need: Need) -> Vec<String> {
    programs_holding(path, need, Some(std::process::id()))
}

#[cfg(not(windows))]
fn platform(_path: &Path, _need: Need) -> Vec<String> {
    Vec::new()
}

#[cfg(windows)]
const FILE_READ_DATA: u32 = 0x1;
#[cfg(windows)]
const FILE_WRITE_DATA: u32 = 0x2;
#[cfg(windows)]
const DELETE: u32 = 0x10000;
#[cfg(windows)]
const SHARE_ALL: u32 = 0x7;

#[cfg(windows)]
pub fn programs_holding(path: &Path, need: Need, skip_pid: Option<u32>) -> Vec<String> {
    let deadline = Instant::now() + LOOKUP_LIMIT / 2;
    holders(&blocked_under(path, need, deadline), skip_pid)
}

#[cfg(windows)]
fn open_as(path: &Path, access: u32) -> std::io::Result<std::fs::File> {
    use std::os::windows::fs::OpenOptionsExt;
    std::fs::OpenOptions::new()
        .access_mode(access)
        .share_mode(SHARE_ALL)
        .open(path)
}

#[cfg(windows)]
fn busy(error: &std::io::Error) -> bool {
    matches!(error.raw_os_error(), Some(32 | 33))
}

#[cfg(windows)]
fn blocked(path: &Path, need: Need) -> bool {
    match need {
        Need::Read => open_as(path, FILE_READ_DATA)
            .err()
            .is_some_and(|e| busy(&e)),
        Need::Change => match open_as(path, DELETE) {
            Err(e) => busy(&e),
            Ok(_) => open_as(path, FILE_WRITE_DATA)
                .err()
                .is_some_and(|e| busy(&e)),
        },
    }
}

#[cfg(windows)]
fn blocked_under(path: &Path, need: Need, deadline: Instant) -> Vec<PathBuf> {
    let mut found = Vec::new();
    let mut stack = vec![path.to_path_buf()];
    while let Some(current) = stack.pop() {
        if Instant::now() >= deadline {
            break;
        }
        match std::fs::symlink_metadata(&current) {
            Ok(meta) if meta.is_dir() => {
                if let Ok(entries) = std::fs::read_dir(&current) {
                    stack.extend(entries.flatten().map(|entry| entry.path()));
                }
            }
            Ok(meta) if meta.is_file() && blocked(&current, need) => found.push(current),
            _ => {}
        }
    }
    found
}

#[cfg(windows)]
fn holders(files: &[PathBuf], skip_pid: Option<u32>) -> Vec<String> {
    let infos = if files.is_empty() {
        Vec::new()
    } else {
        start_session().map_or_else(Vec::new, |session| {
            let infos = processes(session, files);
            end_session(session);
            infos
        })
    };
    infos
        .iter()
        .filter(|info| skip_pid != Some(info.Process.dwProcessId))
        .map(|info| {
            let app = wide_text(&info.strAppName);
            if app.is_empty() {
                wide_text(&info.strServiceShortName)
            } else {
                app
            }
        })
        .filter(|name| !name.is_empty())
        .collect()
}

#[cfg(windows)]
fn start_session() -> Option<u32> {
    use windows::core::PWSTR;
    use windows::Win32::Foundation::ERROR_SUCCESS;
    use windows::Win32::System::RestartManager::{RmStartSession, CCH_RM_SESSION_KEY};

    let mut session = 0u32;
    let mut key = [0u16; CCH_RM_SESSION_KEY as usize + 1];
    let status = unsafe { RmStartSession(&mut session, None, PWSTR(key.as_mut_ptr())) };
    (status == ERROR_SUCCESS).then_some(session)
}

#[cfg(windows)]
fn end_session(session: u32) {
    use windows::Win32::System::RestartManager::RmEndSession;
    let _ = unsafe { RmEndSession(session) };
}

#[cfg(windows)]
fn processes(
    session: u32,
    files: &[PathBuf],
) -> Vec<windows::Win32::System::RestartManager::RM_PROCESS_INFO> {
    use std::os::windows::ffi::OsStrExt;
    use windows::core::PCWSTR;
    use windows::Win32::Foundation::ERROR_MORE_DATA;
    use windows::Win32::System::RestartManager::{RmGetList, RmRegisterResources, RM_PROCESS_INFO};

    const REGISTER_CHUNK: usize = 256;

    let wide: Vec<Vec<u16>> = files
        .iter()
        .map(|file| file.as_os_str().encode_wide().chain(Some(0)).collect())
        .collect();
    for chunk in wide.chunks(REGISTER_CHUNK) {
        let pointers: Vec<PCWSTR> = chunk.iter().map(|w| PCWSTR(w.as_ptr())).collect();
        let _ = unsafe { RmRegisterResources(session, Some(&pointers), None, None) };
    }
    let mut needed = 0u32;
    let mut count = 0u32;
    let mut reasons = 0u32;
    let first = unsafe { RmGetList(session, &mut needed, &mut count, None, &mut reasons) };
    if first == ERROR_MORE_DATA && needed > 0 {
        let mut infos = vec![RM_PROCESS_INFO::default(); needed as usize];
        count = needed;
        let _ = unsafe {
            RmGetList(
                session,
                &mut needed,
                &mut count,
                Some(infos.as_mut_ptr()),
                &mut reasons,
            )
        };
        infos.truncate(count as usize);
        infos
    } else {
        Vec::new()
    }
}

#[cfg(windows)]
fn wide_text(units: &[u16]) -> String {
    let end = units.iter().position(|&u| u == 0).unwrap_or(units.len());
    String::from_utf16_lossy(&units[..end])
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicBool, Ordering};

    static LOCK: Mutex<()> = Mutex::new(());

    struct Fake;

    impl Fake {
        fn set(lookup: Lookup) -> Self {
            set_lookup(Some(lookup));
            Fake
        }
    }

    impl Drop for Fake {
        fn drop(&mut self) {
            set_lookup(None);
        }
    }

    fn names(list: &[&str]) -> Vec<String> {
        list.iter().map(|name| name.to_string()).collect()
    }

    fn word() -> Vec<String> {
        vec!["Microsoft Word".to_string()]
    }

    fn held(path: &Path, need: Need) -> Vec<String> {
        let name = path
            .file_name()
            .map_or(String::new(), |n| n.to_string_lossy().into_owned());
        if need == Need::Change && name.starts_with("oi-held") {
            word()
        } else {
            Vec::new()
        }
    }

    static ANSWER: AtomicBool = AtomicBool::new(false);

    fn slow(path: &Path, need: Need) -> Vec<String> {
        while !ANSWER.load(Ordering::Acquire) {
            std::thread::sleep(Duration::from_millis(10));
        }
        held(path, need)
    }

    #[test]
    fn open_in_one_program_is_named() {
        assert_eq!(
            sentence("report.docx is", &names(&["Microsoft Word"])).as_deref(),
            Some("report.docx is open in Microsoft Word.")
        );
    }

    #[test]
    fn open_in_two_programs_are_joined_with_and() {
        assert_eq!(
            sentence("a.txt is", &names(&["Word", "Excel"])).as_deref(),
            Some("a.txt is open in Word and Excel.")
        );
    }

    #[test]
    fn open_in_three_programs_are_all_named() {
        assert_eq!(
            sentence("a.txt is", &names(&["Word", "Excel", "Photos"])).as_deref(),
            Some("a.txt is open in Word, Excel and Photos.")
        );
    }

    #[test]
    fn open_in_more_than_three_programs_name_three_and_count_the_rest() {
        let programs = names(&["Word", "Excel", "Photos", "Notes", "Mail"]);
        assert_eq!(
            sentence("a.txt is", &programs).as_deref(),
            Some("a.txt is open in Word, Excel, Photos and 2 more.")
        );
    }

    #[test]
    fn open_in_a_program_listed_twice_is_named_once() {
        assert_eq!(
            sentence("a.txt is", &names(&["Word", "Word", "Excel"])).as_deref(),
            Some("a.txt is open in Word and Excel.")
        );
    }

    #[test]
    fn open_in_no_program_gives_no_sentence() {
        assert_eq!(sentence("a.txt is", &[]), None);
    }

    #[test]
    fn open_in_text_without_a_stop_gets_a_full_stop_before_the_sentence() {
        assert_eq!(
            message(
                "Access is denied",
                "report.docx is",
                &names(&["Microsoft Word"])
            )
            .as_deref(),
            Some("Access is denied. report.docx is open in Microsoft Word.")
        );
    }

    #[test]
    fn open_in_text_with_a_stop_mark_gets_one_space_before_the_sentence() {
        for error in ["Disk full.", "Disk full!", "Disk full?"] {
            assert_eq!(
                message(error, "report.docx is", &names(&["Microsoft Word"])),
                Some(format!("{error} report.docx is open in Microsoft Word."))
            );
        }
    }

    #[test]
    fn open_in_no_program_keeps_the_old_text() {
        assert_eq!(message("Permission denied", "report.docx is", &[]), None);
    }

    #[test]
    fn open_in_a_folder_is_named_by_its_files() {
        assert_eq!(subject(Path::new("Reports"), true), "Files in Reports are");
        assert_eq!(subject(Path::new("report.docx"), false), "report.docx is");
    }

    #[test]
    fn open_in_names_the_first_blocked_path_not_the_source() {
        let _lock = LOCK.lock();
        let _fake = Fake::set(held);
        let budget = Budget::start();
        assert_eq!(
            explain(
                &[
                    (Path::new("plain.txt"), Need::Change),
                    (Path::new("oi-held-copy.txt"), Need::Change),
                ],
                "Failed",
                &budget,
            ),
            "Failed. oi-held-copy.txt is open in Microsoft Word."
        );
    }

    #[test]
    fn open_in_a_path_blocked_only_for_reading_is_not_named_for_a_change() {
        let _lock = LOCK.lock();
        let _fake = Fake::set(held);
        let budget = Budget::start();
        assert_eq!(
            explain(&[(Path::new("oi-held.txt"), Need::Read)], "Failed", &budget),
            "Failed"
        );
    }

    #[test]
    fn open_in_no_blocked_path_keeps_the_old_text() {
        let _lock = LOCK.lock();
        let _fake = Fake::set(held);
        let budget = Budget::start();
        assert_eq!(
            explain(&[(Path::new("plain.txt"), Need::Change)], "Failed", &budget),
            "Failed"
        );
    }

    #[test]
    fn open_in_a_spent_budget_asks_nobody() {
        let _lock = LOCK.lock();
        let _fake = Fake::set(held);
        let budget = Budget::start();
        budget.spend(LOOKUP_LIMIT);
        assert_eq!(
            explain(
                &[(Path::new("oi-held.txt"), Need::Change)],
                "Failed",
                &budget
            ),
            "Failed"
        );
    }

    #[test]
    fn open_in_a_lookup_slower_than_the_budget_gives_no_names() {
        let _lock = LOCK.lock();
        let _fake = Fake::set(slow);
        let budget = Budget::start();
        assert_eq!(
            explain(
                &[(Path::new("oi-held.txt"), Need::Change)],
                "Failed",
                &budget
            ),
            "Failed"
        );
        ANSWER.store(true, Ordering::Release);
        assert!(budget.left().is_zero());
    }

    #[test]
    fn open_in_without_a_lookup_nothing_is_named_on_this_system() {
        let _lock = LOCK.lock();
        let budget = Budget::start();
        let dir = tempfile::tempdir().unwrap();
        let missing = dir.path().join("missing.txt");
        assert_eq!(
            explain(&[(missing.as_path(), Need::Change)], "Failed", &budget),
            "Failed"
        );
    }

    #[cfg(not(windows))]
    #[test]
    fn open_in_the_system_names_nothing_off_windows() {
        assert!(platform(Path::new("report.txt"), Need::Change).is_empty());
    }

    #[cfg(windows)]
    mod windows_only {
        use super::*;
        use std::os::windows::fs::OpenOptionsExt;

        fn holder(path: &Path, share: u32) -> std::fs::File {
            std::fs::OpenOptions::new()
                .read(true)
                .share_mode(share)
                .open(path)
                .unwrap()
        }

        fn file_in(dir: &Path, name: &str) -> PathBuf {
            let file = dir.join(name);
            std::fs::write(&file, "held").unwrap();
            file
        }

        #[test]
        fn open_in_a_file_held_by_this_process_names_a_program() {
            let dir = tempfile::tempdir().unwrap();
            let file = file_in(dir.path(), "held.txt");
            let _held = holder(&file, 0);
            assert!(!programs_holding(&file, Need::Read, None).is_empty());
        }

        #[test]
        fn open_in_a_folder_with_a_held_file_names_a_program() {
            let dir = tempfile::tempdir().unwrap();
            let folder = dir.path().join("folder");
            std::fs::create_dir(&folder).unwrap();
            let file = file_in(&folder, "held.txt");
            let _held = holder(&file, 0);
            assert!(!programs_holding(&folder, Need::Read, None).is_empty());
        }

        #[test]
        fn open_in_the_own_process_is_not_listed_when_skipped() {
            let dir = tempfile::tempdir().unwrap();
            let file = file_in(dir.path(), "held.txt");
            let _held = holder(&file, 0);
            assert!(programs_holding(&file, Need::Read, Some(std::process::id())).is_empty());
        }

        #[test]
        fn open_in_an_unheld_file_names_nothing() {
            let dir = tempfile::tempdir().unwrap();
            let file = file_in(dir.path(), "free.txt");
            assert!(programs_holding(&file, Need::Change, None).is_empty());
        }

        #[test]
        fn open_in_a_file_held_with_read_sharing_is_blocked_only_for_a_change() {
            let dir = tempfile::tempdir().unwrap();
            let file = file_in(dir.path(), "read_shared.txt");
            let _held = holder(&file, 1);
            assert!(!blocked(&file, Need::Read));
            assert!(blocked(&file, Need::Change));
        }

        #[test]
        fn open_in_a_file_held_with_full_sharing_is_not_blocked() {
            let dir = tempfile::tempdir().unwrap();
            let file = file_in(dir.path(), "shared.txt");
            let _held = holder(&file, SHARE_ALL);
            assert!(!blocked(&file, Need::Read));
            assert!(!blocked(&file, Need::Change));
        }

        #[test]
        fn open_in_a_file_held_with_no_sharing_is_blocked_for_a_read() {
            let dir = tempfile::tempdir().unwrap();
            let file = file_in(dir.path(), "exclusive.txt");
            let _held = holder(&file, 0);
            assert!(blocked(&file, Need::Read));
        }

        #[test]
        fn open_in_a_link_inside_a_folder_is_not_followed() {
            let dir = tempfile::tempdir().unwrap();
            let outside = dir.path().join("outside");
            let folder = dir.path().join("folder");
            std::fs::create_dir(&outside).unwrap();
            std::fs::create_dir(&folder).unwrap();
            let file = file_in(&outside, "held.txt");
            let _held = holder(&file, 0);
            std::os::windows::fs::symlink_dir(&outside, folder.join("link")).unwrap();
            assert!(programs_holding(&folder, Need::Read, None).is_empty());
        }

        #[test]
        fn open_in_a_hundred_lookups_without_files_do_not_leak_a_session() {
            let dir = tempfile::tempdir().unwrap();
            let empty = dir.path().join("empty");
            std::fs::create_dir(&empty).unwrap();
            for _ in 0..100 {
                assert!(programs_holding(&empty, Need::Change, None).is_empty());
            }
            let file = file_in(dir.path(), "held.txt");
            let _held = holder(&file, 0);
            assert!(!programs_holding(&file, Need::Read, None).is_empty());
        }
    }
}
