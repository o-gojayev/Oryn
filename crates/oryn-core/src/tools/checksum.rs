use std::ffi::{OsStr, OsString};
use std::fs::{File, Metadata, OpenOptions};
use std::io::{self, ErrorKind, Read, Write};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{mpsc, Arc};

use md5::Md5;
use sha1::Sha1;
use sha2::{Digest, Sha256, Sha512};

use crate::cloud::{listing_state, CloudState};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Algo {
    Sha256,
    Sha512,
    Blake3,
    Sha1,
    Md5,
}

impl Algo {
    pub const ALL: [Algo; 5] = [
        Algo::Sha256,
        Algo::Sha512,
        Algo::Blake3,
        Algo::Sha1,
        Algo::Md5,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Algo::Sha256 => "SHA-256",
            Algo::Sha512 => "SHA-512",
            Algo::Blake3 => "BLAKE3",
            Algo::Sha1 => "SHA-1",
            Algo::Md5 => "MD5",
        }
    }

    pub fn ext(self) -> &'static str {
        match self {
            Algo::Sha256 => "sha256",
            Algo::Sha512 => "sha512",
            Algo::Blake3 => "b3",
            Algo::Sha1 => "sha1",
            Algo::Md5 => "md5",
        }
    }

    pub fn not_secure(self) -> bool {
        matches!(self, Algo::Sha1 | Algo::Md5)
    }

    fn hex_len(self) -> usize {
        match self {
            Algo::Sha256 | Algo::Blake3 => 64,
            Algo::Sha512 => 128,
            Algo::Sha1 => 40,
            Algo::Md5 => 32,
        }
    }

    fn tags(self) -> &'static [&'static str] {
        match self {
            Algo::Sha256 => &["sha256"],
            Algo::Sha512 => &["sha512"],
            Algo::Blake3 => &["b3", "blake3"],
            Algo::Sha1 => &["sha1"],
            Algo::Md5 => &["md5"],
        }
    }

    fn from_name(name: &str) -> Option<Algo> {
        let lower = name.to_ascii_lowercase();
        let name = lower.strip_suffix(".txt").unwrap_or(&lower);
        Algo::ALL.into_iter().find(|a| {
            a.tags().iter().any(|tag| {
                ["", "sum", "sums"].into_iter().any(|end| {
                    let word = format!("{tag}{end}");
                    name.ends_with(&format!(".{word}")) || (!end.is_empty() && name == word)
                })
            })
        })
    }
}

pub fn is_list(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    Algo::from_name(name).is_some() || lower == "checksums" || lower == "checksums.txt"
}

pub enum Hasher {
    Sha256(Sha256),
    Sha512(Sha512),
    Blake3(Box<blake3::Hasher>),
    Sha1(Sha1),
    Md5(Md5),
}

impl Hasher {
    pub fn new(algo: Algo) -> Self {
        match algo {
            Algo::Sha256 => Hasher::Sha256(Sha256::new()),
            Algo::Sha512 => Hasher::Sha512(Sha512::new()),
            Algo::Blake3 => Hasher::Blake3(Box::default()),
            Algo::Sha1 => Hasher::Sha1(Sha1::new()),
            Algo::Md5 => Hasher::Md5(Md5::new()),
        }
    }

    pub fn update(&mut self, data: &[u8]) {
        match self {
            Hasher::Sha256(h) => h.update(data),
            Hasher::Sha512(h) => h.update(data),
            Hasher::Blake3(h) => {
                h.update(data);
            }
            Hasher::Sha1(h) => h.update(data),
            Hasher::Md5(h) => h.update(data),
        }
    }

    pub fn finish(self) -> String {
        match self {
            Hasher::Sha256(h) => hex::encode(h.finalize()),
            Hasher::Sha512(h) => hex::encode(h.finalize()),
            Hasher::Blake3(h) => h.finalize().to_hex().to_string(),
            Hasher::Sha1(h) => hex::encode(h.finalize()),
            Hasher::Md5(h) => hex::encode(h.finalize()),
        }
    }
}

pub type Sums = Vec<(Algo, String)>;

const CHUNK: usize = 1 << 20;

fn not_a_file() -> io::Error {
    io::Error::new(ErrorKind::InvalidInput, "Not a file")
}

fn replaced() -> io::Error {
    io::Error::other("Replaced during the check")
}

struct Checked {
    meta: Metadata,
    id: FileId,
}

#[cfg(unix)]
type FileId = (u64, u64);

#[cfg(windows)]
type FileId = (u32, u64);

#[cfg(unix)]
fn id_of(meta: &Metadata) -> FileId {
    use std::os::unix::fs::MetadataExt;
    (meta.dev(), meta.ino())
}

#[cfg(unix)]
fn check(path: &Path, follow: bool) -> io::Result<Checked> {
    let meta = if follow {
        path.metadata()?
    } else {
        path.symlink_metadata()?
    };
    let id = id_of(&meta);
    Ok(Checked { meta, id })
}

#[cfg(unix)]
fn is_same(_: &File, meta: &Metadata, before: &Checked) -> io::Result<bool> {
    Ok(id_of(meta) == before.id)
}

#[cfg(windows)]
fn handle_id(file: &File) -> io::Result<FileId> {
    use std::os::windows::io::AsRawHandle;
    use windows::Win32::Foundation::HANDLE;
    use windows::Win32::Storage::FileSystem::{
        GetFileInformationByHandle, BY_HANDLE_FILE_INFORMATION,
    };
    let mut info = BY_HANDLE_FILE_INFORMATION::default();
    unsafe { GetFileInformationByHandle(HANDLE(file.as_raw_handle()), &mut info) }?;
    let index = (u64::from(info.nFileIndexHigh) << 32) | u64::from(info.nFileIndexLow);
    Ok((info.dwVolumeSerialNumber, index))
}

#[cfg(windows)]
fn check(path: &Path, follow: bool) -> io::Result<Checked> {
    use std::os::windows::fs::OpenOptionsExt;
    const READ_ATTRIBUTES: u32 = 0x80;
    const SHARE_ALL: u32 = 0x7;
    const BACKUP_SEMANTICS: u32 = 0x0200_0000;
    const OPEN_REPARSE_POINT: u32 = 0x0020_0000;
    let link = if follow { 0 } else { OPEN_REPARSE_POINT };
    let handle = OpenOptions::new()
        .access_mode(READ_ATTRIBUTES)
        .share_mode(SHARE_ALL)
        .custom_flags(BACKUP_SEMANTICS | link)
        .open(path)?;
    let meta = handle.metadata()?;
    if !meta.is_file() {
        return Ok(Checked { meta, id: (0, 0) });
    }
    let id = handle_id(&handle)?;
    Ok(Checked { meta, id })
}

#[cfg(windows)]
fn same_stamp(a: &Metadata, b: &Metadata) -> bool {
    let stamp = |m: &Metadata| (m.len(), m.modified().ok(), m.created().ok());
    stamp(a) == stamp(b)
}

