use anyhow::{anyhow, Context, Result};
use std::fs::{self, File, OpenOptions};
use std::io::{self, BufWriter, Read, Write};
use std::path::{Path, PathBuf};
use std::str::FromStr;

use age::armor::ArmoredReader;
use age::secrecy::SecretString;
use age::DecryptError;
use serde_json::json;
use zeroize::Zeroizing;

use crate::batch::{self, BatchReport, Progress};
use crate::services::fs_size::folder_size;
use crate::services::fs_transfer::sink::ProgressSink;
use crate::services::fs_transfer::OverwritePolicy;

const EXTENSION: &str = "age";
const KEY_FILE_LIMIT: u64 = 1024 * 1024;

pub enum Lock {
    Passphrase(Zeroizing<String>),
    Keys { text: String, dir: PathBuf },
}

pub enum Key {
    Passphrase(Zeroizing<String>),
    File(PathBuf),
}

pub struct Sealer(Vec<Box<dyn age::Recipient + Send>>);

pub struct Unsealer(Vec<Box<dyn age::Identity + Send + Sync>>);

#[derive(Debug)]
struct Cancelled;

impl std::fmt::Display for Cancelled {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("cancelled")
    }
}

impl std::error::Error for Cancelled {}

pub fn is_sealed(path: &Path) -> bool {
    path.extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case(EXTENSION))
}

pub fn sealed_name(source: &Path) -> String {
    let name = name_of(source);
    if source.is_dir() {
        format!("{name}.tar.{EXTENSION}")
    } else {
        format!("{name}.{EXTENSION}")
    }
}

pub fn opened_name(sealed: &Path) -> String {
    let name = name_of(sealed);
    let cut = name.len().saturating_sub(EXTENSION.len() + 1);
    match name.get(cut..) {
        Some(tail)
            if tail.eq_ignore_ascii_case(".age") && !matches!(&name[..cut], "" | "." | "..") =>
        {
            name[..cut].to_string()
        }
        _ => format!("{name}.out"),
    }
}

pub fn targets(sources: &[PathBuf], dir: &Path, sealing: bool) -> Vec<PathBuf> {
    sources
        .iter()
        .map(|source| dir.join(target_name(source, sealing)))
        .collect()
}

fn target_name(source: &Path, sealing: bool) -> String {
    if sealing {
        sealed_name(source)
    } else {
        opened_name(source)
    }
}

pub fn asks_passphrase(sealed: &Path) -> Result<bool> {
    let file = File::open(sealed)?;
    let decryptor = age::Decryptor::new_buffered(ArmoredReader::new(file)).map_err(plain)?;
    Ok(decryptor.is_scrypt())
}

pub fn sealer(lock: &Lock) -> Result<Sealer> {
    match lock {
        Lock::Passphrase(passphrase) => {
            let recipient = quick(age::scrypt::Recipient::new(secret(passphrase)));
            Ok(Sealer(vec![Box::new(recipient)]))
        }
        Lock::Keys { text, dir } => {
            let mut keys = Vec::new();
            for item in text.split([',', '\n']).map(str::trim) {
                if !item.is_empty() {
                    add_recipients(item, dir, &mut keys)?;
                }
            }
            if keys.is_empty() {
                return Err(anyhow!("Type at least one public key."));
            }
            Ok(Sealer(keys))
        }
    }
}

fn add_recipients(
    item: &str,
    dir: &Path,
    keys: &mut Vec<Box<dyn age::Recipient + Send>>,
) -> Result<()> {
    if let Some(key) = recipient(item) {
        keys.push(key);
        return Ok(());
    }
    let path = dir.join(item);
    let path = path.as_path();
    if !path.is_file() {
        return Err(anyhow!(
            "\u{201c}{}\u{201d} is not a public key or a file of keys.",
            short(item)
        ));
    }
    let mut text = String::new();
    File::open(path)?
        .take(KEY_FILE_LIMIT + 1)
        .read_to_string(&mut text)
        .with_context(|| format!("Can't read \u{201c}{}\u{201d}.", name_of(path)))?;
    if text.len() as u64 > KEY_FILE_LIMIT {
        return Err(anyhow!(
            "\u{201c}{}\u{201d} is too large for a file of keys.",
            name_of(path)
        ));
    }
    for (number, line) in text.lines().map(str::trim).enumerate() {
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let key = recipient(line).ok_or_else(|| {
            anyhow!(
                "Line {} of \u{201c}{}\u{201d} is not a public key.",
                number + 1,
                name_of(path)
            )
        })?;
        keys.push(key);
    }
    Ok(())
}

#[allow(deprecated)]
fn recipient(text: &str) -> Option<Box<dyn age::Recipient + Send>> {
    if let Ok(key) = age::x25519::Recipient::from_str(text) {
        return Some(Box::new(key));
    }
    if let Ok(key) = age::pq::Recipient::from_str(text) {
        return Some(Box::new(key));
    }
    age::ssh::Recipient::from_str(text)
        .ok()
        .map(|key| Box::new(key) as _)
}

