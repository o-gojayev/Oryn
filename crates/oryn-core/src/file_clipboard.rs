use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use parking_lot::Mutex;

use crate::vfs::is_virtual;

pub const BUSY: &str = "Another program is using the clipboard. Try again in a moment.";
pub const REFUSED: &str = "Windows did not accept the files on the clipboard. Try again.";

const DROP_COPY: u32 = 1;
const DROP_MOVE: u32 = 2;
const HEADER_LEN: u32 = 20;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Effect {
    Copy,
    Move,
}

#[derive(Clone, Copy)]
pub struct Backend {
    pub publish: fn(&[PathBuf], Effect, &str) -> Result<(), String>,
    pub cut: fn() -> Option<Vec<PathBuf>>,
    pub clear: fn(),
}

static BACKEND: Mutex<Option<Backend>> = Mutex::new(None);

pub fn set_backend(backend: Option<Backend>) {
    *BACKEND.lock() = backend;
}

pub fn offered(paths: &[PathBuf]) -> bool {
    !paths.is_empty() && paths.iter().all(|p| !is_virtual(p))
}

pub fn all_gone(paths: &[PathBuf]) -> bool {
    !paths.is_empty()
        && paths.iter().all(|p| {
            !is_virtual(p)
                && matches!(
                    p.symlink_metadata().map_err(|e| e.kind()),
                    Err(ErrorKind::NotFound | ErrorKind::NotADirectory)
                )
        })
}

pub fn drop_files(paths: &[PathBuf]) -> Vec<u8> {
    let mut bytes = Vec::new();
    bytes.extend_from_slice(&HEADER_LEN.to_le_bytes());
    bytes.extend_from_slice(&[0; 12]);
    bytes.extend_from_slice(&1u32.to_le_bytes());
    for path in paths {
        for unit in name_units(path).into_iter().chain(Some(0)) {
            bytes.extend_from_slice(&unit.to_le_bytes());
        }
    }
    bytes.extend_from_slice(&[0, 0]);
    bytes
}

#[cfg(windows)]
fn name_units(path: &Path) -> Vec<u16> {
    use std::os::windows::ffi::OsStrExt;
    path.as_os_str().encode_wide().collect()
}

#[cfg(windows)]
fn name_from(units: &[u16]) -> PathBuf {
    use std::os::windows::ffi::OsStringExt;
    PathBuf::from(std::ffi::OsString::from_wide(units))
}

#[cfg(not(windows))]
fn name_units(path: &Path) -> Vec<u16> {
    path.to_string_lossy().encode_utf16().collect()
}

#[cfg(not(windows))]
fn name_from(units: &[u16]) -> PathBuf {
    PathBuf::from(String::from_utf16_lossy(units))
}

fn wide(bytes: &[u8]) -> bool {
    bytes
        .get(16..20)
        .and_then(|flag| <[u8; 4]>::try_from(flag).ok())
        .is_some_and(|flag| u32::from_le_bytes(flag) != 0)
}

pub fn files_in(bytes: &[u8]) -> Vec<PathBuf> {
    if !wide(bytes) {
        return Vec::new();
    }
    let Some(start) = bytes.first_chunk::<4>().map(|b| u32::from_le_bytes(*b)) else {
        return Vec::new();
    };
    let units: Vec<u16> = bytes
        .get(start as usize..)
        .unwrap_or_default()
        .as_chunks::<2>()
        .0
        .iter()
        .map(|pair| u16::from_le_bytes(*pair))
        .collect();
    units
        .split(|unit| *unit == 0)
        .take_while(|name| !name.is_empty())
        .map(name_from)
        .collect()
}

pub fn text_bytes(text: &str) -> Vec<u8> {
    text.replace("\r\n", "\n")
        .replace('\n', "\r\n")
        .encode_utf16()
        .chain(Some(0))
        .flat_map(u16::to_le_bytes)
        .collect()
}

pub fn effect_bytes(effect: Effect) -> [u8; 4] {
    match effect {
        Effect::Copy => DROP_COPY,
        Effect::Move => DROP_MOVE,
    }
    .to_le_bytes()
}

pub fn effect_from(bytes: &[u8]) -> Option<Effect> {
    let value = u32::from_le_bytes(*bytes.first_chunk::<4>()?);
    Some(if value & DROP_MOVE != 0 {
        Effect::Move
    } else {
        Effect::Copy
    })
}

