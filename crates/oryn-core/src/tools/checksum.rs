use std::fs::{File, OpenOptions};
use std::io::{self, ErrorKind, Read, Write};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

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

    fn from_name(name: &str) -> Option<Algo> {
        let name = name.to_ascii_lowercase();
        Algo::ALL.into_iter().find(|a| {
            name.ends_with(&format!(".{}", a.ext())) || name == format!("{}sums", a.ext())
        })
    }
}

pub fn is_list(name: &str) -> bool {
    let stem = Path::new(name)
        .file_stem()
        .map(|s| s.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default();
    Algo::from_name(name).is_some() || stem.ends_with("sums")
}

enum State {
    Sha256(Sha256),
    Sha512(Sha512),
    Blake3(Box<blake3::Hasher>),
    Sha1(Sha1),
    Md5(Md5),
}

impl State {
    fn new(algo: Algo) -> Self {
        match algo {
            Algo::Sha256 => State::Sha256(Sha256::new()),
            Algo::Sha512 => State::Sha512(Sha512::new()),
            Algo::Blake3 => State::Blake3(Box::default()),
            Algo::Sha1 => State::Sha1(Sha1::new()),
            Algo::Md5 => State::Md5(Md5::new()),
        }
    }

    fn update(&mut self, data: &[u8]) {
        match self {
            State::Sha256(h) => h.update(data),
            State::Sha512(h) => h.update(data),
            State::Blake3(h) => {
                h.update(data);
            }
            State::Sha1(h) => h.update(data),
            State::Md5(h) => h.update(data),
        }
    }

    fn finish(self) -> String {
        match self {
            State::Sha256(h) => hex::encode(h.finalize()),
            State::Sha512(h) => hex::encode(h.finalize()),
            State::Blake3(h) => h.finalize().to_hex().to_string(),
            State::Sha1(h) => hex::encode(h.finalize()),
            State::Md5(h) => hex::encode(h.finalize()),
        }
    }
}

pub type Sums = Vec<(Algo, String)>;

pub fn hash_file(
    path: &Path,
    algos: &[Algo],
    done: &AtomicU64,
    cancel: &AtomicBool,
) -> io::Result<Option<Sums>> {
    let mut file = File::open(path)?;
    let mut states: Vec<State> = algos.iter().map(|a| State::new(*a)).collect();
    let mut buf = vec![0u8; 1 << 20];
    loop {
        if cancel.load(Ordering::Relaxed) {
            return Ok(None);
        }
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        for state in &mut states {
            state.update(&buf[..n]);
        }
        done.fetch_add(n as u64, Ordering::Relaxed);
    }
    Ok(Some(
        algos
            .iter()
            .copied()
            .zip(states.into_iter().map(State::finish))
            .collect(),
    ))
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

fn not_downloaded(path: &Path) -> bool {
    listing_state(path) == CloudState::Placeholder
}

pub fn list_line(hex: &str, name: &str) -> String {
    if name.contains(['\\', '\n', '\r']) {
        let name = name
            .replace('\\', "\\\\")
            .replace('\n', "\\n")
            .replace('\r', "\\r");
        format!("\\{hex}  {name}\n")
    } else {
        format!("{hex}  {name}\n")
    }
}

pub fn list_path(dir: &Path, targets: &[PathBuf], algo: Algo) -> PathBuf {
    let named = match targets {
        [one] => one.file_name(),
        _ => dir.file_name(),
    };
    let stem = named.map_or("checksums".into(), |n| n.to_string_lossy());
    dir.join(format!("{stem}.{}", algo.ext()))
}

fn slash_path(rel: &Path) -> String {
    rel.components()
        .map(|c| c.as_os_str().to_string_lossy())
        .collect::<Vec<_>>()
        .join("/")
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
                files.push((entry.path().to_path_buf(), slash_path(rel)));
            }
        }
    }
    if files.is_empty() {
        return Err(io::Error::other("There are no files to list"));
    }
    let mut text = String::new();
    for (path, name) in &files {
        if not_downloaded(path) {
            return Err(io::Error::other(format!("{name} is not downloaded")));
        }
        let named = |e: io::Error| io::Error::new(e.kind(), format!("{name}: {e}"));
        match hash_file(path, &[algo], done, cancel).map_err(named)? {
            Some(sums) => text.push_str(&list_line(&sums[0].1, name)),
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
    file.write_all(text.as_bytes())?;
    Ok(files.len())
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Listed {
    pub name: String,
    pub hex: Option<String>,
}

fn unescape(s: &str) -> Option<String> {
    let mut out = String::new();
    let mut chars = s.chars();
    while let Some(c) = chars.next() {
        out.push(match c {
            '\\' => match chars.next()? {
                '\\' => '\\',
                'n' => '\n',
                'r' => '\r',
                _ => return None,
            },
            c => c,
        });
    }
    Some(out)
}

fn parse_line(line: &str) -> Listed {
    let (escaped, rest) = match line.strip_prefix('\\') {
        Some(rest) => (true, rest),
        None => (false, line),
    };
    let parsed = rest.split_once(' ').and_then(|(hex, name)| {
        let name = name.strip_prefix(' ').or_else(|| name.strip_prefix('*'))?;
        let name = if escaped {
            unescape(name)?
        } else {
            name.to_string()
        };
        let valid = !hex.is_empty() && hex.bytes().all(|b| b.is_ascii_hexdigit());
        (valid && !name.is_empty()).then(|| Listed {
            name,
            hex: Some(hex.to_ascii_lowercase()),
        })
    });
    parsed.unwrap_or_else(|| Listed {
        name: line.to_string(),
        hex: None,
    })
}

pub fn parse_list(file_name: &str, text: &str) -> (Option<Algo>, Vec<Listed>) {
    let lines: Vec<Listed> = text
        .lines()
        .filter(|l| !l.trim().is_empty())
        .map(parse_line)
        .collect();
    let by_len = || {
        let len = lines.iter().find_map(|l| l.hex.as_ref())?.len();
        Algo::ALL.into_iter().find(|a| a.hex_len() == len)
    };
    let algo = Algo::from_name(file_name).or_else(by_len);
    (algo, lines)
}

pub fn read_list(path: &Path) -> io::Result<(Algo, Vec<Listed>)> {
    let text = std::fs::read_to_string(path)?;
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    match parse_list(&name, &text) {
        (Some(algo), lines) => Ok((algo, lines)),
        (None, _) => Err(io::Error::new(
            ErrorKind::InvalidData,
            format!("{name} lists no checksums"),
        )),
    }
}

fn inside(base: &Path, name: &str) -> Option<PathBuf> {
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

pub fn check(
    base: &Path,
    listed: &Listed,
    algo: Algo,
    done: &AtomicU64,
    cancel: &AtomicBool,
) -> Option<Status> {
    let (Some(hex), Some(path)) = (&listed.hex, inside(base, &listed.name)) else {
        return Some(Status::Invalid);
    };
    if hex.len() != algo.hex_len() {
        return Some(Status::Invalid);
    }
    if not_downloaded(&path) {
        return Some(Status::Unreadable("Not downloaded".to_string()));
    }
    match hash_file(&path, &[algo], done, cancel) {
        Ok(Some(sums)) if sums[0].1 == *hex => Some(Status::Ok),
        Ok(Some(_)) => Some(Status::Failed),
        Ok(None) => None,
        Err(e) if e.kind() == ErrorKind::NotFound => Some(Status::Missing),
        Err(e) => Some(Status::Unreadable(e.to_string())),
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
    }

    #[test]
    fn names_and_lists_are_told_apart() {
        assert_eq!(Algo::from_name("a.SHA256"), Some(Algo::Sha256));
        assert_eq!(Algo::from_name("SHA512SUMS"), Some(Algo::Sha512));
        assert_eq!(Algo::from_name("x.b3"), Some(Algo::Blake3));
        assert_eq!(Algo::from_name("MD5SUMS"), Some(Algo::Md5));
        assert_eq!(Algo::from_name("notes.txt"), None);
        assert!(is_list("photos.sha1"));
        assert!(is_list("CHECKSUMS"));
        assert!(is_list("checksums.txt"));
        assert!(!is_list("notes.txt"));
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

    fn verify(list: &Path) -> Vec<(String, Option<Status>)> {
        let (algo, lines) = read_list(list).unwrap();
        let base = list.parent().unwrap();
        lines
            .iter()
            .map(|l| {
                let status = check(base, l, algo, &AtomicU64::new(0), &AtomicBool::new(false));
                (l.name.clone(), status)
            })
            .collect()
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
        assert_eq!(list_line("ab", "a\\b\nc\rd"), "\\ab  a\\\\b\\nc\\rd\n");
        assert_eq!(
            parse_line("\\ab  a\\\\b\\nc\\rd"),
            Listed {
                name: "a\\b\nc\rd".into(),
                hex: Some("ab".into())
            }
        );
        assert_eq!(parse_line("\\ab  bad\\q").hex, None);
        assert_eq!(parse_line("\\ab  bad\\").hex, None);
        assert_eq!(
            parse_line("AB *bin.dat"),
            Listed {
                name: "bin.dat".into(),
                hex: Some("ab".into())
            }
        );
        for bad in ["nohash", "ab", "zz  name", " name", "ab -name", "ab  "] {
            assert_eq!(parse_line(bad).hex, None, "{bad}");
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

    #[test]
    fn the_algorithm_comes_from_the_name_or_the_hash_length() {
        let md5 = "900150983cd24fb0d6963f7d28e17f72  a\n";
        assert_eq!(parse_list("CHECKSUMS", md5).0, Some(Algo::Md5));
        assert_eq!(parse_list("x.sha1", md5).0, Some(Algo::Sha1));
        let sha256 = format!("junk\n\n{}  a\r\n", "0".repeat(64));
        let (algo, lines) = parse_list("CHECKSUMS", &sha256);
        assert_eq!(algo, Some(Algo::Sha256));
        assert_eq!(lines.len(), 2);
        assert_eq!(lines[1].name, "a");
        assert_eq!(parse_list("CHECKSUMS", "abc  a\n").0, None);
        assert_eq!(parse_list("CHECKSUMS", "").0, None);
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
        assert!(matches!(got[3], Some(Status::Unreadable(_))));
        assert!(
            got[4..].iter().all(|s| *s == Some(Status::Invalid)),
            "{got:?}"
        );
        let cancelled = check(
            &dir,
            &parse_line(&format!("{abc}  good")),
            Algo::Sha256,
            &AtomicU64::new(0),
            &AtomicBool::new(true),
        );
        assert_eq!(cancelled, None);
    }

    #[test]
    fn a_placeholder_is_neither_listed_nor_read() {
        let tmp = tempfile::tempdir().unwrap();
        let p = tmp.path().join("cloud.bin");
        std::fs::write(&p, "abc").unwrap();
        crate::cloud::simulate(&p, Some(CloudState::Placeholder));
        let err = create(tmp.path(), std::slice::from_ref(&p), Algo::Sha256).unwrap_err();
        let listed = parse_line(&format!("{}  cloud.bin", "0".repeat(64)));
        let status = check(
            tmp.path(),
            &listed,
            Algo::Sha256,
            &AtomicU64::new(0),
            &AtomicBool::new(false),
        );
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
}
