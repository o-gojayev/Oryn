use anyhow::Result;
use parking_lot::Mutex;
use std::fs::File;
use std::io::{self, Read, Seek};
use std::path::{Path, PathBuf};
use zeroize::Zeroizing;
use zip::read::ZipFile;
use zip::result::ZipResult;
use zip::ZipArchive;

pub const LOCKED: &str = "This archive needs a password.";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cipher {
    Aes256,
    ZipCrypto,
}

pub struct ZipLock {
    pub cipher: Cipher,
    pub password: Zeroizing<String>,
}

static KEYS: Mutex<Vec<(PathBuf, Zeroizing<String>)>> = Mutex::new(Vec::new());

pub fn remember(archive: &Path, password: &str) {
    let mut keys = KEYS.lock();
    keys.retain(|(path, _)| path != archive);
    keys.push((archive.to_path_buf(), Zeroizing::new(password.to_string())));
}

pub fn keep_only(open: &[PathBuf]) {
    KEYS.lock()
        .retain(|(archive, _)| open.iter().any(|path| path.starts_with(archive)));
}

pub(crate) fn key(archive: &Path) -> Option<Zeroizing<String>> {
    KEYS.lock()
        .iter()
        .find(|(path, _)| path == archive)
        .map(|(_, password)| password.clone())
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
    locked_entry(zip).is_some() && key(archive).is_none()
}

pub fn unlocks(archive: &Path, password: &str) -> Result<bool> {
    let mut zip = ZipArchive::new(File::open(archive)?)?;
    let Some(index) = locked_entry(&zip) else {
        return Ok(true);
    };
    Ok(zip
        .by_index_decrypt(index, password.as_bytes())
        .is_ok_and(|mut file| io::copy(&mut file, &mut io::sink()).is_ok()))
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

pub(crate) fn entry<'a, R: Read + Seek>(
    zip: &'a mut ZipArchive<R>,
    index: usize,
    key: Option<&Zeroizing<String>>,
) -> ZipResult<ZipFile<'a, R>> {
    match key {
        Some(password) => zip.by_index_decrypt(index, password.as_bytes()),
        None => zip.by_index(index),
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

    pub(crate) fn locked_zip(path: &Path, cipher: Cipher, password: &str) {
        let mut writer = zip::ZipWriter::new(File::create(path).unwrap());
        let plain = SimpleFileOptions::default();
        let options = match cipher {
            Cipher::Aes256 => plain.with_aes_encryption(zip::AesMode::Aes256, password),
            Cipher::ZipCrypto => plain
                .with_deprecated_encryption(password.as_bytes())
                .unwrap(),
        };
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

    #[test]
    fn the_right_password_unlocks_aes_and_zipcrypto_and_a_wrong_one_does_not() {
        let tmp = tempfile::tempdir().unwrap();
        for cipher in [Cipher::Aes256, Cipher::ZipCrypto] {
            let zip = tmp.path().join(format!("{cipher:?}.zip"));
            let password = made_up();
            locked_zip(&zip, cipher, &password);
            assert!(needs_password(&zip));
            assert!(unlocks(&zip, &password).unwrap());
            for wrong in [format!("{password}x"), String::new(), made_up()] {
                assert!(
                    !unlocks(&zip, &wrong).unwrap(),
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
        assert!(unlocks(&zip, &made_up()).unwrap());
        assert!(unlocks(&tmp.path().join("gone.zip"), &made_up()).is_err());
    }

    #[test]
    fn a_remembered_password_stays_only_while_a_path_inside_its_archive_is_open() {
        let _serial = serial();
        let tmp = tempfile::tempdir().unwrap();
        let zip = tmp.path().join("kept.zip");
        let other = tmp.path().join("other.zip");
        let (first, second) = (made_up(), made_up());
        locked_zip(&zip, Cipher::Aes256, &first);
        remember(&zip, &first);
        remember(&zip, &second);
        remember(&other, &made_up());
        assert!(!needs_password(&zip));
        assert_eq!(key(&zip).as_deref(), Some(&second));

        keep_only(&[zip.join("docs"), tmp.path().to_path_buf()]);
        assert!(key(&zip).is_some());
        assert!(key(&other).is_none());

        keep_only(&[tmp.path().to_path_buf()]);
        assert!(key(&zip).is_none());
        assert!(needs_password(&zip));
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