pub fn publish(paths: &[PathBuf], effect: Effect, text: &str) -> Result<(), String> {
    if !offered(paths) {
        return Ok(());
    }
    match *BACKEND.lock() {
        Some(backend) => (backend.publish)(paths, effect, text),
        None => system::publish(paths, effect, text),
    }
}

pub fn cut() -> Option<Vec<PathBuf>> {
    match *BACKEND.lock() {
        Some(backend) => (backend.cut)(),
        None => system::cut(),
    }
}

pub fn clear() {
    match *BACKEND.lock() {
        Some(backend) => (backend.clear)(),
        None => system::clear(),
    }
}

#[cfg(not(windows))]
mod system {
    use super::*;

    pub fn publish(_: &[PathBuf], _: Effect, _: &str) -> Result<(), String> {
        Ok(())
    }

    pub fn cut() -> Option<Vec<PathBuf>> {
        None
    }

    pub fn clear() {}
}

#[cfg(windows)]
mod system {
    use std::time::Duration;

    use windows::core::w;
    use windows::Win32::Foundation::{GlobalFree, HANDLE, HGLOBAL};
    use windows::Win32::System::DataExchange::{
        CloseClipboard, EmptyClipboard, GetClipboardData, OpenClipboard, RegisterClipboardFormatW,
        SetClipboardData,
    };
    use windows::Win32::System::Memory::{
        GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock, GMEM_MOVEABLE,
    };
    use windows::Win32::System::Ole::{CF_HDROP, CF_UNICODETEXT};

    use super::*;

    const ATTEMPTS: u32 = 10;
    const WAIT: Duration = Duration::from_millis(30);

    struct Open;

    impl Open {
        fn new() -> Result<Self, String> {
            for attempt in 0..ATTEMPTS {
                if attempt > 0 {
                    std::thread::sleep(WAIT);
                }
                if unsafe { OpenClipboard(None) }.is_ok() {
                    return Ok(Self);
                }
            }
            Err(BUSY.into())
        }
    }

    impl Drop for Open {
        fn drop(&mut self) {
            unsafe { CloseClipboard() }.ok();
        }
    }

    fn drop_effect_format() -> u32 {
        unsafe { RegisterClipboardFormatW(w!("Preferred DropEffect")) }
    }

    fn put(format: u32, bytes: &[u8]) -> Result<(), String> {
        unsafe {
            let global =
                GlobalAlloc(GMEM_MOVEABLE, bytes.len()).map_err(|_| REFUSED.to_string())?;
            let target = GlobalLock(global);
            if target.is_null() {
                GlobalFree(Some(global)).ok();
                return Err(REFUSED.into());
            }
            std::ptr::copy_nonoverlapping(bytes.as_ptr(), target as *mut u8, bytes.len());
            GlobalUnlock(global).ok();
            if SetClipboardData(format, Some(HANDLE(global.0))).is_err() {
                GlobalFree(Some(global)).ok();
                return Err(REFUSED.into());
            }
        }
        Ok(())
    }

    pub fn read(format: u32) -> Option<Vec<u8>> {
        unsafe {
            let global = HGLOBAL(GetClipboardData(format).ok()?.0);
            let size = GlobalSize(global);
            let source = GlobalLock(global);
            if source.is_null() {
                return None;
            }
            let bytes = std::slice::from_raw_parts(source as *const u8, size).to_vec();
            GlobalUnlock(global).ok();
            Some(bytes)
        }
    }

    pub fn publish(paths: &[PathBuf], effect: Effect, text: &str) -> Result<(), String> {
        let _open = Open::new()?;
        unsafe { EmptyClipboard() }.map_err(|_| REFUSED.to_string())?;
        put(CF_UNICODETEXT.0 as u32, &text_bytes(text))?;
        put(CF_HDROP.0 as u32, &drop_files(paths))?;
        put(drop_effect_format(), &effect_bytes(effect))
    }

    pub fn cut() -> Option<Vec<PathBuf>> {
        let _open = Open::new().ok()?;
        if effect_from(&read(drop_effect_format())?) != Some(Effect::Move) {
            return None;
        }
        Some(files_in(&read(CF_HDROP.0 as u32)?)).filter(|files| !files.is_empty())
    }

    pub fn clear() {
        if let Ok(_open) = Open::new() {
            unsafe { EmptyClipboard() }.ok();
        }
    }