pub fn unsealer(key: &Key) -> Result<Unsealer> {
    match key {
        Key::Passphrase(passphrase) => Ok(Unsealer(vec![Box::new(age::scrypt::Identity::new(
            secret(passphrase),
        ))])),
        Key::File(path) => {
            let mut bytes = Zeroizing::new(Vec::new());
            File::open(path)
                .and_then(|file| file.take(KEY_FILE_LIMIT).read_to_end(&mut bytes))
                .with_context(|| format!("Can't read \u{201c}{}\u{201d}.", name_of(path)))?;
            identities(&bytes, path)
        }
    }
}

fn identities(bytes: &[u8], path: &Path) -> Result<Unsealer> {
    let native = age::IdentityFile::from_buffer(bytes)
        .ok()
        .and_then(|file| file.into_identities().ok())
        .filter(|found| !found.is_empty());
    if let Some(found) = native {
        return Ok(Unsealer(found));
    }
    match age::ssh::Identity::from_buffer(bytes, None) {
        Ok(key @ age::ssh::Identity::Unencrypted(_)) => Ok(Unsealer(vec![Box::new(key)])),
        Ok(_) => Err(anyhow!(
            "Oryn can't use the key in \u{201c}{}\u{201d}. Use an age key or an SSH key without a passphrase.",
            name_of(path)
        )),
        Err(_) => Err(anyhow!(
            "\u{201c}{}\u{201d} is not an age or SSH key file.",
            name_of(path)
        )),
    }
}

pub fn opens(sealed: &Path, unsealer: &Unsealer) -> Result<bool> {
    let file = File::open(sealed)?;
    let decryptor = age::Decryptor::new_buffered(ArmoredReader::new(file)).map_err(plain)?;
    match decryptor.decrypt(unsealer.identities()) {
        Ok(_) => Ok(true),
        Err(DecryptError::NoMatchingKeys | DecryptError::DecryptionFailed) => Ok(false),
        Err(e) => Err(plain(e)),
    }
}

impl Unsealer {
    fn identities(&self) -> impl Iterator<Item = &dyn age::Identity> {
        self.0.iter().map(|key| key.as_ref() as &dyn age::Identity)
    }
}

pub fn seal_all(
    sources: &[PathBuf],
    dir: &Path,
    sealer: &Sealer,
    policy: OverwritePolicy,
    progress: &Progress,
) -> BatchReport {
    run_all(sources, dir, policy, progress, true, |src, work| {
        seal(src, work, sealer, progress)
    })
}

pub fn unseal_all(
    sources: &[PathBuf],
    dir: &Path,
    unsealer: &Unsealer,
    policy: OverwritePolicy,
    progress: &Progress,
) -> BatchReport {
    run_all(sources, dir, policy, progress, false, |src, work| {
        unseal(src, work, unsealer, progress)
    })
}

const TAR_BLOCK: u64 = 512;

fn run_all(
    sources: &[PathBuf],
    dir: &Path,
    policy: OverwritePolicy,
    progress: &Progress,
    sealing: bool,
    write: impl Fn(&Path, &mut BufWriter<File>) -> Result<()>,
) -> BatchReport {
    let sizes: Vec<u64> = sources
        .iter()
        .map(|src| {
            let tar = (sealing && src.is_dir())
                .then(|| folder_size(src, progress.abort_flag()))
                .flatten();
            match tar {
                Some(s) => s.bytes + (s.files + s.dirs + 2) * TAR_BLOCK,
                None => fs::metadata(src).map_or(0, |m| m.len()),
            }
        })
        .collect();
    progress.emit(json!({
        "type": "start",
        "files": sources.len(),
        "bytes": sizes.iter().sum::<u64>(),
    }));
    let mut report = BatchReport::default();
    for (src, size) in sources.iter().zip(sizes) {
        progress.wait_if_paused();
        if progress.is_cancelled() {
            report.cancelled = true;
            break;
        }
        let name = target_name(src, sealing);
        progress.emit(json!({ "type": "file", "bytes": 0, "total": size, "path": name }));
        let dst = dir.join(&name);
        let writes = matches!(
            policy,
            OverwritePolicy::Overwrite | OverwritePolicy::KeepBoth
        );
        if dst.symlink_metadata().is_ok() && !writes {
            report.skipped += 1;
            progress.emit(json!({ "type": "skip" }));
            continue;
        }
        let dst = batch::destination(dir, &dst, &name, policy);
        let finished = |work: &mut BufWriter<File>| {
            write(src, work)?;
            work.flush()?;
            work.get_ref().sync_all()?;
            if progress.is_cancelled() {
                return Err(io::Error::other(Cancelled).into());
            }
            Ok(())
        };
        match place(&dst, policy, finished) {
            Ok(placed) => {
                report.done += usize::from(placed);
                report.skipped += u64::from(!placed);
            }
            Err(e) if io_cancelled(&e) => {
                report.cancelled = true;
                break;
            }
            Err(e) => report.failed.push((name_of(src), e.to_string())),
        }
        progress.emit(json!({ "type": "done" }));
    }
    report
}

fn io_cancelled(e: &anyhow::Error) -> bool {
    e.chain().any(|cause| {
        cause
            .downcast_ref::<io::Error>()
            .and_then(|io| io.get_ref())
            .is_some_and(|inner| inner.is::<Cancelled>())
    })
}

