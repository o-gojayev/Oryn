use anyhow::Result;
use parking_lot::Mutex;
use std::fs::File;
use std::io::{self, Read, Seek};
use std::path::{Path, PathBuf};
use std::time::SystemTime;
use zeroize::Zeroizing;
use zip::read::ZipFile;
use zip::result::ZipError;
use zip::ZipArchive;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Locked {
    pub archive: PathBuf,
    pub entry: Option<String>,
}

impl std::fmt::Display for Locked {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match &self.entry {
            None => f.write_str("This archive needs a password."),
            Some(entry) => write!(f, "\u{201c}{entry}\u{201d} needs a password."),
        }
    }
}

impl std::error::Error for Locked {}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cipher {
    Aes256,
    ZipCrypto,
}

pub struct ZipLock {
    pub cipher: Cipher,
    pub password: Zeroizing<String>,
}

type Stamp = Option<(u64, SystemTime)>;
type Passwords = Vec<Zeroizing<String>>;

static KEYS: Mutex<Vec<(PathBuf, Stamp, Passwords)>> = Mutex::new(Vec::new());

fn stamp(archive: &Path) -> Stamp {
    let meta = std::fs::metadata(archive).ok()?;
    Some((meta.len(), meta.modified().ok()?))
}

pub fn remember(archive: &Path, password: &str) {
    let stamp = stamp(archive);
    let password = Zeroizing::new(password.to_string());
    let mut keys = KEYS.lock();
    keys.retain(|(path, kept, _)| path != archive || *kept == stamp);
    match keys.iter_mut().find(|(path, ..)| path == archive) {
        Some((.., passwords)) => passwords.push(password),
        None => keys.push((archive.to_path_buf(), stamp, vec![password])),
    }
}

pub fn keep_only(open: &[PathBuf]) -> Vec<PathBuf> {
    KEYS.lock()
        .extract_if(.., |(archive, ..)| {
            !open.iter().any(|path| path.starts_with(&*archive))
        })
        .map(|(archive, ..)| archive)
        .collect()
}

pub(crate) fn keys(archive: &Path) -> Passwords {
    let stamp = stamp(archive);
    KEYS.lock()
        .iter()
        .find(|(path, kept, _)| path == archive && *kept == stamp)
        .map(|(.., passwords)| passwords.clone())
        .unwrap_or_default()
}

pub fn needs_password(archive: &Path) -> bool {
    let zip = archive
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("zip"));
    zip && File::open(archive)
        .ok()
        .and_then(|file| ZipArchive::new(file).ok())
        .is_some_and(|zip| still_locked(&zip, archive))
}

pub(crate) fn still_locked<R: Read + Seek>(zip: &ZipArchive<R>, archive: &Path) -> bool {
    locked_entry(zip).is_some() && keys(archive).is_empty()
}

pub fn unlocks(locked: &Locked, password: &str) -> Result<bool> {
    let mut zip = ZipArchive::new(File::open(&locked.archive)?)?;
    let index = match &locked.entry {
        Some(entry) => Some(zip.index_for_name(entry).ok_or(ZipError::FileNotFound)?),
        None => locked_entry(&zip),
    };
    Ok(index.is_none_or(|index| reads(&mut zip, index, password)))
}

const CHECK_BYTES: u64 = 64 * 1024 * 1024;

fn reads<R: Read + Seek>(zip: &mut ZipArchive<R>, index: usize, password: &str) -> bool {
    reads_within(zip, index, password, CHECK_BYTES)
}

fn reads_within<R: Read + Seek>(
    zip: &mut ZipArchive<R>,
    index: usize,
    password: &str,
    budget: u64,
) -> bool {
    zip.by_index_decrypt(index, password.as_bytes())
        .is_ok_and(|file| io::copy(&mut file.take(budget), &mut io::sink()).is_ok())
}

fn locked_entry<R: Read + Seek>(zip: &ZipArchive<R>) -> Option<usize> {
    (0..zip.len())
        .filter_map(|index| {
            let entry = zip.by_index_data(index).ok()?;
            entry.encrypted().then(|| (entry.size(), index))
        })
        .min()
        .map(|(_, index)| index)
}