    #[cfg(test)]
    pub fn raw(format: u32) -> Option<Vec<u8>> {
        let _open = Open::new().ok()?;
        read(format)
    }

    #[cfg(test)]
    pub fn drop_effect_id() -> u32 {
        drop_effect_format()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    static LOCK: Mutex<()> = Mutex::new(());
    static PUBLISHED: Mutex<Vec<(Vec<PathBuf>, Effect, String)>> = Mutex::new(Vec::new());
    static CLEARS: AtomicUsize = AtomicUsize::new(0);

    fn paths(names: &[&str]) -> Vec<PathBuf> {
        names.iter().map(PathBuf::from).collect()
    }

    fn record(p: &[PathBuf], e: Effect, t: &str) -> Result<(), String> {
        PUBLISHED.lock().push((p.to_vec(), e, t.into()));
        Ok(())
    }

    fn fail(_: &[PathBuf], _: Effect, _: &str) -> Result<(), String> {
        Err(BUSY.into())
    }

    fn moving() -> Option<Vec<PathBuf>> {
        Some(paths(&["moved.txt"]))
    }

    fn spent() {
        CLEARS.fetch_add(1, Ordering::SeqCst);
    }

    fn fake(publish: fn(&[PathBuf], Effect, &str) -> Result<(), String>) {
        PUBLISHED.lock().clear();
        CLEARS.store(0, Ordering::SeqCst);
        set_backend(Some(Backend {
            publish,
            cut: moving,
            clear: spent,
        }));
    }

    #[test]
    fn the_file_list_starts_with_a_wide_header_and_ends_with_two_nul_units() {
        let bytes = drop_files(&paths(&["C:\\a.txt"]));
        assert_eq!(&bytes[..4], &20u32.to_le_bytes());
        assert_eq!(&bytes[16..20], &1u32.to_le_bytes());
        assert_eq!(&bytes[4..16], &[0; 12]);
        assert_eq!(bytes.len(), 20 + ("C:\\a.txt".len() + 2) * 2);
        assert_eq!(&bytes[bytes.len() - 4..], &[0, 0, 0, 0]);
    }

    #[test]
    fn names_with_spaces_any_alphabet_and_long_paths_survive_the_file_list() {
        let long = format!("C:\\{}\\file.txt", "very long folder ".repeat(40));
        let list = paths(&[
            "C:\\My Documents\\report final.txt",
            "C:\\Users\\Zoë\\Фото\\отчёт.docx",
            "D:\\日本語\\ファイル.txt",
            "E:\\emoji \u{1F600}\\x.txt",
            &long,
        ]);
        assert_eq!(files_in(&drop_files(&list)), list);
    }

    #[test]
    fn an_empty_or_cut_off_file_list_gives_no_files() {
        assert!(files_in(&[]).is_empty());
        assert!(files_in(&drop_files(&[])).is_empty());
        assert!(files_in(&[0xff, 0, 0, 0]).is_empty());
    }

    #[test]
    fn a_file_list_in_the_8_bit_form_counts_as_no_files() {
        let mut bytes = drop_files(&paths(&["C:\\a.txt"]));
        bytes[16..20].copy_from_slice(&0u32.to_le_bytes());
        assert!(files_in(&bytes).is_empty());
        assert!(files_in(&bytes[..19]).is_empty());
    }

    #[test]
    fn text_goes_out_with_windows_line_ends_and_one_terminator() {
        let units: Vec<u16> = text_bytes("a\nb\r\nc")
            .chunks(2)
            .map(|p| u16::from_le_bytes([p[0], p[1]]))
            .collect();
        assert_eq!(
            String::from_utf16(&units[..units.len() - 1]).unwrap(),
            "a\r\nb\r\nc"
        );
        assert_eq!(units.last(), Some(&0));
    }

    #[test]
    fn the_drop_effect_is_one_for_copy_and_two_for_move() {
        assert_eq!(effect_bytes(Effect::Copy), [1, 0, 0, 0]);
        assert_eq!(effect_bytes(Effect::Move), [2, 0, 0, 0]);
    }

    #[test]
    fn the_drop_effect_is_read_back_and_a_copy_with_link_bit_is_a_copy() {
        assert_eq!(effect_from(&effect_bytes(Effect::Move)), Some(Effect::Move));
        assert_eq!(effect_from(&effect_bytes(Effect::Copy)), Some(Effect::Copy));
        assert_eq!(effect_from(&5u32.to_le_bytes()), Some(Effect::Copy));
        assert_eq!(effect_from(&[2, 0]), None);
    }

    #[test]
    fn only_real_files_are_offered_to_other_programs() {
        let tmp = tempfile::tempdir().unwrap();
        let file = tmp.path().join("a.txt");
        std::fs::write(&file, "x").unwrap();
        assert!(offered(std::slice::from_ref(&file)));
        assert!(!offered(&[]));
        let pack = tmp.path().join("pack.zip");
        let mut zip = zip::ZipWriter::new(std::fs::File::create(&pack).unwrap());
        zip.start_file("in.txt", zip::write::SimpleFileOptions::default())
            .unwrap();
        zip.finish().unwrap();
        assert!(offered(std::slice::from_ref(&pack)));
        assert!(!offered(&[file.clone(), pack.join("in.txt")]));
        assert!(!offered(&[PathBuf::from("sftp://box/home/a.txt")]));
    }

    #[test]
    fn only_a_list_of_local_files_that_are_all_gone_counts_as_gone() {
        let tmp = tempfile::tempdir().unwrap();
        let file = tmp.path().join("a.txt");
        std::fs::write(&file, "x").unwrap();
        let gone = tmp.path().join("gone.txt");
        let remote = PathBuf::from("sftp://box/home/a.txt");
        assert!(all_gone(&[gone.clone(), tmp.path().join("also gone.txt")]));
        assert!(!all_gone(&[]));
        assert!(!all_gone(&[gone.clone(), file]));
        assert!(!all_gone(&[gone, remote]));
    }

    #[test]
    fn a_path_below_a_file_is_gone() {
        let tmp = tempfile::tempdir().unwrap();
        let file = tmp.path().join("a.txt");
        std::fs::write(&file, "x").unwrap();
        assert!(all_gone(&[file.join("below.txt")]));
    }

    #[cfg(unix)]
    #[test]
    fn a_file_the_disk_cannot_read_is_not_gone() {
        use std::os::unix::fs::PermissionsExt;
        let tmp = tempfile::tempdir().unwrap();
        let locked = tmp.path().join("locked");
        std::fs::create_dir(&locked).unwrap();
        let inside = locked.join("a.txt");
        std::fs::write(&inside, "x").unwrap();
        std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o000)).unwrap();
        let gone = all_gone(std::slice::from_ref(&inside));
        std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o755)).unwrap();
        assert!(!gone);
        assert!(all_gone(&[tmp.path().join("missing").join("a.txt")]));
    }

    #[test]
    fn publishing_hands_the_files_effect_and_text_to_the_system() {
        let _lock = LOCK.lock();
        fake(record);
        let tmp = tempfile::tempdir().unwrap();
        let file = tmp.path().join("a.txt");
        std::fs::write(&file, "x").unwrap();
        publish(std::slice::from_ref(&file), Effect::Move, "text").unwrap();
        assert_eq!(cut(), Some(paths(&["moved.txt"])));
        clear();
        set_backend(None);
        assert_eq!(
            *PUBLISHED.lock(),
            vec![(vec![file], Effect::Move, "text".to_string())]
        );
        assert_eq!(CLEARS.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn files_in_an_archive_or_on_a_server_are_not_handed_to_the_system() {
        let _lock = LOCK.lock();
        fake(record);
        publish(&paths(&["sftp://box/home/a.txt"]), Effect::Copy, "t").unwrap();
        publish(&[], Effect::Copy, "").unwrap();
        set_backend(None);
        assert!(PUBLISHED.lock().is_empty());
    }

    #[test]
    fn a_busy_clipboard_is_an_error_with_a_plain_message() {
        let _lock = LOCK.lock();
        fake(fail);
        let tmp = tempfile::tempdir().unwrap();
        let file = tmp.path().join("a.txt");
        std::fs::write(&file, "x").unwrap();
        let result = publish(&[file], Effect::Copy, "t");
        set_backend(None);
        assert_eq!(result, Err(BUSY.to_string()));
        assert_eq!(
            BUSY,
            "Another program is using the clipboard. Try again in a moment."
        );
        assert!(REFUSED.starts_with("Windows did not accept"));
    }

    #[cfg(not(windows))]
    #[test]
    fn without_windows_the_clipboard_part_does_nothing() {
        let _lock = LOCK.lock();
        set_backend(None);
        let tmp = tempfile::tempdir().unwrap();
        let file = tmp.path().join("a.txt");
        std::fs::write(&file, "x").unwrap();
        assert_eq!(publish(&[file], Effect::Move, "t"), Ok(()));
        assert_eq!(cut(), None);
        clear();
    }

    #[cfg(windows)]
    mod on_windows {
        use super::*;
        use std::io::{BufRead, BufReader};
        use std::process::{Command, Stdio};

        const HOLD: &str = r#"Add-Type -AssemblyName System.Windows.Forms; Add-Type -Namespace Held -Name Clip -MemberDefinition '[DllImport("user32.dll")] public static extern bool OpenClipboard(System.IntPtr h);'; $w = New-Object System.Windows.Forms.Form; [Held.Clip]::OpenClipboard($w.Handle); [Console]::In.ReadLine() | Out-Null"#;
        use windows::Win32::System::Ole::{CF_HDROP, CF_UNICODETEXT};

        fn sample(tmp: &tempfile::TempDir) -> Vec<PathBuf> {
            let one = tmp.path().join("one two.txt");
            let two = tmp.path().join("Фото");
            std::fs::write(&one, "x").unwrap();
            std::fs::create_dir(&two).unwrap();
            vec![one, two]
        }

        #[test]
        fn a_name_with_a_broken_character_goes_out_and_comes_back_unchanged() {
            use std::os::windows::ffi::OsStringExt;
            let broken = PathBuf::from(std::ffi::OsString::from_wide(&[
                0x43, 0x3a, 0x5c, 0xd800, 0x2e, 0x74, 0x78, 0x74,
            ]));
            assert_eq!(
                files_in(&drop_files(std::slice::from_ref(&broken))),
                vec![broken]
            );
        }

        fn utf16(bytes: &[u8]) -> String {
            let units: Vec<u16> = bytes
                .as_chunks::<2>()
                .0
                .iter()
                .map(|p| u16::from_le_bytes(*p))
                .take_while(|u| *u != 0)
                .collect();
            String::from_utf16(&units).unwrap()
        }

        #[test]
        fn a_copy_puts_files_text_and_the_copy_effect_on_the_real_clipboard() {
            let _lock = LOCK.lock();
            set_backend(None);
            let tmp = tempfile::tempdir().unwrap();
            let list = sample(&tmp);
            publish(&list, Effect::Copy, "one\ntwo").unwrap();
            assert_eq!(files_in(&system::raw(CF_HDROP.0 as u32).unwrap()), list);
            assert_eq!(
                utf16(&system::raw(CF_UNICODETEXT.0 as u32).unwrap()),
                "one\r\ntwo"
            );
            assert_eq!(cut(), None);
            clear();
        }

        #[test]
        fn a_cut_puts_the_move_effect_on_the_real_clipboard() {
            let _lock = LOCK.lock();
            set_backend(None);
            let tmp = tempfile::tempdir().unwrap();
            let list = sample(&tmp);
            publish(&list, Effect::Move, "t").unwrap();
            assert_eq!(
                system::raw(system::drop_effect_id()).unwrap(),
                effect_bytes(Effect::Move)
            );
            assert_eq!(cut(), Some(list));
            clear();
        }

        #[test]
        fn clearing_empties_the_real_clipboard() {
            let _lock = LOCK.lock();
            set_backend(None);
            let tmp = tempfile::tempdir().unwrap();
            publish(&sample(&tmp), Effect::Move, "t").unwrap();
            clear();
            assert_eq!(cut(), None);
            assert!(system::raw(CF_HDROP.0 as u32).is_none());
        }

        #[test]
        fn a_clipboard_held_by_another_program_gives_the_busy_message() {
            let _lock = LOCK.lock();
            set_backend(None);
            let tmp = tempfile::tempdir().unwrap();
            let list = sample(&tmp);
            let mut holder = Command::new("powershell")
                .args(["-NoProfile", "-Command", HOLD])
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .spawn()
                .unwrap();
            let mut held = String::new();
            BufReader::new(holder.stdout.as_mut().unwrap())
                .read_line(&mut held)
                .unwrap();
            let result = publish(&list, Effect::Copy, "t");
            drop(holder.stdin.take());
            holder.wait().unwrap();
            assert_eq!(held.trim(), "True");
            assert_eq!(result, Err(BUSY.to_string()));
        }
    }
}