fn place(
    dst: &Path,
    policy: OverwritePolicy,
    write: impl FnOnce(&mut BufWriter<File>) -> Result<()>,
) -> Result<bool> {
    let dir = dst.parent().unwrap_or(Path::new(""));
    let taken = |work: &str| dir.join(work).symlink_metadata().is_ok();
    let work = dir.join(crate::fs_safe::free_work_name(
        &name_of(dst),
        "oryn-part",
        taken,
    ));
    let file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .private()
        .open(&work)
        .with_context(|| format!("Can't write in {}", dir.display()))?;
    let mut out = BufWriter::new(file);
    let written = write(&mut out)
        .and_then(|()| Ok(out.into_inner().map_err(|e| e.into_error())?.sync_all()?))
        .and_then(|()| put(&work, dst, policy));
    if !matches!(written, Ok(true)) {
        let _ = fs::remove_file(&work);
    }
    written
}

fn put(work: &Path, dst: &Path, policy: OverwritePolicy) -> Result<bool> {
    if policy == OverwritePolicy::Overwrite {
        fs::rename(work, dst)?;
        return Ok(true);
    }
    let mut dst = dst.to_path_buf();
    loop {
        match install_new(work, &dst) {
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {
                if policy != OverwritePolicy::KeepBoth {
                    return Ok(false);
                }
                let name = name_of(&dst);
                let dir = dst.parent().unwrap_or(Path::new(""));
                dst = batch::destination(dir, &dst, &name, policy);
            }
            done => return Ok(done.map(|()| true)?),
        }
    }
}

fn install_new(work: &Path, dst: &Path) -> io::Result<()> {
    OpenOptions::new().write(true).create_new(true).open(dst)?;
    fs::rename(work, dst).inspect_err(|_| {
        let _ = fs::remove_file(dst);
    })
}

pub fn seal(
    source: &Path,
    out: &mut impl Write,
    sealer: &Sealer,
    progress: &Progress,
) -> Result<()> {
    let recipients = sealer
        .0
        .iter()
        .map(|key| key.as_ref() as &dyn age::Recipient);
    let encryptor = age::Encryptor::with_recipients(recipients).map_err(plain)?;
    let sealed = encryptor.wrap_output(out)?;
    let mut metered = Metered::new(sealed, progress);
    if source.is_dir() {
        let mut tar = tar::Builder::new(&mut metered);
        tar.follow_symlinks(false);
        tar.append_dir_all(name_of(source), source)?;
        tar.finish()?;
    } else {
        let mut file =
            File::open(source).with_context(|| format!("Can't read {}", name_of(source)))?;
        io::copy(&mut file, &mut metered)?;
    }
    metered.flush()?;
    metered.inner.finish()?;
    Ok(())
}

pub fn unseal(
    sealed: &Path,
    out: &mut impl Write,
    unsealer: &Unsealer,
    progress: &Progress,
) -> Result<()> {
    let file = File::open(sealed).with_context(|| format!("Can't read {}", name_of(sealed)))?;
    let metered = ArmoredReader::new(Metered::new(file, progress));
    let decryptor = age::Decryptor::new_buffered(metered).map_err(refused)?;
    let mut plain_text = decryptor.decrypt(unsealer.identities()).map_err(refused)?;
    io::copy(&mut plain_text, out).map_err(damaged)?;
    Ok(())
}

pub fn unseal_to(sealed: &Path, dst: &Path, unsealer: &Unsealer) -> Result<()> {
    let progress = Progress::default();
    place(dst, OverwritePolicy::Skip, |out| {
        unseal(sealed, out, unsealer, &progress)
    })
    .and_then(|placed| {
        placed
            .then_some(())
            .ok_or_else(|| anyhow!("{} already exists", dst.display()))
    })
}

trait Private {
    fn private(&mut self) -> &mut Self;
}

impl Private for OpenOptions {
    #[cfg(unix)]
    fn private(&mut self) -> &mut Self {
        std::os::unix::fs::OpenOptionsExt::mode(self, 0o600)
    }

    #[cfg(not(unix))]
    fn private(&mut self) -> &mut Self {
        self
    }
}

struct Metered<'a, T> {
    inner: T,
    progress: &'a Progress,
    done: u64,
}

impl<'a, T> Metered<'a, T> {
    fn new(inner: T, progress: &'a Progress) -> Self {
        Self {
            inner,
            progress,
            done: 0,
        }
    }

    fn step(&mut self, count: usize) {
        self.done += count as u64;
        let total = self.progress.file_total();
        self.progress.emit(json!({
            "type": "file",
            "bytes": self.done.min(total),
            "total": total,
        }));
    }

    fn gate(&self) -> io::Result<()> {
        self.progress.wait_if_paused();
        if self.progress.is_cancelled() {
            return Err(io::Error::other(Cancelled));
        }
        Ok(())
    }
}

impl<T: Write> Write for Metered<'_, T> {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.gate()?;
        let count = self.inner.write(buf)?;
        self.step(count);
        Ok(count)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.inner.flush()
    }
}