pub(crate) fn opens_under<R: Read + Seek>(
    zip: &mut ZipArchive<R>,
    archive: &Path,
    prefix: &str,
    keys: &[Zeroizing<String>],
) -> Result<()> {
    for index in 0..zip.len() {
        let data = zip.by_index_data(index)?;
        let name = data.name()?.into_owned();
        let locked = data.encrypted() && !data.is_dir();
        if !locked || !name.replace('\\', "/").starts_with(prefix) {
            continue;
        }
        if !keys
            .iter()
            .any(|key| zip.by_index_decrypt(index, key.as_bytes()).is_ok())
        {
            let entry = Some(name);
            let archive = archive.to_path_buf();
            return Err(Locked { archive, entry }.into());
        }
    }
    Ok(())
}

pub(crate) fn entry<'a, R: Read + Seek>(
    zip: &'a mut ZipArchive<R>,
    archive: &Path,
    index: usize,
    keys: &[Zeroizing<String>],
) -> Result<ZipFile<'a, R>> {
    if !zip.by_index_data(index)?.encrypted() {
        return Ok(zip.by_index(index)?);
    }
    let locked = Locked {
        archive: archive.to_path_buf(),
        entry: Some(zip.by_index_data(index)?.name()?.into_owned()),
    };
    let aes = zip.get_aes_verification_key_and_salt(index)?.is_some();
    let key = match keys {
        [one] if aes => Some(one),
        _ => keys.iter().find(|key| reads(zip, index, key)),
    };
    match key {
        Some(key) => match zip.by_index_decrypt(index, key.as_bytes()) {
            Err(ZipError::InvalidPassword) => Err(locked.into()),
            file => Ok(file?),
        },
        None => Err(locked.into()),
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::io::Write;
    use zip::unstable::write::FileOptionsExt;
    use zip::write::SimpleFileOptions;

    static SERIAL: Mutex<()> = Mutex::new(());

    pub(crate) fn serial() -> parking_lot::MutexGuard<'static, ()> {
        SERIAL.lock()
    }

    pub(crate) fn made_up() -> String {
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let now = std::time::UNIX_EPOCH.elapsed().unwrap().as_nanos();
        let next = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        format!("{now:x}{next}")
    }

    pub(crate) fn whole(archive: &Path) -> Locked {
        Locked {
            archive: archive.to_path_buf(),
            entry: None,
        }
    }

    fn lock_options(cipher: Cipher, password: &str) -> zip::write::FileOptions<'_, 'static, ()> {
        let plain = SimpleFileOptions::default();
        match cipher {
            Cipher::Aes256 => plain.with_aes_encryption(zip::AesMode::Aes256, password),
            Cipher::ZipCrypto => plain
                .with_deprecated_encryption(password.as_bytes())
                .unwrap(),
        }
    }

    pub(crate) fn locked_zip(path: &Path, cipher: Cipher, password: &str) {
        let mut writer = zip::ZipWriter::new(File::create(path).unwrap());
        let plain = SimpleFileOptions::default();
        let options = lock_options(cipher, password);
        writer.add_directory("docs/", plain).unwrap();
        writer.add_directory("docs/inner/", plain).unwrap();
        writer.start_file("docs/secret.txt", options).unwrap();
        writer.write_all(b"secret words").unwrap();
        writer.start_file("big.txt", options).unwrap();
        writer.write_all(&[b'x'; 4096]).unwrap();
        writer.start_file("open.txt", plain).unwrap();
        writer.write_all(b"open").unwrap();
        writer.finish().unwrap();
    }

    pub(crate) fn two_lock_zip(path: &Path, small: &str, big: &str) {
        let mut writer = zip::ZipWriter::new(File::create(path).unwrap());
        writer
            .start_file("small.txt", lock_options(Cipher::Aes256, small))
            .unwrap();
        writer.write_all(b"small words").unwrap();
        writer
            .start_file("big.txt", lock_options(Cipher::Aes256, big))
            .unwrap();
        writer.write_all(&[b'y'; 4096]).unwrap();
        writer.finish().unwrap();
    }

    fn read_entry(path: &Path, index: usize) -> Result<Vec<u8>> {
        let mut zip = ZipArchive::new(File::open(path)?)?;
        let mut data = Vec::new();
        entry(&mut zip, path, index, &keys(path))?.read_to_end(&mut data)?;
        Ok(data)
    }

    fn locked_by(error: anyhow::Error) -> Locked {
        error.downcast::<Locked>().unwrap()
    }

    #[test]
    fn the_right_password_unlocks_aes_and_zipcrypto_and_a_wrong_one_does_not() {
        let tmp = tempfile::tempdir().unwrap();
        for cipher in [Cipher::Aes256, Cipher::ZipCrypto] {
            let zip = tmp.path().join(format!("{cipher:?}.zip"));
            let password = made_up();
            locked_zip(&zip, cipher, &password);
            assert!(needs_password(&zip));
            assert!(unlocks(&whole(&zip), &password).unwrap());
            for wrong in [format!("{password}x"), String::new(), made_up()] {
                assert!(
                    !unlocks(&whole(&zip), &wrong).unwrap(),
                    "{cipher:?} took a wrong password"
                );
            }
        }
    }

    #[test]
    fn a_plain_zip_or_a_tar_needs_no_password_and_a_missing_file_is_an_error() {
        let tmp = tempfile::tempdir().unwrap();
        let zip = tmp.path().join("plain.zip");
        let mut writer = zip::ZipWriter::new(File::create(&zip).unwrap());
        writer
            .start_file("a.txt", SimpleFileOptions::default())
            .unwrap();
        writer.finish().unwrap();
        let tar = tmp.path().join("a.tar");
        std::fs::write(&tar, b"not a zip").unwrap();

        assert!(!needs_password(&zip));
        assert!(!needs_password(&tar));
        assert!(unlocks(&whole(&zip), &made_up()).unwrap());
        assert!(unlocks(&whole(&tmp.path().join("gone.zip")), &made_up()).is_err());
    }

    #[test]
    fn remembered_passwords_stay_only_while_a_path_inside_their_archive_is_open() {
        let _serial = serial();
        let tmp = tempfile::tempdir().unwrap();
        let zip = tmp.path().join("kept.zip");
        let other = tmp.path().join("other.zip");
        let (first, second) = (made_up(), made_up());
        locked_zip(&zip, Cipher::Aes256, &first);
        locked_zip(&other, Cipher::Aes256, &made_up());
        remember(&zip, &first);
        remember(&zip, &second);
        remember(&other, &made_up());
        assert!(!needs_password(&zip));
        let kept: Vec<String> = keys(&zip).iter().map(|key| key.to_string()).collect();
        assert_eq!(kept, [first, second]);

        assert_eq!(
            keep_only(&[zip.join("docs"), tmp.path().to_path_buf()]),
            std::slice::from_ref(&other)
        );
        assert_eq!(keys(&zip).len(), 2);
        assert!(keys(&other).is_empty());

        assert_eq!(
            keep_only(&[tmp.path().to_path_buf()]),
            std::slice::from_ref(&zip)
        );
        assert!(keys(&zip).is_empty());
        assert!(needs_password(&zip));
    }

    #[test]
    fn a_replaced_archive_is_not_opened_with_the_old_passwords() {
        let _serial = serial();
        let tmp = tempfile::tempdir().unwrap();
        let zip = tmp.path().join("swap.zip");
        let (old, new) = (made_up(), made_up());
        locked_zip(&zip, Cipher::Aes256, &old);
        remember(&zip, &old);
        assert!(!needs_password(&zip));

        locked_zip(&zip, Cipher::Aes256, &new);
        File::options()
            .write(true)
            .open(&zip)
            .unwrap()
            .set_modified(std::time::UNIX_EPOCH + std::time::Duration::from_secs(1 << 30))
            .unwrap();
        assert!(keys(&zip).is_empty());
        assert!(needs_password(&zip));
        let error = read_entry(&zip, 2).unwrap_err();
        assert_eq!(
            error.to_string(),
            "\u{201c}docs/secret.txt\u{201d} needs a password."
        );

        remember(&zip, &new);
        let kept: Vec<String> = keys(&zip).iter().map(|key| key.to_string()).collect();
        assert_eq!(kept, [new]);
        assert_eq!(read_entry(&zip, 2).unwrap(), b"secret words");
        keep_only(&[]);
    }

    #[test]
    fn each_entry_tries_every_remembered_password_and_names_itself_when_none_fits() {
        let _serial = serial();
        let tmp = tempfile::tempdir().unwrap();
        let zip = tmp.path().join("two.zip");
        let (small, big) = (made_up(), made_up());
        two_lock_zip(&zip, &small, &big);
        let big_entry = Locked {
            archive: zip.clone(),
            entry: Some("big.txt".into()),
        };
        assert_eq!(
            locked_by(read_entry(&zip, 0).unwrap_err()).entry.as_deref(),
            Some("small.txt")
        );

        assert!(unlocks(&whole(&zip), &small).unwrap());
        remember(&zip, &small);
        assert_eq!(read_entry(&zip, 0).unwrap(), b"small words");
        assert_eq!(locked_by(read_entry(&zip, 1).unwrap_err()), big_entry);
        assert!(!unlocks(&big_entry, &small).unwrap());
        assert!(unlocks(&big_entry, &big).unwrap());

        remember(&zip, &big);
        assert_eq!(read_entry(&zip, 0).unwrap(), b"small words");
        assert_eq!(read_entry(&zip, 1).unwrap(), [b'y'; 4096]);
        let gone = Locked {
            entry: Some("gone.txt".into()),
            ..big_entry
        };
        assert!(unlocks(&gone, &big).is_err());
        keep_only(&[]);
    }

    #[test]
    fn a_sole_zipcrypto_key_that_only_passes_the_header_check_is_refused() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("weak.zip");
        locked_zip(&path, Cipher::ZipCrypto, &made_up());
        let mut zip = ZipArchive::new(File::open(&path).unwrap()).unwrap();
        let index = zip.index_for_name("big.txt").unwrap();
        let wrong = std::iter::repeat_with(made_up)
            .take(100_000)
            .find(|key| zip.by_index_decrypt(index, key.as_bytes()).is_ok())
            .unwrap();
        assert!(!reads(&mut zip, index, &wrong));

        let error = entry(&mut zip, &path, index, &[Zeroizing::new(wrong)])
            .err()
            .unwrap();
        assert_eq!(locked_by(error).entry.as_deref(), Some("big.txt"));
    }

    #[test]
    fn a_password_check_reads_no_more_than_its_budget() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("big.zip");
        let password = made_up();
        locked_zip(&path, Cipher::Aes256, &password);
        let mut zip = ZipArchive::new(File::open(&path).unwrap()).unwrap();
        let index = zip.index_for_name("big.txt").unwrap();
        assert!(reads_within(&mut zip, index, &password, 16));
        assert!(!reads_within(&mut zip, index, &made_up(), 16));
    }

    #[test]
    fn a_folder_with_a_file_under_an_unknown_password_is_refused_before_any_copy() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("two.zip");
        let (small, big) = (made_up(), made_up());
        two_lock_zip(&path, &small, &big);
        let mut zip = ZipArchive::new(File::open(&path).unwrap()).unwrap();
        let small_key = [Zeroizing::new(small)];

        let error = opens_under(&mut zip, &path, "", &small_key).unwrap_err();
        assert_eq!(locked_by(error).entry.as_deref(), Some("big.txt"));
        opens_under(&mut zip, &path, "small", &small_key).unwrap();
        let both = [small_key[0].clone(), Zeroizing::new(big)];
        opens_under(&mut zip, &path, "", &both).unwrap();
    }

    #[test]
    fn the_smallest_locked_entry_is_the_one_checked() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("pick.zip");
        locked_zip(&path, Cipher::ZipCrypto, &made_up());
        let zip = ZipArchive::new(File::open(&path).unwrap()).unwrap();
        let index = locked_entry(&zip).unwrap();
        assert_eq!(
            zip.name_for_index(index).unwrap().unwrap(),
            "docs/secret.txt"
        );
    }
}