#[cfg(windows)]
fn is_same(file: &File, meta: &Metadata, before: &Checked) -> io::Result<bool> {
    Ok(handle_id(file)? == before.id && same_stamp(&before.meta, meta))
}

#[cfg(unix)]
fn link_is_not_a_file(e: io::Error) -> io::Error {
    match e.raw_os_error() {
        Some(libc::ELOOP) => not_a_file(),
        _ => e,
    }
}

#[cfg(not(unix))]
fn link_is_not_a_file(e: io::Error) -> io::Error {
    e
}

fn open_as(path: &Path, before: &Checked, follow: bool) -> io::Result<(File, u64)> {
    if !before.meta.is_file() {
        return Err(not_a_file());
    }
    let mut options = OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        let link = if follow { 0 } else { libc::O_NOFOLLOW };
        options.custom_flags(libc::O_NONBLOCK | link);
    }
    #[cfg(not(unix))]
    let _ = follow;
    let file = options.open(path).map_err(link_is_not_a_file)?;
    let meta = file.metadata()?;
    if !meta.is_file() {
        return Err(not_a_file());
    }
    if !is_same(&file, &meta, before)? {
        return Err(replaced());
    }
    Ok((file, meta.len()))
}

fn read_chunks(
    mut file: File,
    size: usize,
    done: &AtomicU64,
    stop: &dyn Fn() -> bool,
    mut each: impl FnMut(&[u8]),
) -> io::Result<bool> {
    let mut buf = vec![0u8; size];
    loop {
        if stop() {
            return Ok(false);
        }
        let n = file.read(&mut buf)?;
        if n == 0 {
            return Ok(true);
        }
        each(&buf[..n]);
        done.fetch_add(n as u64, Ordering::Relaxed);
    }
}

pub fn hash_file(
    path: &Path,
    algos: &[Algo],
    done: &AtomicU64,
    cancel: &AtomicBool,
) -> io::Result<Option<Sums>> {
    hash_file_until(path, algos, done, || cancel.load(Ordering::Relaxed))
}

pub fn hash_file_until(
    path: &Path,
    algos: &[Algo],
    done: &AtomicU64,
    stop: impl Fn() -> bool,
) -> io::Result<Option<Sums>> {
    let before = check(path, true)?;
    hash_open(open_as(path, &before, true)?, algos, done, &stop)
}

fn hash_open(
    (file, len): (File, u64),
    algos: &[Algo],
    done: &AtomicU64,
    stop: &dyn Fn() -> bool,
) -> io::Result<Option<Sums>> {
    if len > CHUNK as u64 && algos.len() > 1 {
        return hash_parallel(file, algos, done, stop);
    }
    let size = (len.min(CHUNK as u64) as usize).max(8 << 10);
    let mut states: Vec<Hasher> = algos.iter().map(|&a| Hasher::new(a)).collect();
    let finished = read_chunks(file, size, done, stop, |chunk| {
        for state in &mut states {
            state.update(chunk);
        }
    })?;
    let sums = algos
        .iter()
        .copied()
        .zip(states.into_iter().map(Hasher::finish));
    Ok(finished.then(|| sums.collect()))
}

const DEPTH: usize = 4;

type Chunk = (Arc<Vec<u8>>, usize);

fn hash_parallel(
    mut file: File,
    algos: &[Algo],
    done: &AtomicU64,
    stop: &dyn Fn() -> bool,
) -> io::Result<Option<Sums>> {
    std::thread::scope(|scope| {
        let mut lanes = Vec::new();
        let mut workers = Vec::new();
        for &algo in algos {
            let (tx, rx) = mpsc::channel::<Chunk>();
            let (ack, acks) = mpsc::channel::<()>();
            let worker = std::thread::Builder::new().spawn_scoped(scope, move || {
                let mut state = Hasher::new(algo);
                for (chunk, n) in rx {
                    state.update(&chunk[..n]);
                    drop(chunk);
                    let _ = ack.send(());
                }
                (algo, state.finish())
            })?;
            lanes.push((tx, acks));
            workers.push(worker);
        }
        let mut sent = std::collections::VecDeque::with_capacity(DEPTH);
        let finished = loop {
            if stop() {
                break false;
            }
            let mut buf = match sent.len() {
                DEPTH => {
                    for (_, acks) in &lanes {
                        let _ = acks.recv();
                    }
                    let oldest = sent.pop_front().unwrap_or_default();
                    Arc::try_unwrap(oldest).unwrap_or_default()
                }
                _ => Vec::new(),
            };
            buf.resize(CHUNK, 0);
            let n = file.read(&mut buf)?;
            if n == 0 {
                break true;
            }
            let chunk = Arc::new(buf);
            for (tx, _) in &lanes {
                let _ = tx.send((chunk.clone(), n));
            }
            sent.push_back(chunk);
            done.fetch_add(n as u64, Ordering::Relaxed);
        };
        drop(sent);
        drop(lanes);
        let sums: Option<Sums> = workers.into_iter().map(|w| w.join().ok()).collect();
        let stopped = io::Error::other("Hashing stopped unexpectedly");
        match finished {
            true => sums.map(Some).ok_or(stopped),
            false => Ok(None),
        }
    })
}

pub fn matches(sums: &[(Algo, String)], expected: &str) -> Option<&'static str> {
    let e = expected.trim().to_ascii_lowercase();
    if e.is_empty() {
        return None;
    }
    Some(
        sums.iter()
            .find(|(_, s)| *s == e)
            .map_or("", |(a, _)| a.label()),
    )
}

pub fn not_downloaded(path: &Path) -> bool {
    listing_state(path) == CloudState::Placeholder
}

#[cfg(unix)]
fn os_bytes(s: &OsStr) -> Vec<u8> {
    use std::os::unix::ffi::OsStrExt;
    s.as_bytes().to_vec()
}

#[cfg(not(unix))]
fn os_bytes(s: &OsStr) -> Vec<u8> {
    s.to_string_lossy().into_owned().into_bytes()
}

#[cfg(unix)]
fn bytes_os(b: Vec<u8>) -> OsString {
    use std::os::unix::ffi::OsStringExt;
    OsString::from_vec(b)
}

#[cfg(not(unix))]
fn bytes_os(b: Vec<u8>) -> OsString {
    String::from_utf8_lossy(&b).into_owned().into()
}

pub fn list_line(hex: &str, name: &OsStr) -> Vec<u8> {
    let name = os_bytes(name);
    let odd = name.iter().any(|b| matches!(b, b'\\' | b'\n' | b'\r'));
    let mut line = Vec::with_capacity(hex.len() + name.len() + 4);
    if odd {
        line.push(b'\\');
    }
    line.extend_from_slice(hex.as_bytes());
    line.extend_from_slice(b"  ");
    for b in name {
        match (odd, b) {
            (true, b'\\') => line.extend_from_slice(b"\\\\"),
            (true, b'\n') => line.extend_from_slice(b"\\n"),
            (true, b'\r') => line.extend_from_slice(b"\\r"),
            _ => line.push(b),
        }
    }
    line.push(b'\n');
    line
}