impl<T: Read> Read for Metered<'_, T> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.gate()?;
        let count = self.inner.read(buf)?;
        self.step(count);
        Ok(count)
    }
}

fn damaged(e: io::Error) -> anyhow::Error {
    match e.kind() {
        io::ErrorKind::InvalidData | io::ErrorKind::UnexpectedEof => {
            anyhow!("The file is damaged or was changed.")
        }
        _ => e.into(),
    }
}

fn refused(e: DecryptError) -> anyhow::Error {
    match e {
        DecryptError::Io(e) => e.into(),
        DecryptError::NoMatchingKeys | DecryptError::DecryptionFailed => {
            anyhow!("This key doesn't open the file.")
        }
        other => plain(other),
    }
}

fn secret(passphrase: &str) -> SecretString {
    SecretString::from(passphrase.to_owned())
}

fn plain(e: impl std::fmt::Display) -> anyhow::Error {
    anyhow!("{e}")
}

fn short(text: &str) -> String {
    match text.char_indices().nth(40) {
        Some((cut, _)) => format!("{}\u{2026}", &text[..cut]),
        None => text.to_string(),
    }
}

fn name_of(path: &Path) -> String {
    path.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| path.display().to_string())
}

#[cfg(any(test, feature = "test-support"))]
fn quick(mut recipient: age::scrypt::Recipient) -> age::scrypt::Recipient {
    recipient.set_work_factor(10);
    recipient
}

