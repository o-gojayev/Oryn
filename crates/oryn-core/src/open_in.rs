use std::path::Path;
#[cfg(windows)]
use std::path::PathBuf;
#[cfg(windows)]
use std::time::{Duration, Instant};

use parking_lot::Mutex;

const MAX_NAMES: usize = 3;
#[cfg(windows)]
const LOOKUP_LIMIT: Duration = Duration::from_secs(2);
#[cfg(windows)]
const REGISTER_CHUNK: usize = 256;

pub type Lookup = fn(&[&Path]) -> Vec<String>;

static LOOKUP: Mutex<Option<Lookup>> = Mutex::new(None);

pub fn set_lookup(lookup: Option<Lookup>) {
    *LOOKUP.lock() = lookup;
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

pub fn explain_with(path: &Path, error: &str, programs: &[String]) -> String {
    let subject = if path.is_dir() {
        format!("Files in {} are", file_name(path))
    } else {
        format!("{} is", file_name(path))
    };
    match sentence(&subject, programs) {
        Some(sentence) => format!("{error} {sentence}"),
        None => error.to_string(),
    }
}

pub fn explain(paths: &[&Path], error: &str) -> String {
    let programs = find(paths);
    explain_with(paths[0], error, &programs)
}

fn file_name(path: &Path) -> String {
    path.file_name().map_or_else(
        || path.display().to_string(),
        |n| n.to_string_lossy().into_owned(),
    )
}

fn find(paths: &[&Path]) -> Vec<String> {
    let custom = *LOOKUP.lock();
    match custom {
        Some(lookup) => lookup(paths),
        None => platform(paths),
    }
}

#[cfg(windows)]
fn platform(paths: &[&Path]) -> Vec<String> {
    programs_holding(paths, Some(std::process::id()))
}

#[cfg(not(windows))]
fn platform(_paths: &[&Path]) -> Vec<String> {
    Vec::new()
}

#[cfg(windows)]
pub fn programs_holding(paths: &[&Path], skip_pid: Option<u32>) -> Vec<String> {
    use windows::core::{PCWSTR, PWSTR};
    use windows::Win32::Foundation::{ERROR_MORE_DATA, ERROR_SUCCESS};
    use windows::Win32::System::RestartManager::{
        RmEndSession, RmGetList, RmRegisterResources, RmStartSession, CCH_RM_SESSION_KEY,
        RM_PROCESS_INFO,
    };

    let deadline = Instant::now() + LOOKUP_LIMIT;
    let files = files_under(paths, deadline);
    let mut session = 0u32;
    let mut key = [0u16; CCH_RM_SESSION_KEY as usize + 1];
    let started = unsafe { RmStartSession(&mut session, None, PWSTR(key.as_mut_ptr())) };
    if files.is_empty() || started != ERROR_SUCCESS {
        return Vec::new();
    }
    let wide: Vec<Vec<u16>> = files
        .iter()
        .map(|file| {
            use std::os::windows::ffi::OsStrExt;
            file.as_os_str().encode_wide().chain(Some(0)).collect()
        })
        .collect();
    for chunk in wide.chunks(REGISTER_CHUNK) {
        if Instant::now() >= deadline {
            break;
        }
        let pointers: Vec<PCWSTR> = chunk.iter().map(|w| PCWSTR(w.as_ptr())).collect();
        unsafe {
            let _ = RmRegisterResources(session, Some(&pointers), None, None);
        }
    }
    let mut needed = 0u32;
    let mut count = 0u32;
    let mut reasons = 0u32;
    let first = unsafe { RmGetList(session, &mut needed, &mut count, None, &mut reasons) };
    let mut infos: Vec<RM_PROCESS_INFO> = Vec::new();
    if first == ERROR_MORE_DATA && needed > 0 {
        infos = vec![RM_PROCESS_INFO::default(); needed as usize];
        count = needed;
        unsafe {
            let _ = RmGetList(
                session,
                &mut needed,
                &mut count,
                Some(infos.as_mut_ptr()),
                &mut reasons,
            );
        }
        infos.truncate(count as usize);
    }
    unsafe {
        let _ = RmEndSession(session);
    }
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
fn wide_text(units: &[u16]) -> String {
    let end = units.iter().position(|&u| u == 0).unwrap_or(units.len());
    String::from_utf16_lossy(&units[..end])
}

#[cfg(windows)]
fn files_under(paths: &[&Path], deadline: Instant) -> Vec<PathBuf> {
    let mut found = Vec::new();
    let mut stack: Vec<PathBuf> = paths.iter().map(|p| p.to_path_buf()).collect();
    while let Some(path) = stack.pop() {
        if Instant::now() >= deadline {
            break;
        }
        if path.is_dir() {
            if let Ok(entries) = std::fs::read_dir(&path) {
                stack.extend(entries.flatten().map(|entry| entry.path()));
            }
        } else if path.is_file() {
            found.push(path);
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(list: &[&str]) -> Vec<String> {
        list.iter().map(|name| name.to_string()).collect()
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
    fn open_in_explain_adds_the_sentence_after_the_old_text() {
        assert_eq!(
            explain_with(
                Path::new("report.docx"),
                "Failed to move to trash: access denied",
                &names(&["Microsoft Word"]),
            ),
            "Failed to move to trash: access denied report.docx is open in Microsoft Word."
        );
    }

    #[test]
    fn open_in_explain_keeps_the_old_text_without_programs() {
        assert_eq!(
            explain_with(Path::new("report.docx"), "Permission denied", &[]),
            "Permission denied"
        );
    }

    #[test]
    fn open_in_a_folder_names_the_files_inside_it() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("Reports");
        std::fs::create_dir(&folder).unwrap();
        assert_eq!(
            explain_with(&folder, "Failed", &names(&["Microsoft Excel"])),
            "Failed Files in Reports are open in Microsoft Excel."
        );
    }

    #[test]
    fn open_in_nothing_holds_a_missing_file_on_any_system() {
        let dir = tempfile::tempdir().unwrap();
        let missing = dir.path().join("missing.txt");
        assert_eq!(explain(&[missing.as_path()], "Failed"), "Failed");
    }

    #[cfg(windows)]
    mod windows_only {
        use super::*;
        use std::os::windows::fs::OpenOptionsExt;

        #[test]
        fn open_in_a_file_held_by_this_process_names_a_program() {
            let dir = tempfile::tempdir().unwrap();
            let file = dir.path().join("held.txt");
            std::fs::write(&file, "held").unwrap();
            let _held = std::fs::OpenOptions::new()
                .read(true)
                .share_mode(0)
                .open(&file)
                .unwrap();
            assert!(!programs_holding(&[file.as_path()], None).is_empty());
        }

        #[test]
        fn open_in_a_folder_with_a_held_file_names_a_program() {
            let dir = tempfile::tempdir().unwrap();
            let folder = dir.path().join("folder");
            std::fs::create_dir(&folder).unwrap();
            let file = folder.join("held.txt");
            std::fs::write(&file, "held").unwrap();
            let _held = std::fs::OpenOptions::new()
                .read(true)
                .share_mode(0)
                .open(&file)
                .unwrap();
            assert!(!programs_holding(&[folder.as_path()], None).is_empty());
        }

        #[test]
        fn open_in_the_own_process_is_not_listed_when_skipped() {
            let dir = tempfile::tempdir().unwrap();
            let file = dir.path().join("held.txt");
            std::fs::write(&file, "held").unwrap();
            let _held = std::fs::OpenOptions::new()
                .read(true)
                .share_mode(0)
                .open(&file)
                .unwrap();
            assert!(programs_holding(&[file.as_path()], Some(std::process::id())).is_empty());
        }

        #[test]
        fn open_in_an_unheld_file_names_nothing() {
            let dir = tempfile::tempdir().unwrap();
            let file = dir.path().join("free.txt");
            std::fs::write(&file, "free").unwrap();
            assert!(programs_holding(&[file.as_path()], None).is_empty());
        }
    }
}