pub fn list_path(dir: &Path, targets: &[PathBuf], algo: Algo) -> PathBuf {
    let named = match targets {
        [one] => one.file_name(),
        _ => dir.file_name(),
    };
    let mut name = named.map_or_else(|| OsString::from("checksums"), OsStr::to_os_string);
    name.push(".");
    name.push(algo.ext());
    dir.join(name)
}

fn slash_name(rel: &Path) -> OsString {
    let mut name = OsString::new();
    for (i, part) in rel.components().enumerate() {
        if i > 0 {
            name.push("/");
        }
        name.push(part.as_os_str());
    }
    name
}

pub fn create_list(
    out: &Path,
    targets: &[PathBuf],
    algo: Algo,
    done: &AtomicU64,
    total: &AtomicU64,
    cancel: &AtomicBool,
) -> io::Result<usize> {
    let base = out.parent().unwrap_or(Path::new(""));
    let mut files = Vec::new();
    for target in targets {
        for entry in walkdir::WalkDir::new(target).sort_by_file_name() {
            let entry = entry?;
            if let (true, Ok(rel)) = (entry.file_type().is_file(), entry.path().strip_prefix(base))
            {
                total.fetch_add(entry.metadata()?.len(), Ordering::Relaxed);
                files.push((entry.path().to_path_buf(), slash_name(rel)));
            }
        }
    }
    if files.is_empty() {
        return Err(io::Error::other("There are no files to list"));
    }
    let mut text = Vec::new();
    for (path, name) in &files {
        let shown = name.to_string_lossy();
        if not_downloaded(path) {
            return Err(io::Error::other(format!("{shown} is not downloaded")));
        }
        let named = |e: io::Error| io::Error::new(e.kind(), format!("{shown}: {e}"));
        match hash_file(path, &[algo], done, cancel).map_err(named)? {
            Some(sums) => text.extend(list_line(&sums[0].1, name)),
            None => return Err(ErrorKind::Interrupted.into()),
        }
    }
    let exists = |e: io::Error| match e.kind() {
        ErrorKind::AlreadyExists => {
            let name = out.file_name().unwrap_or_default().to_string_lossy();
            io::Error::new(e.kind(), format!("{name} already exists"))
        }
        _ => e,
    };
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(out)
        .map_err(exists)?;
    let written = file.write_all(&text);
    let _ = written.is_err().then(|| std::fs::remove_file(out));
    written?;
    Ok(files.len())
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Listed {
    pub name: OsString,
    pub hex: Option<String>,
}

fn unescape(s: &[u8]) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(s.len());
    let mut bytes = s.iter();
    while let Some(&b) = bytes.next() {
        out.push(match b {
            b'\\' => match bytes.next()? {
                b'\\' => b'\\',
                b'n' => b'\n',
                b'r' => b'\r',
                _ => return None,
            },
            b => b,
        });
    }
    Some(out)
}

fn parse_line(line: &[u8]) -> Listed {
    let (escaped, rest) = match line.strip_prefix(b"\\") {
        Some(rest) => (true, rest),
        None => (false, line),
    };
    let parsed = rest.iter().position(|&b| b == b' ').and_then(|at| {
        let (hex, name) = (&rest[..at], &rest[at + 1..]);
        let name = name
            .strip_prefix(b" ")
            .or_else(|| name.strip_prefix(b"*"))?;
        let name = if escaped {
            unescape(name)?
        } else {
            name.to_vec()
        };
        let valid = !hex.is_empty() && hex.iter().all(u8::is_ascii_hexdigit);
        (valid && !name.is_empty()).then(|| Listed {
            name: bytes_os(name),
            hex: Some(String::from_utf8_lossy(hex).to_ascii_lowercase()),
        })
    });
    parsed.unwrap_or_else(|| Listed {
        name: bytes_os(line.to_vec()),
        hex: None,
    })
}

pub fn parse_list(file_name: &str, text: &[u8]) -> (Vec<Algo>, Vec<Listed>) {
    let lines: Vec<Listed> = text
        .split(|&b| b == b'\n')
        .map(|l| l.strip_suffix(b"\r").unwrap_or(l))
        .filter(|l| !l.trim_ascii().is_empty())
        .map(parse_line)
        .collect();
    let algos = match Algo::from_name(file_name) {
        Some(algo) => vec![algo],
        None => {
            let len = lines
                .iter()
                .find_map(|l| l.hex.as_ref())
                .map_or(0, String::len);
            Algo::ALL
                .into_iter()
                .filter(|a| a.hex_len() == len)
                .collect()
        }
    };
    (algos, lines)
}

pub const LIST_CAP: u64 = 64 << 20;

pub fn read_list(path: &Path) -> io::Result<(Vec<Algo>, Vec<Listed>)> {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let mut text = Vec::new();
    open_as(path, &check(path, true)?, true)?
        .0
        .take(LIST_CAP + 1)
        .read_to_end(&mut text)?;
    if text.len() as u64 > LIST_CAP {
        return Err(io::Error::new(
            ErrorKind::InvalidData,
            format!("{name} is too large for a checksum list"),
        ));
    }
    match parse_list(&name, &text) {
        (algos, _) if algos.is_empty() => Err(io::Error::new(
            ErrorKind::InvalidData,
            format!("{name} lists no checksums"),
        )),
        read => Ok(read),
    }
}