#[cfg(not(any(test, feature = "test-support")))]
fn quick(recipient: age::scrypt::Recipient) -> age::scrypt::Recipient {
    recipient
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::fs_transfer::OverwritePolicy::{KeepBoth, Overwrite, Skip};
    use age::secrecy::ExposeSecret;

    const SSH_PUBLIC: &str =
        "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIHXILVS9VpwQyyqdly3ZWDSPruTcFIB/7hBuwFcUATNo";
    const SSH_BODY: &str = "b3BlbnNzaC1rZXktdjEAAAAABG5vbmUAAAAEbm9uZQAAAAAAAAABAAAAMwAAAAtzc2gtZWQyNTUxOQAAACB1yC1UvVacEMsqnZct2Vg0j67k3BSAf+4QbsBXFAEzaAAAAIjMUW2ZzFFtmQAAAAtzc2gtZWQyNTUxOQAAACB1yC1UvVacEMsqnZct2Vg0j67k3BSAf+4QbsBXFAEzaAAAAEDCtfXzp5M1WKFVvtLXCGaLOB7HsoC7NzRhIuc8rvxnV3XILVS9VpwQyyqdly3ZWDSPruTcFIB/7hBuwFcUATNoAAAAAAECAwQF";
    const SSH_LOCKED_BODY: &str = "b3BlbnNzaC1rZXktdjEAAAAACmFlczI1Ni1jdHIAAAAGYmNyeXB0AAAAGAAAABAnPI+VFSDyN9REdgeKnqszAAAAGAAAAAEAAAAzAAAAC3NzaC1lZDI1NTE5AAAAIFh7joviTFKXAPa4BjlqkalBzqqIsEduGf+TSYhTk/PiAAAAkIpFnwjH3MNiO564XHqxKdmGqlu1Y8pooHRE+1TfQSV8TXF1rp8g2C07WKFNagz9zsB9AbsHI+2g4ABa/XZsrdzeHg8+hLa/fPEl1ZOIAHSCHAQGYv0JydPmRZATP3OwfuZA86TZBQa4oxQ/9B4F9FT3xXyvKtDV5vNKhaeTzTUDXIg93mhsripnoEO0BnYtWA==";
    const RSA_PUBLIC: &str = "ssh-rsa AAAAB3NzaC1yc2EAAAADAQABAAABAQDOwuPi41nAWmoY8S0Te26a0pZusL0gvkYUzBJAYRLIpmsogck/kIX3P0l5cWbDaZjq6psoDbAj7rIvz1f7x75HVIFB8srUjeCgAboQEwGwBt9Wy+R7Qo9ZtjuNrNiTd8OvGJXhogv4TOLmDhmXZI0WoqtzhOAZiQcFkQjw6EvHFKXJg9gn4laLBMXDHXsgyvRDFpJR9Gfdc7L8vBvWFtnYhvMY9TpaYRtpvgLs+4cck80qt/i1cMNnxO1AueA4UrsiS6W5h9fYYaa21srJYELxnKm9iuwhBvJK9z28gHaYX7RxKHHhWHRQ9wGA5BA/8EsqFvQwv3VzmzaJoFuXqwSZ";

    fn ssh_key(body: &str) -> String {
        let mut text = format!("-----BEGIN {} PRIVATE KEY-----\n", "OPENSSH");
        for line in body.as_bytes().chunks(70) {
            text.push_str(std::str::from_utf8(line).unwrap());
            text.push('\n');
        }
        text + &format!("-----END {} PRIVATE KEY-----\n", "OPENSSH")
    }

    fn keys_in(text: String, dir: &Path) -> Lock {
        Lock::Keys {
            text,
            dir: dir.to_path_buf(),
        }
    }

    fn word(text: &str) -> Zeroizing<String> {
        Zeroizing::new(text.to_string())
    }

    fn tree() -> (tempfile::TempDir, PathBuf, PathBuf) {
        let tmp = tempfile::tempdir().unwrap();
        let src = tmp.path().join("src");
        let out = tmp.path().join("out");
        fs::create_dir_all(src.join("docs").join("deep")).unwrap();
        fs::create_dir(&out).unwrap();
        fs::write(src.join("plan.txt"), b"the plan").unwrap();
        fs::write(src.join("docs").join("deep").join("note.txt"), b"deep note").unwrap();
        (tmp, src, out)
    }

    fn names(dir: &Path) -> Vec<String> {
        let mut names: Vec<String> = fs::read_dir(dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        names
    }

    fn seal_one(src: &Path, out: &Path, lock: &Lock) -> BatchReport {
        let sealer = sealer(lock).unwrap();
        seal_all(
            &[src.to_path_buf()],
            out,
            &sealer,
            Skip,
            &Progress::default(),
        )
    }

    fn unseal_one(sealed: &Path, out: &Path, key: &Key, policy: OverwritePolicy) -> BatchReport {
        let unsealer = unsealer(key).unwrap();
        unseal_all(
            &[sealed.to_path_buf()],
            out,
            &unsealer,
            policy,
            &Progress::default(),
        )
    }

    #[test]
    fn a_file_and_a_folder_round_trip_with_a_passphrase() {
        let (_tmp, src, out) = tree();
        let lock = Lock::Passphrase(word(" spaced words "));
        let sealer = sealer(&lock).unwrap();
        let progress = Progress::default();
        let report = seal_all(
            &[src.join("plan.txt"), src.join("docs")],
            &out,
            &sealer,
            Skip,
            &progress,
        );
        assert_eq!(report.done, 2, "{:?}", report.failed);
        assert_eq!(names(&out), ["docs.tar.age", "plan.txt.age"]);
        assert_eq!(progress.fraction(), 1.0);
        let sealed = fs::read(out.join("plan.txt.age")).unwrap();
        assert!(sealed.starts_with(b"age-encryption.org/v1"));
        assert!(!sealed.windows(8).any(|w| w == b"the plan"));
        assert!(asks_passphrase(&out.join("plan.txt.age")).unwrap());

        let key = Key::Passphrase(word(" spaced words "));
        let back = tempfile::tempdir().unwrap();
        let unsealer = unsealer(&key).unwrap();
        assert!(opens(&out.join("plan.txt.age"), &unsealer).unwrap());
        let report = unseal_all(
            &[out.join("plan.txt.age"), out.join("docs.tar.age")],
            back.path(),
            &unsealer,
            Skip,
            &Progress::default(),
        );
        assert_eq!(report.done, 2, "{:?}", report.failed);
        assert_eq!(fs::read(back.path().join("plan.txt")).unwrap(), b"the plan");
        let mut tar = tar::Archive::new(File::open(back.path().join("docs.tar")).unwrap());
        let unpacked = back.path().join("unpacked");
        tar.unpack(&unpacked).unwrap();
        assert_eq!(
            fs::read(unpacked.join("docs").join("deep").join("note.txt")).unwrap(),
            b"deep note"
        );
    }

    #[test]
    #[allow(deprecated)]
    fn a_wrong_passphrase_or_key_writes_nothing() {
        let (_tmp, src, out) = tree();
        seal_one(
            &src.join("plan.txt"),
            &out,
            &Lock::Passphrase(word("right")),
        );
        let sealed = out.join("plan.txt.age");
        let wrong = unsealer(&Key::Passphrase(word("wrong"))).unwrap();
        assert!(!opens(&sealed, &wrong).unwrap());
        let report = unseal_all(
            std::slice::from_ref(&sealed),
            &out,
            &wrong,
            Skip,
            &Progress::default(),
        );
        assert_eq!(
            report.failed,
            [(
                "plan.txt.age".to_string(),
                "This key doesn't open the file.".to_string()
            )]
        );
        assert_eq!(names(&out), ["plan.txt.age"]);

        let identity = age::x25519::Identity::generate();
        let key_file = src.join("me.txt");
        fs::write(&key_file, identity.to_string().expose_secret()).unwrap();
        let by_key = unsealer(&Key::File(key_file)).unwrap();
        assert!(!opens(&sealed, &by_key).unwrap());
        assert_eq!(
            unseal_one(&sealed, &out, &Key::File(src.join("me.txt")), Skip).done,
            0
        );
        assert_eq!(names(&out), ["plan.txt.age"]);
    }

    #[test]
    #[allow(deprecated)]
    fn public_keys_typed_or_listed_in_a_file_all_open_the_result() {
        let (_tmp, src, out) = tree();
        let (one, two) = (
            age::x25519::Identity::generate(),
            age::x25519::Identity::generate(),
        );
        let list = src.join("team.txt");
        fs::write(&list, format!("# team\n\n{}\n", two.to_public())).unwrap();
        let keys = format!("{}, team.txt\n{SSH_PUBLIC}", one.to_public());
        let report = seal_one(&src.join("plan.txt"), &out, &keys_in(keys, &src));
        assert_eq!(report.done, 1, "{:?}", report.failed);
        let sealed = out.join("plan.txt.age");
        assert!(!asks_passphrase(&sealed).unwrap());

        for (n, secret) in [
            one.to_string().expose_secret().to_string(),
            two.to_string().expose_secret().to_string(),
            ssh_key(SSH_BODY),
        ]
        .iter()
        .enumerate()
        {
            let key_file = src.join(format!("key{n}"));
            fs::write(&key_file, secret).unwrap();
            let back = out.join(format!("back{n}"));
            fs::create_dir(&back).unwrap();
            let report = unseal_one(&sealed, &back, &Key::File(key_file), Skip);
            assert_eq!(report.done, 1, "{:?}", report.failed);
            assert_eq!(fs::read(back.join("plan.txt")).unwrap(), b"the plan");
        }
        assert!(sealer(&keys_in(RSA_PUBLIC.into(), &src)).is_ok());
    }

    #[test]
    fn bad_keys_and_key_files_are_named_plainly() {
        let (_tmp, src, _out) = tree();
        let error = |lock| sealer(&lock).err().unwrap().to_string();
        assert_eq!(
            error(keys_in(" , ".into(), &src)),
            "Type at least one public key."
        );
        assert_eq!(
            error(keys_in("age1nope".into(), &src)),
            "\u{201c}age1nope\u{201d} is not a public key or a file of keys."
        );
        let long = "x".repeat(60);
        assert_eq!(
            error(keys_in(long, &src)),
            format!(
                "\u{201c}{}\u{2026}\u{201d} is not a public key or a file of keys.",
                "x".repeat(40)
            )
        );
        fs::write(src.join("bad.txt"), "# ok\nnot a key\n").unwrap();
        let bad = src.join("bad.txt").display().to_string();
        assert_eq!(
            error(keys_in(bad, &src)),
            "Line 2 of \u{201c}bad.txt\u{201d} is not a public key."
        );

        let opener = |path: &Path| {
            unsealer(&Key::File(path.to_path_buf()))
                .err()
                .unwrap()
                .to_string()
        };
        assert_eq!(
            opener(&src.join("plan.txt")),
            "\u{201c}plan.txt\u{201d} is not an age or SSH key file."
        );
        assert_eq!(
            opener(&src.join("gone")),
            "Can't read \u{201c}gone\u{201d}."
        );
        fs::write(src.join("locked"), ssh_key(SSH_LOCKED_BODY)).unwrap();
        assert_eq!(
            opener(&src.join("locked")),
            "Oryn can't use the key in \u{201c}locked\u{201d}. Use an age key or an SSH key without a passphrase."
        );
        fs::write(src.join("odd.txt"), [0xff, 0xfe, b'\n']).unwrap();
        let odd = src.join("odd.txt").display().to_string();
        fs::write(
            src.join("huge.txt"),
            "#".repeat(KEY_FILE_LIMIT as usize + 1),
        )
        .unwrap();
        assert_eq!(
            error(keys_in("huge.txt".into(), &src)),
            "\u{201c}huge.txt\u{201d} is too large for a file of keys."
        );
        assert_eq!(
            error(keys_in(odd, &src)),
            "Can't read \u{201c}odd.txt\u{201d}."
        );
        assert!(asks_passphrase(&src.join("plan.txt")).is_err());
    }

    #[test]
    fn an_existing_result_is_skipped_kept_beside_or_replaced_as_asked() {
        let (_tmp, src, out) = tree();
        let lock = Lock::Passphrase(word("pass"));
        let sealer = sealer(&lock).unwrap();
        fs::write(out.join("plan.txt.age"), b"older").unwrap();
        let file = [src.join("plan.txt")];
        let p = Progress::default();

        let report = seal_all(&file, &out, &sealer, Skip, &p);
        assert_eq!((report.done, report.skipped), (0, 1));
        assert_eq!(fs::read(out.join("plan.txt.age")).unwrap(), b"older");

        assert_eq!(seal_all(&file, &out, &sealer, KeepBoth, &p).done, 1);
        assert_eq!(names(&out), ["plan.txt (2).age", "plan.txt.age"]);
        assert_eq!(fs::read(out.join("plan.txt.age")).unwrap(), b"older");

        assert_eq!(seal_all(&file, &out, &sealer, Overwrite, &p).done, 1);
        let key = Key::Passphrase(word("pass"));
        let back = src.join("back");
        fs::create_dir(&back).unwrap();
        assert_eq!(
            unseal_one(&out.join("plan.txt.age"), &back, &key, Skip).done,
            1
        );
        assert_eq!(fs::read(back.join("plan.txt")).unwrap(), b"the plan");
    }

    #[test]
    fn a_result_that_appears_during_the_work_is_not_replaced() {
        let tmp = tempfile::tempdir().unwrap();
        let dst = tmp.path().join("a.txt");
        let write = |text: &'static [u8]| {
            let dst = dst.clone();
            move |out: &mut BufWriter<File>| {
                fs::write(&dst, b"theirs")?;
                Ok(out.write_all(text)?)
            }
        };
        assert!(!place(&dst, Skip, write(b"mine")).unwrap());
        assert_eq!(fs::read(&dst).unwrap(), b"theirs");
        assert!(place(&dst, KeepBoth, write(b"mine")).unwrap());
        assert_eq!(fs::read(tmp.path().join("a (2).txt")).unwrap(), b"mine");
        assert_eq!(names(tmp.path()), ["a (2).txt", "a.txt"]);
    }

    #[test]
    fn cancel_or_a_damaged_file_leaves_no_partial_output() {
        let (_tmp, src, out) = tree();
        fs::write(src.join("big.bin"), vec![7u8; 1 << 20]).unwrap();
        let sealer = sealer(&Lock::Passphrase(word("pass"))).unwrap();
        let stopped = Progress::default();
        stopped.cancel();
        let work = place(&out.join("big.bin.age"), Skip, |w| {
            seal(&src.join("big.bin"), w, &sealer, &stopped)
        });
        assert!(io_cancelled(&work.unwrap_err()));
        assert!(names(&out).is_empty());
        let report = seal_all(&[src.join("big.bin")], &out, &sealer, Skip, &stopped);
        assert!(report.cancelled);
        assert!(names(&out).is_empty());

        let report = seal_all(
            &[src.join("big.bin")],
            &out,
            &sealer,
            Skip,
            &Progress::default(),
        );
        assert_eq!(report.done, 1);
        let sealed = out.join("big.bin.age");
        let unsealer = unsealer(&Key::Passphrase(word("pass"))).unwrap();
        let back = src.join("back");
        fs::create_dir(&back).unwrap();
        let report = unseal_all(
            std::slice::from_ref(&sealed),
            &back,
            &unsealer,
            Skip,
            &stopped,
        );
        assert!(report.cancelled);
        let work = place(&back.join("big.bin"), Skip, |w| {
            unseal(&sealed, w, &unsealer, &stopped)
        });
        assert!(io_cancelled(&work.unwrap_err()));
        assert!(names(&back).is_empty());

        let mut bytes = fs::read(&sealed).unwrap();
        let end = bytes.len() - 10;
        bytes[end] ^= 1;
        fs::write(&sealed, &bytes).unwrap();
        let report = unseal_all(
            std::slice::from_ref(&sealed),
            &back,
            &unsealer,
            Skip,
            &Progress::default(),
        );
        assert_eq!(report.failed.len(), 1);
        assert_eq!(report.failed[0].1, "The file is damaged or was changed.");
        bytes.truncate(end);
        fs::write(&sealed, &bytes).unwrap();
        let report = unseal_all(
            std::slice::from_ref(&sealed),
            &back,
            &unsealer,
            Skip,
            &Progress::default(),
        );
        assert_eq!(report.failed[0].1, "The file is damaged or was changed.");
        assert!(names(&back).is_empty());
    }

    #[test]
    fn a_decrypted_copy_lands_only_at_a_free_path() {
        let (_tmp, src, out) = tree();
        seal_one(&src.join("plan.txt"), &out, &Lock::Passphrase(word("pass")));
        let unsealer = unsealer(&Key::Passphrase(word("pass"))).unwrap();
        let copy = src.join("copy.txt");
        unseal_to(&out.join("plan.txt.age"), &copy, &unsealer).unwrap();
        assert_eq!(fs::read(&copy).unwrap(), b"the plan");
        let again = unseal_to(&out.join("plan.txt.age"), &copy, &unsealer);
        assert!(again.unwrap_err().to_string().ends_with("already exists"));
    }

    #[test]
    fn names_gain_and_lose_the_age_ending() {
        let (_tmp, src, _out) = tree();
        assert_eq!(sealed_name(&src.join("plan.txt")), "plan.txt.age");
        assert_eq!(sealed_name(&src.join("docs")), "docs.tar.age");
        assert_eq!(opened_name(Path::new("a/plan.txt.AGE")), "plan.txt");
        assert_eq!(opened_name(Path::new("a/.age")), ".age.out");
        assert_eq!(opened_name(Path::new("a/plain")), "plain.out");
        assert_eq!(opened_name(Path::new("..")), "...out");
        assert_eq!(opened_name(Path::new("a/...age")), "...age.out");
        assert_eq!(opened_name(Path::new("a/..age")), "..age.out");
        assert_eq!(Cancelled.to_string(), "cancelled");
        let other = damaged(io::Error::other("disk full"));
        assert_eq!(other.to_string(), "disk full");
        assert!(is_sealed(Path::new("x.Age")));
        assert!(!is_sealed(Path::new("x.page")));
        assert_eq!(
            targets(&[src.join("plan.txt")], &src, true),
            [src.join("plan.txt.age")]
        );
    }

    #[test]
    fn a_broken_header_or_a_missing_folder_fails_plainly() {
        let (_tmp, src, out) = tree();
        let lock = Lock::Passphrase(word("pass"));
        let missing = out.join("gone");
        let report = seal_one(&src.join("plan.txt"), &missing, &lock);
        assert!(report.failed[0].1.starts_with("Can't write in"));
        seal_one(&src.join("plan.txt"), &out, &lock);
        let sealed = out.join("plan.txt.age");
        let mut bytes = fs::read(&sealed).unwrap();
        let mac = bytes.windows(4).position(|w| w == b"--- ").unwrap() + 4;
        bytes[mac] = if bytes[mac] == b'A' { b'B' } else { b'A' };
        fs::write(&sealed, &bytes).unwrap();
        let unsealer = unsealer(&Key::Passphrase(word("pass"))).unwrap();
        assert!(opens(&sealed, &unsealer).is_err());
        let report = unseal_one(&sealed, &out, &Key::Passphrase(word("pass")), Skip);
        assert_eq!(report.failed.len(), 1);
        assert_eq!(names(&out), ["plan.txt.age"]);
    }

    #[test]
    fn a_cancel_in_the_middle_of_a_file_stops_the_job() {
        let (_tmp, src, out) = tree();
        let sealer = sealer(&Lock::Passphrase(word("pass"))).unwrap();
        let progress = Progress::default();
        let report = run_all(
            &[src.join("plan.txt")],
            &out,
            Skip,
            &progress,
            true,
            |s, w| {
                progress.cancel();
                seal(s, w, &sealer, &progress)
            },
        );
        assert!(report.cancelled);
        assert_eq!(report.done, 0);
        assert!(names(&out).is_empty());

        let late = Progress::default();
        let report = run_all(&[src.join("plan.txt")], &out, Skip, &late, true, |s, w| {
            seal(s, w, &sealer, &late)?;
            late.cancel();
            Ok(())
        });
        assert!(report.cancelled);
        assert!(names(&out).is_empty());
    }

    #[test]
    fn the_plain_batch_runner_leaves_age_work_to_its_own_jobs() {
        let (_tmp, src, out) = tree();
        for kind in [batch::BatchKind::Encrypt, batch::BatchKind::Decrypt] {
            let report = batch::run(
                kind,
                &[src.join("plan.txt")],
                Some(&out),
                Skip,
                &Progress::default(),
            );
            assert!(report.failed.is_empty());
            assert!(names(&out).is_empty());
        }
    }

    #[test]
    fn an_armored_file_decrypts_and_results_are_private() {
        let (_tmp, src, out) = tree();
        let sealer = sealer(&Lock::Passphrase(word("pass"))).unwrap();
        let recipients = sealer
            .0
            .iter()
            .map(|key| key.as_ref() as &dyn age::Recipient);
        let armored = out.join("plan.txt.age");
        let file = File::create(&armored).unwrap();
        let writer =
            age::armor::ArmoredWriter::wrap_output(file, age::armor::Format::AsciiArmor).unwrap();
        let mut sealed = age::Encryptor::with_recipients(recipients)
            .unwrap()
            .wrap_output(writer)
            .unwrap();
        sealed.write_all(b"armored plan").unwrap();
        sealed.finish().unwrap().finish().unwrap();
        assert!(fs::read(&armored).unwrap().starts_with(b"-----BEGIN AGE"));

        let key = Key::Passphrase(word("pass"));
        assert!(asks_passphrase(&armored).unwrap());
        let back = src.join("back");
        fs::create_dir(&back).unwrap();
        assert_eq!(unseal_one(&armored, &back, &key, Skip).done, 1);
        assert_eq!(fs::read(back.join("plan.txt")).unwrap(), b"armored plan");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = fs::metadata(back.join("plan.txt"))
                .unwrap()
                .permissions()
                .mode();
            assert_eq!(mode & 0o777, 0o600);
        }
    }

    #[test]
    fn progress_never_runs_past_the_file_size() {
        let p = Progress::default();
        p.emit(json!({ "type": "file", "bytes": 0, "total": 10 }));
        let mut metered = Metered::new(Vec::new(), &p);
        metered.write_all(&[0; 30]).unwrap();
        assert_eq!(p.bytes_done(), 10);
    }

    #[test]
    fn a_failed_install_leaves_no_placeholder_behind() {
        let tmp = tempfile::tempdir().unwrap();
        let dst = tmp.path().join("plan.txt");
        assert!(install_new(&tmp.path().join("gone"), &dst).is_err());
        assert!(!dst.exists());
        fs::write(&dst, "theirs").unwrap();
        fs::write(tmp.path().join("work"), "ours").unwrap();
        let taken = install_new(&tmp.path().join("work"), &dst).unwrap_err();
        assert_eq!(taken.kind(), io::ErrorKind::AlreadyExists);
        assert_eq!(fs::read_to_string(&dst).unwrap(), "theirs");
    }

    #[test]
    fn a_cancelled_folder_is_not_measured_or_sealed() {
        let (_tmp, src, out) = tree();
        let sealer = sealer(&Lock::Passphrase(word("pass"))).unwrap();
        let p = Progress::default();
        p.cancel();
        let report = seal_all(std::slice::from_ref(&src), &out, &sealer, Skip, &p);
        assert!(report.cancelled);
        assert_eq!(p.fraction(), 0.0);
        assert!(names(&out).is_empty());
    }
}