fn inside(base: &Path, name: &OsStr) -> Option<PathBuf> {
    let rel = Path::new(name);
    rel.components()
        .all(|c| matches!(c, Component::Normal(_) | Component::CurDir))
        .then(|| base.join(rel))
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Status {
    Ok,
    Failed,
    Missing,
    Unreadable(String),
    Invalid,
}

fn status_of(e: io::Error) -> Status {
    match e.kind() {
        ErrorKind::NotFound => Status::Missing,
        _ => Status::Unreadable(e.to_string()),
    }
}

struct Target {
    path: PathBuf,
    seen: Checked,
}

fn no_links(base: &Path, path: &Path) -> Result<PathBuf, Status> {
    let mut at = base.to_path_buf();
    for part in path.strip_prefix(base).unwrap_or(path).components() {
        at.push(part);
        if at.symlink_metadata().map_err(status_of)?.is_symlink() {
            return Err(Status::Invalid);
        }
    }
    Ok(at)
}

fn locate(
    root: Option<&Path>,
    base: &Path,
    listed: &Listed,
    hex_len: usize,
    canon: fn(&Path) -> io::Result<PathBuf>,
) -> Result<Target, Status> {
    let (Some(hex), Some(path)) = (&listed.hex, inside(base, &listed.name)) else {
        return Err(Status::Invalid);
    };
    if hex.len() != hex_len {
        return Err(Status::Invalid);
    }
    if not_downloaded(&path) {
        return Err(Status::Unreadable("Not downloaded".to_string()));
    }
    let real = match (root, canon(&path)) {
        (_, Err(e)) if e.kind() == ErrorKind::NotFound => return Err(Status::Missing),
        (Some(root), Ok(real)) if real.starts_with(root) => real,
        (Some(_), Ok(_)) => return Err(Status::Invalid),
        _ => no_links(base, &path)?,
    };
    let seen = check(&real, false).map_err(status_of)?;
    Ok(Target { path: real, seen })
}

pub fn check_list(
    base: &Path,
    algos: &[Algo],
    lines: &[Listed],
    done: &AtomicU64,
    total: &AtomicU64,
    cancel: &AtomicBool,
    mut each: impl FnMut(Algo, Status),
) {
    let Some(first) = algos.first() else {
        return;
    };
    let root = base.canonicalize().ok();
    let found: Vec<Result<Target, Status>> = lines
        .iter()
        .map(|l| {
            locate(
                root.as_deref(),
                base,
                l,
                first.hex_len(),
                Path::canonicalize,
            )
        })
        .collect();
    total.fetch_add(
        found
            .iter()
            .flatten()
            .filter(|t| t.seen.meta.is_file())
            .map(|t| t.seen.meta.len())
            .sum(),
        Ordering::Relaxed,
    );
    let mut algos = algos;
    for (line, found) in lines.iter().zip(found) {
        let read = |t: Target| {
            let opened = open_as(&t.path, &t.seen, false)?;
            hash_open(opened, algos, done, &|| cancel.load(Ordering::Relaxed))
        };
        let status = match found.map(read) {
            Err(status) => status,
            Ok(Ok(None)) => return,
            Ok(Err(e)) => Status::Unreadable(e.to_string()),
            Ok(Ok(Some(sums))) => {
                match sums.iter().position(|(_, s)| Some(s) == line.hex.as_ref()) {
                    Some(hit) => {
                        algos = &algos[hit..=hit];
                        Status::Ok
                    }
                    None => Status::Failed,
                }
            }
        };
        each(algos[0], status);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sums_of(data: &[u8]) -> Sums {
        let tmp = tempfile::tempdir().unwrap();
        let p = tmp.path().join("f");
        std::fs::write(&p, data).unwrap();
        hash_file(&p, &Algo::ALL, &AtomicU64::new(0), &AtomicBool::new(false))
            .unwrap()
            .unwrap()
    }

    fn sum(sums: &Sums, algo: Algo) -> &str {
        &sums.iter().find(|(a, _)| *a == algo).unwrap().1
    }

    #[test]
    fn hashing_stops_when_its_check_says_so() {
        let tmp = tempfile::tempdir().unwrap();
        let p = tmp.path().join("a.bin");
        std::fs::write(&p, b"data").unwrap();
        let done = AtomicU64::new(0);
        assert!(hash_file_until(&p, &[Algo::Blake3], &done, || true)
            .unwrap()
            .is_none());
        let sums = hash_file_until(&p, &[Algo::Blake3], &done, || false)
            .unwrap()
            .unwrap();
        assert_eq!(sums[0].1, blake3::hash(b"data").to_hex().as_str());
    }

    #[test]
    fn hashes_known_text() {
        let tmp = tempfile::tempdir().unwrap();
        let p = tmp.path().join("abc");
        std::fs::write(&p, "abc").unwrap();
        let done = AtomicU64::new(0);
        let s = hash_file(&p, &Algo::ALL, &done, &AtomicBool::new(false))
            .unwrap()
            .unwrap();
        assert_eq!(
            sum(&s, Algo::Sha256),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        assert!(sum(&s, Algo::Sha512).starts_with("ddaf35a193617aba"));
        assert_eq!(done.load(Ordering::Relaxed), 3);
        assert_eq!(
            matches(
                &s,
                " BA7816BF8F01CFEA414140DE5DAE2223B00361A396177A9CB410FF61F20015AD "
            ),
            Some("SHA-256")
        );
        assert_eq!(matches(&s, "nope"), Some(""));
        assert_eq!(matches(&s, ""), None);
        assert!(hash_file(&p, &Algo::ALL, &done, &AtomicBool::new(true))
            .unwrap()
            .is_none());
    }

    #[test]
    fn every_algorithm_matches_its_published_vectors() {
        let abc = sums_of(b"abc");
        assert_eq!(sum(&abc, Algo::Md5), "900150983cd24fb0d6963f7d28e17f72");
        assert_eq!(
            sum(&abc, Algo::Sha1),
            "a9993e364706816aba3e25717850c26c9cd0d89d"
        );
        assert_eq!(
            sum(&abc, Algo::Sha512),
            "ddaf35a193617abacc417349ae20413112e6fa4e89a97ea20a9eeee64b55d39a\
             2192992a274fc1a836ba3c23a3feebbd454d4423643ce80e2a9ac94fa54ca49f"
        );
        assert_eq!(
            sum(&abc, Algo::Blake3),
            "6437b3ac38465133ffb63b75273a8db548c558465d79db03fd359c6cd5bd9d85"
        );
        let empty = sums_of(b"");
        assert_eq!(sum(&empty, Algo::Md5), "d41d8cd98f00b204e9800998ecf8427e");
        assert_eq!(
            sum(&empty, Algo::Sha1),
            "da39a3ee5e6b4b0d3255bfef95601890afd80709"
        );
        assert_eq!(
            sum(&empty, Algo::Sha256),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
        assert_eq!(
            sum(&empty, Algo::Blake3),
            "af1349b9f5f9a1a6a0404dea36dcc9499bcb25c9adc112b7cc9a93cae41f3262"
        );
        assert_eq!(
            matches(&abc, "900150983CD24FB0D6963F7D28E17F72"),
            Some("MD5")
        );
        assert_eq!(
            matches(
                &abc,
                "6437b3ac38465133ffb63b75273a8db548c558465d79db03fd359c6cd5bd9d85"
            ),
            Some("BLAKE3")
        );
    }

    #[test]
    fn a_long_file_is_hashed_in_pieces_like_a_short_one() {
        let data: Vec<u8> = (0..(3 << 20) + 17).map(|i| (i % 251) as u8).collect();
        let s = sums_of(&data);
        assert_eq!(sum(&s, Algo::Sha256), hex::encode(Sha256::digest(&data)));
        assert_eq!(sum(&s, Algo::Md5), hex::encode(Md5::digest(&data)));
        assert_eq!(sum(&s, Algo::Blake3), blake3::hash(&data).to_hex().as_str());
        let tmp = tempfile::tempdir().unwrap();
        let p = tmp.path().join("long");
        std::fs::write(&p, &data).unwrap();
        let done = AtomicU64::new(0);
        let one = hash_file(&p, &[Algo::Sha1], &done, &AtomicBool::new(false));
        assert_eq!(
            one.unwrap().unwrap(),
            [(Algo::Sha1, sum(&s, Algo::Sha1).into())]
        );
        assert_eq!(done.load(Ordering::Relaxed), data.len() as u64);
        let stopped = hash_file(&p, &Algo::ALL, &done, &AtomicBool::new(true));
        assert_eq!(stopped.unwrap(), None);
    }

    #[cfg(unix)]
    #[test]
    fn a_pipe_or_folder_fails_at_once_instead_of_blocking() {
        let tmp = tempfile::tempdir().unwrap();
        let pipe = tmp.path().join("pipe.sha256");
        let fifo = std::ffi::CString::new(pipe.to_str().unwrap()).unwrap();
        assert_eq!(unsafe { libc::mkfifo(fifo.as_ptr(), 0o644) }, 0);
        let (done, go) = (AtomicU64::new(0), AtomicBool::new(false));
        for path in [&pipe, &tmp.path().to_path_buf()] {
            let err = hash_file(path, &[Algo::Sha256], &done, &go).unwrap_err();
            assert_eq!(err.kind(), ErrorKind::InvalidInput);
            assert_eq!(err.to_string(), "Not a file");
        }
        assert_eq!(read_list(&pipe).unwrap_err().to_string(), "Not a file");
    }

    #[cfg(unix)]
    #[test]
    fn a_file_swapped_after_the_check_is_not_hashed() {
        let tmp = tempfile::tempdir().unwrap();
        let p = tmp.path().join("f");
        std::fs::write(&p, "abc").unwrap();
        std::fs::write(tmp.path().join("other"), "abd").unwrap();
        let before = check(&p, false).unwrap();
        let swap = |to: &dyn Fn(&Path)| {
            std::fs::remove_file(&p).unwrap();
            to(&p);
            open_as(&p, &before, false)
                .map(|_| ())
                .unwrap_err()
                .to_string()
        };
        let fifo = |p: &Path| {
            let name = std::ffi::CString::new(p.to_str().unwrap()).unwrap();
            assert_eq!(unsafe { libc::mkfifo(name.as_ptr(), 0o644) }, 0);
        };
        let link = |p: &Path| std::os::unix::fs::symlink(tmp.path().join("other"), p).unwrap();
        std::fs::write(tmp.path().join("spare"), "abd").unwrap();
        let copy = |p: &Path| std::fs::rename(tmp.path().join("spare"), p).unwrap();
        assert_eq!(swap(&fifo), "Not a file");
        assert_eq!(swap(&link), "Not a file");
        assert_eq!(swap(&copy), "Replaced during the check");
        std::fs::remove_file(&p).unwrap();
        std::fs::write(&p, "abc").unwrap();
        let before = check(&p, false).unwrap();
        assert_eq!(open_as(&p, &before, false).unwrap().1, 3);
        let dir = check(tmp.path(), true).unwrap();
        let err = open_as(tmp.path(), &dir, true).map(|_| ()).unwrap_err();
        assert_eq!(err.to_string(), "Not a file");
    }

    #[cfg(windows)]
    #[test]
    fn a_same_size_file_with_the_same_times_swapped_in_is_not_hashed() {
        use std::os::windows::fs::FileTimesExt;
        let tmp = tempfile::tempdir().unwrap();
        let p = tmp.path().join("f");
        let spare = tmp.path().join("spare");
        std::fs::write(&p, "abc").unwrap();
        std::fs::write(&spare, "abd").unwrap();
        let old = p.metadata().unwrap();
        let times = std::fs::FileTimes::new()
            .set_modified(old.modified().unwrap())
            .set_accessed(old.accessed().unwrap())
            .set_created(old.created().unwrap());
        let file = OpenOptions::new().write(true).open(&spare).unwrap();
        file.set_times(times).unwrap();
        drop(file);
        let before = check(&p, false).unwrap();
        std::fs::rename(&spare, &p).unwrap();
        let new = p.metadata().unwrap();
        let stamp = |m: &Metadata| (m.len(), m.modified().unwrap(), m.created().unwrap());
        assert_eq!(stamp(&new), stamp(&old));
        let err = open_as(&p, &before, false).map(|_| ()).unwrap_err();
        assert_eq!(err.to_string(), "Replaced during the check");
        let again = check(&p, false).unwrap();
        assert_eq!(open_as(&p, &again, false).unwrap().1, 3);
        let dir = check(tmp.path(), true).unwrap();
        let err = open_as(tmp.path(), &dir, true).map(|_| ()).unwrap_err();
        assert_eq!(err.to_string(), "Not a file");
    }

    #[test]
    fn names_and_lists_are_told_apart() {
        assert_eq!(Algo::from_name("a.SHA256"), Some(Algo::Sha256));
        assert_eq!(Algo::from_name("SHA512SUMS"), Some(Algo::Sha512));
        assert_eq!(Algo::from_name("x.b3"), Some(Algo::Blake3));
        assert_eq!(Algo::from_name("MD5SUMS"), Some(Algo::Md5));
        assert_eq!(Algo::from_name("notes.txt"), None);
        for (name, algo) in [
            ("SHA256SUMS.txt", Algo::Sha256),
            ("release.sha256sum", Algo::Sha256),
            ("disk.img.sha512.txt", Algo::Sha512),
            ("BLAKE3SUMS", Algo::Blake3),
            ("tree.blake3", Algo::Blake3),
            ("b3sums.txt", Algo::Blake3),
            ("old.md5sum", Algo::Md5),
            ("SHA1SUM", Algo::Sha1),
        ] {
            assert_eq!(Algo::from_name(name), Some(algo), "{name}");
        }
        for not_a_list in ["sha256.txt", "md5", "x.sha256s", "a.b3.zip"] {
            assert_eq!(Algo::from_name(not_a_list), None, "{not_a_list}");
        }
        assert!(is_list("photos.sha1"));
        assert!(is_list("CHECKSUMS"));
        assert!(is_list("checksums.txt"));
        assert!(is_list("B3SUMS") && is_list("md5sums"));
        for not_a_list in [
            "notes.txt",
            "possums.jpg",
            "checksums.zip",
            "Sums.xlsx",
            "SUMS",
        ] {
            assert!(!is_list(not_a_list), "{not_a_list}");
        }
        assert!(Algo::Md5.not_secure() && Algo::Sha1.not_secure());
        assert!(!Algo::Sha256.not_secure() && !Algo::Blake3.not_secure());
    }

    #[test]
    fn the_list_is_named_after_the_one_target_or_the_folder() {
        let dir = Path::new("/x/photos");
        assert_eq!(
            list_path(dir, &[dir.join("a.jpg")], Algo::Sha256),
            dir.join("a.jpg.sha256")
        );
        assert_eq!(
            list_path(dir, &[dir.join("a"), dir.join("b")], Algo::Blake3),
            dir.join("photos.b3")
        );
        assert_eq!(
            list_path(Path::new("/"), &[], Algo::Md5),
            Path::new("/").join("checksums.md5")
        );
    }

    fn create(dir: &Path, targets: &[PathBuf], algo: Algo) -> io::Result<usize> {
        let out = list_path(dir, targets, algo);
        create_list(
            &out,
            targets,
            algo,
            &AtomicU64::new(0),
            &AtomicU64::new(0),
            &AtomicBool::new(false),
        )
    }

    fn verify_with(list: &Path) -> (Vec<Algo>, Vec<(String, Option<Status>)>) {
        let (algos, lines) = read_list(list).unwrap();
        let mut got = Vec::new();
        check_list(
            list.parent().unwrap(),
            &algos,
            &lines,
            &AtomicU64::new(0),
            &AtomicU64::new(0),
            &AtomicBool::new(false),
            |a, s| got.push((a, s)),
        );
        let used = got.iter().map(|(a, _)| *a).collect();
        let names = lines.iter().map(|l| l.name.to_string_lossy().into_owned());
        (
            used,
            names.zip(got.into_iter().map(|(_, s)| Some(s))).collect(),
        )
    }

    fn check_one(base: &Path, listed: &Listed, stop: bool) -> Option<Status> {
        let mut got = None;
        let (done, total) = (AtomicU64::new(0), AtomicU64::new(0));
        let cancel = AtomicBool::new(stop);
        let lines = std::slice::from_ref(listed);
        check_list(
            base,
            &[Algo::Sha256],
            lines,
            &done,
            &total,
            &cancel,
            |_, s| got = Some(s),
        );
        got
    }

    fn verify(list: &Path) -> Vec<(String, Option<Status>)> {
        verify_with(list).1
    }

    #[test]
    fn a_created_list_uses_the_gnu_format_and_checks_out() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("photos");
        std::fs::create_dir_all(dir.join("trip/day 1")).unwrap();
        std::fs::write(dir.join("abc.txt"), "abc").unwrap();
        std::fs::write(dir.join("trip/day 1/b.txt"), "").unwrap();
        std::fs::write(dir.join("trip/a.txt"), "abc").unwrap();
        let targets = [dir.join("abc.txt"), dir.join("trip")];
        assert_eq!(create(&dir, &targets, Algo::Sha256).unwrap(), 3);
        let text = std::fs::read_to_string(dir.join("photos.sha256")).unwrap();
        assert_eq!(
            text,
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad  abc.txt\n\
             ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad  trip/a.txt\n\
             e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855  trip/day 1/b.txt\n"
        );
        let all_ok = verify(&dir.join("photos.sha256"))
            .iter()
            .all(|(_, s)| *s == Some(Status::Ok));
        assert!(all_ok);
        let again = create(&dir, &targets, Algo::Sha256).unwrap_err();
        assert_eq!(again.kind(), ErrorKind::AlreadyExists);
        assert_eq!(again.to_string(), "photos.sha256 already exists");
    }

    #[test]
    fn every_algorithm_round_trips() {
        let tmp = tempfile::tempdir().unwrap();
        std::fs::write(tmp.path().join("abc"), "abc").unwrap();
        for algo in Algo::ALL {
            let targets = [tmp.path().join("abc")];
            assert_eq!(create(tmp.path(), &targets, algo).unwrap(), 1);
            let list = tmp.path().join(format!("abc.{}", algo.ext()));
            assert_eq!(
                verify(&list),
                vec![("abc".to_string(), Some(Status::Ok))],
                "{algo:?}"
            );
            std::fs::remove_file(list).unwrap();
        }
    }

    #[test]
    fn odd_names_are_escaped_like_coreutils() {
        assert_eq!(
            list_line("ab", OsStr::new("a\\b\nc\rd")),
            b"\\ab  a\\\\b\\nc\\rd\n"
        );
        assert_eq!(
            parse_line(b"\\ab  a\\\\b\\nc\\rd"),
            Listed {
                name: "a\\b\nc\rd".into(),
                hex: Some("ab".into())
            }
        );
        assert_eq!(parse_line(b"\\ab  bad\\q").hex, None);
        assert_eq!(parse_line(b"\\ab  bad\\").hex, None);
        assert_eq!(
            parse_line(b"AB *bin.dat"),
            Listed {
                name: "bin.dat".into(),
                hex: Some("ab".into())
            }
        );
        for bad in ["nohash", "ab", "zz  name", " name", "ab -name", "ab  "] {
            assert_eq!(parse_line(bad.as_bytes()).hex, None, "{bad}");
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_name_with_a_newline_round_trips() {
        let tmp = tempfile::tempdir().unwrap();
        std::fs::write(tmp.path().join("two\nlines\\x"), "abc").unwrap();
        let targets = [tmp.path().join("two\nlines\\x")];
        assert_eq!(create(tmp.path(), &targets, Algo::Md5).unwrap(), 1);
        let list = tmp.path().join("two\nlines\\x.md5");
        assert_eq!(
            std::fs::read_to_string(&list).unwrap(),
            "\\900150983cd24fb0d6963f7d28e17f72  two\\nlines\\\\x\n"
        );
        assert_eq!(
            verify(&list),
            vec![("two\nlines\\x".to_string(), Some(Status::Ok))]
        );
    }

    #[cfg(unix)]
    #[test]
    fn a_name_that_is_not_utf8_keeps_its_bytes() {
        use std::os::unix::ffi::OsStrExt;
        let name = OsStr::from_bytes(b"caf\xe9\\.txt");
        let line = list_line(ABC_SHA256, name);
        assert_eq!(
            line,
            [b"\\", ABC_SHA256.as_bytes(), b"  caf\xe9\\\\.txt\n"].concat()
        );
        let listed = parse_line(&line[..line.len() - 1]);
        assert_eq!(listed.name, name);
        let rel = Path::new(OsStr::from_bytes(b"d\xff/caf\xe9"));
        assert_eq!(slash_name(rel).as_bytes(), b"d\xff/caf\xe9");
        #[cfg(target_os = "linux")]
        {
            let tmp = tempfile::tempdir().unwrap();
            let file = tmp.path().join(OsStr::from_bytes(b"caf\xe9"));
            std::fs::write(&file, "abc").unwrap();
            assert_eq!(
                create(tmp.path(), std::slice::from_ref(&file), Algo::Sha256).unwrap(),
                1
            );
            let list = tmp.path().join(OsStr::from_bytes(b"caf\xe9.sha256"));
            assert_eq!(
                std::fs::read(&list).unwrap(),
                [ABC_SHA256.as_bytes(), b"  caf\xe9\n"].concat()
            );
            assert_eq!(verify(&list)[0].1, Some(Status::Ok));
        }
    }

    #[test]
    fn the_algorithm_comes_from_the_name_or_the_hash_length() {
        let md5 = "900150983cd24fb0d6963f7d28e17f72  a\n";
        let md5 = md5.as_bytes();
        assert_eq!(parse_list("CHECKSUMS", md5).0, [Algo::Md5]);
        assert_eq!(parse_list("x.sha1", md5).0, [Algo::Sha1]);
        let sha256 = format!("junk\n\n{}  a\r\n", "0".repeat(64));
        let (algos, lines) = parse_list("CHECKSUMS", sha256.as_bytes());
        assert_eq!(algos, [Algo::Sha256, Algo::Blake3]);
        assert_eq!(lines.len(), 2);
        assert_eq!(lines[1].name, "a");
        assert!(parse_list("CHECKSUMS", b"abc  a\n").0.is_empty());
        assert!(parse_list("CHECKSUMS", b"").0.is_empty());
        let tmp = tempfile::tempdir().unwrap();
        std::fs::write(tmp.path().join("CHECKSUMS"), "junk\n").unwrap();
        let err = read_list(&tmp.path().join("CHECKSUMS")).unwrap_err();
        assert_eq!(err.to_string(), "CHECKSUMS lists no checksums");
    }

    #[test]
    fn verifying_reports_failed_missing_unreadable_and_invalid() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("set");
        std::fs::create_dir_all(dir.join("folder")).unwrap();
        std::fs::write(dir.join("good"), "abc").unwrap();
        std::fs::write(dir.join("bad"), "abd").unwrap();
        std::fs::write(tmp.path().join("outside"), "abc").unwrap();
        let abc = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
        let outside = tmp.path().join("outside");
        let text = format!(
            "{abc}  good\n{abc}  bad\n{abc}  gone\n{abc}  folder\n{abc}  ../outside\n\
             {abc}  {}\n{abc}  sub/../../outside\nab  good\nnot a line\n",
            outside.display()
        );
        std::fs::write(dir.join("SHA256SUMS"), text).unwrap();
        let got: Vec<Option<Status>> = verify(&dir.join("SHA256SUMS"))
            .into_iter()
            .map(|(_, s)| s)
            .collect();
        assert_eq!(
            got[..3],
            [
                Some(Status::Ok),
                Some(Status::Failed),
                Some(Status::Missing)
            ]
        );
        assert_eq!(got[3], Some(Status::Unreadable("Not a file".into())));
        assert!(
            got[4..].iter().all(|s| *s == Some(Status::Invalid)),
            "{got:?}"
        );
        let good = parse_line(format!("{abc}  good").as_bytes());
        assert_eq!(check_one(&dir, &good, true), None);
    }

    #[test]
    fn a_placeholder_is_neither_listed_nor_read() {
        let tmp = tempfile::tempdir().unwrap();
        let p = tmp.path().join("cloud.bin");
        std::fs::write(&p, "abc").unwrap();
        crate::cloud::simulate(&p, Some(CloudState::Placeholder));
        let err = create(tmp.path(), std::slice::from_ref(&p), Algo::Sha256).unwrap_err();
        let listed = parse_line(format!("{}  cloud.bin", "0".repeat(64)).as_bytes());
        let status = check_one(tmp.path(), &listed, false);
        crate::cloud::simulate(&p, None);
        assert_eq!(err.to_string(), "cloud.bin is not downloaded");
        assert_eq!(status, Some(Status::Unreadable("Not downloaded".into())));
        assert!(!tmp.path().join("cloud.bin.sha256").exists());
    }

    #[test]
    fn creating_stops_on_cancel_empty_folders_and_missing_targets() {
        let tmp = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(tmp.path().join("empty")).unwrap();
        std::fs::write(tmp.path().join("a"), "abc").unwrap();
        let none = create(tmp.path(), &[tmp.path().join("empty")], Algo::Sha256);
        assert_eq!(none.unwrap_err().to_string(), "There are no files to list");
        let gone = create(tmp.path(), &[tmp.path().join("gone")], Algo::Sha256);
        assert_eq!(gone.unwrap_err().kind(), ErrorKind::NotFound);
        let out = tmp.path().join("a.sha256");
        let total = AtomicU64::new(0);
        let cancelled = create_list(
            &out,
            &[tmp.path().join("a")],
            Algo::Sha256,
            &AtomicU64::new(0),
            &total,
            &AtomicBool::new(true),
        );
        assert_eq!(cancelled.unwrap_err().kind(), ErrorKind::Interrupted);
        assert_eq!(total.load(Ordering::Relaxed), 3);
        assert!(!out.exists());
    }

    #[cfg(unix)]
    #[test]
    fn an_unreadable_file_is_named_in_the_error() {
        use std::os::unix::fs::PermissionsExt;
        let tmp = tempfile::tempdir().unwrap();
        let p = tmp.path().join("locked");
        std::fs::write(&p, "abc").unwrap();
        std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o000)).unwrap();
        let err = create(tmp.path(), std::slice::from_ref(&p), Algo::Sha256).unwrap_err();
        assert_eq!(err.kind(), ErrorKind::PermissionDenied);
        assert!(err.to_string().starts_with("locked: "), "{err}");
        std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o644)).unwrap();
        let shut = tmp.path().join("shut");
        std::fs::create_dir(&shut).unwrap();
        std::fs::write(shut.join("a"), "abc").unwrap();
        std::fs::set_permissions(&shut, std::fs::Permissions::from_mode(0o555)).unwrap();
        let err = create(&shut, &[shut.join("a")], Algo::Sha256).unwrap_err();
        std::fs::set_permissions(&shut, std::fs::Permissions::from_mode(0o755)).unwrap();
        assert_eq!(err.kind(), ErrorKind::PermissionDenied);
    }

    fn write_list(dir: &Path, name: &str, lines: &[(&str, &str)]) -> PathBuf {
        let text: Vec<u8> = lines
            .iter()
            .flat_map(|(h, n)| list_line(h, OsStr::new(n)))
            .collect();
        std::fs::write(dir.join(name), text).unwrap();
        dir.join(name)
    }

    const ABC_SHA256: &str = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
    const ABC_B3: &str = "6437b3ac38465133ffb63b75273a8db548c558465d79db03fd359c6cd5bd9d85";

    #[test]
    fn a_neutral_list_of_blake3_sums_is_checked_with_blake3() {
        let tmp = tempfile::tempdir().unwrap();
        std::fs::write(tmp.path().join("a"), "abc").unwrap();
        std::fs::write(tmp.path().join("b"), "abd").unwrap();
        let list = write_list(
            tmp.path(),
            "CHECKSUMS",
            &[(ABC_B3, "gone"), (ABC_B3, "a"), (ABC_B3, "b")],
        );
        let (used, got) = verify_with(&list);
        assert_eq!(used, [Algo::Sha256, Algo::Blake3, Algo::Blake3]);
        let got: Vec<_> = got.into_iter().map(|(_, s)| s.unwrap()).collect();
        assert_eq!(got, [Status::Missing, Status::Ok, Status::Failed]);
    }

    #[test]
    fn a_changed_first_file_does_not_settle_which_algorithm_a_list_uses() {
        let tmp = tempfile::tempdir().unwrap();
        std::fs::write(tmp.path().join("a"), "abd").unwrap();
        std::fs::write(tmp.path().join("b"), "abc").unwrap();
        let list = write_list(
            tmp.path(),
            "checksums.txt",
            &[(ABC_SHA256, "a"), (ABC_B3, "b")],
        );
        let (used, got) = verify_with(&list);
        assert_eq!(used, [Algo::Sha256, Algo::Blake3]);
        let got: Vec<_> = got.into_iter().map(|(_, s)| s.unwrap()).collect();
        assert_eq!(got, [Status::Failed, Status::Ok]);
    }

    #[test]
    fn checking_a_list_stops_on_cancel_and_needs_an_algorithm() {
        let tmp = tempfile::tempdir().unwrap();
        std::fs::write(tmp.path().join("a"), "abc").unwrap();
        let lines = [parse_line(format!("{ABC_SHA256}  a").as_bytes())];
        let mut seen = 0;
        let mut count = |_, _| seen += 1;
        let (done, total) = (AtomicU64::new(0), AtomicU64::new(0));
        let (go, stop) = (AtomicBool::new(false), AtomicBool::new(true));
        let sha = [Algo::Sha256];
        check_list(tmp.path(), &sha, &lines, &done, &total, &go, &mut count);
        check_list(tmp.path(), &sha, &lines, &done, &total, &stop, &mut count);
        check_list(tmp.path(), &[], &lines, &done, &total, &go, &mut count);
        assert_eq!(seen, 1);
        assert_eq!(done.load(Ordering::Relaxed), 3);
        assert_eq!(total.load(Ordering::Relaxed), 6);
    }

    #[test]
    fn progress_counts_each_listed_file_once() {
        let tmp = tempfile::tempdir().unwrap();
        std::fs::write(tmp.path().join("a"), "abd").unwrap();
        std::fs::write(tmp.path().join("b"), "abc").unwrap();
        std::fs::write(tmp.path().join("c"), "abcd").unwrap();
        std::fs::create_dir(tmp.path().join("folder")).unwrap();
        let list = write_list(
            tmp.path(),
            "CHECKSUMS",
            &[
                (ABC_B3, "a"),
                (ABC_B3, "b"),
                (ABC_B3, "gone"),
                (ABC_B3, "folder"),
            ],
        );
        let (algos, lines) = read_list(&list).unwrap();
        assert_eq!(algos, [Algo::Sha256, Algo::Blake3]);
        let (done, total) = (AtomicU64::new(0), AtomicU64::new(0));
        let mut got = Vec::new();
        let go = AtomicBool::new(false);
        check_list(tmp.path(), &algos, &lines, &done, &total, &go, |a, s| {
            got.push((a, s))
        });
        assert_eq!(done.load(Ordering::Relaxed), 6);
        assert_eq!(total.load(Ordering::Relaxed), 6);
        assert_eq!(
            got[..2],
            [(Algo::Sha256, Status::Failed), (Algo::Blake3, Status::Ok)]
        );
    }

    fn fails(_: &Path) -> io::Result<PathBuf> {
        Err(io::Error::from(ErrorKind::Unsupported))
    }

    #[test]
    fn a_path_that_cannot_be_resolved_is_checked_for_links_instead() {
        let tmp = tempfile::tempdir().unwrap();
        let base = tmp.path();
        std::fs::create_dir(base.join("sub")).unwrap();
        std::fs::write(base.join("sub/a"), "abc").unwrap();
        let line = |name: &str| parse_line(format!("{ABC_SHA256}  {name}").as_bytes());
        let found = locate(None, base, &line("sub/a"), 64, fails).unwrap();
        assert_eq!(found.path, base.join("sub/a"));
        assert_eq!(found.seen.meta.len(), 3);
        let missing = locate(Some(base), base, &line("sub/b"), 64, fails);
        assert_eq!(missing.err(), Some(Status::Missing));
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(base.join("sub"), base.join("link")).unwrap();
            let linked = locate(None, base, &line("link/a"), 64, fails);
            assert_eq!(linked.err(), Some(Status::Invalid));
        }
    }

    #[test]
    fn a_huge_list_is_not_read() {
        let tmp = tempfile::tempdir().unwrap();
        let p = tmp.path().join("big.sha256");
        File::create(&p).unwrap().set_len(LIST_CAP + 1).unwrap();
        let err = read_list(&p).unwrap_err();
        assert_eq!(
            err.to_string(),
            "big.sha256 is too large for a checksum list"
        );
    }

    #[cfg(unix)]
    #[test]
    fn links_that_leave_the_folder_are_invalid() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("set");
        std::fs::create_dir(&dir).unwrap();
        std::fs::write(dir.join("a"), "abc").unwrap();
        std::fs::write(tmp.path().join("outside"), "abc").unwrap();
        std::os::unix::fs::symlink(tmp.path().join("outside"), dir.join("out")).unwrap();
        std::os::unix::fs::symlink("/dev/zero", dir.join("zero")).unwrap();
        std::os::unix::fs::symlink("a", dir.join("in")).unwrap();
        let list = write_list(
            &dir,
            "SHA256SUMS",
            &[
                (ABC_SHA256, "out"),
                (ABC_SHA256, "zero"),
                (ABC_SHA256, "in"),
            ],
        );
        let got: Vec<_> = verify(&list).into_iter().map(|(_, s)| s.unwrap()).collect();
        assert_eq!(got, [Status::Invalid, Status::Invalid, Status::Ok]);
    }

    #[cfg(unix)]
    #[test]
    fn a_fifo_and_locked_entries_are_unreadable_without_waiting() {
        use std::os::unix::fs::PermissionsExt;
        let tmp = tempfile::tempdir().unwrap();
        let fifo = std::ffi::CString::new(tmp.path().join("pipe").to_str().unwrap()).unwrap();
        assert_eq!(unsafe { libc::mkfifo(fifo.as_ptr(), 0o644) }, 0);
        std::fs::create_dir(tmp.path().join("shut")).unwrap();
        std::fs::write(tmp.path().join("shut/a"), "abc").unwrap();
        std::fs::write(tmp.path().join("locked"), "abc").unwrap();
        let mode = |p: &str, m: u32| {
            let perms = std::fs::Permissions::from_mode(m);
            std::fs::set_permissions(tmp.path().join(p), perms).unwrap();
        };
        mode("shut", 0o000);
        mode("locked", 0o000);
        let list = write_list(
            tmp.path(),
            "SHA256SUMS",
            &[
                (ABC_SHA256, "pipe"),
                (ABC_SHA256, "shut/a"),
                (ABC_SHA256, "locked"),
            ],
        );
        let got: Vec<_> = verify(&list).into_iter().map(|(_, s)| s.unwrap()).collect();
        mode("shut", 0o755);
        assert_eq!(got[0], Status::Unreadable("Not a file".into()));
        assert!(
            matches!(&got[1], Status::Unreadable(e) if e.contains("ermission")),
            "{got:?}"
        );
        assert!(
            matches!(&got[2], Status::Unreadable(e) if e.contains("ermission")),
            "{got:?}"
        );
    }
}
