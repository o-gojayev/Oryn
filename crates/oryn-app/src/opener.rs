use std::path::{Path, PathBuf};

#[cfg(test)]
pub static OPENED: parking_lot::Mutex<Vec<PathBuf>> = parking_lot::Mutex::new(Vec::new());

pub fn open(path: &Path) {
    #[cfg(test)]
    OPENED.lock().push(path.to_path_buf());
    #[cfg(not(test))]
    let _ = open::that_detached(path);
}

#[cfg(not(test))]
pub fn launch(program: &str, args: &[String]) -> Result<(), String> {
    std::process::Command::new(program)
        .args(args)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .map(|mut child| {
            std::thread::spawn(move || child.wait());
        })
        .map_err(|e| format!("Could not start {program}: {e}"))
}

#[cfg(test)]
pub static LAUNCHED: parking_lot::Mutex<Vec<(String, Vec<String>)>> =
    parking_lot::Mutex::new(Vec::new());

#[cfg(test)]
pub fn launch(program: &str, args: &[String]) -> Result<(), String> {
    LAUNCHED.lock().push((program.to_string(), args.to_vec()));
    if program == "missing-app" || args.iter().any(|a| a == "missing-app") {
        return Err(format!("Could not start {program}: not found"));
    }
    Ok(())
}

static COPIES: parking_lot::Mutex<Vec<(PathBuf, PathBuf, bool)>> =
    parking_lot::Mutex::new(Vec::new());

fn temp_root() -> PathBuf {
    std::env::temp_dir().join("oryn-archive")
}

pub fn is_temp_copy(path: &Path) -> bool {
    path.starts_with(temp_root())
}

pub fn temp_copy(source: &Path) -> Option<PathBuf> {
    temp_copy_as(source, source.file_name()?)
}

pub fn temp_copy_as(source: &Path, name: impl AsRef<std::ffi::OsStr>) -> Option<PathBuf> {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let dir = temp_root();
    private_root(&dir)?;
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or_default();
    let next = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let sub = dir.join(format!("{stamp}-{next}"));
    private_dir(&sub)?;
    COPIES
        .lock()
        .push((source.to_path_buf(), sub.clone(), false));
    Some(sub.join(name.as_ref()))
}

pub fn drop_copies(closed: &[PathBuf]) {
    let mut copies = COPIES.lock();
    for (source, _, doomed) in copies.iter_mut() {
        *doomed |= closed.iter().any(|zip| source.starts_with(zip));
    }
    copies.retain(|(_, dir, doomed)| !doomed || !removed(dir));
}

pub fn drop_sealed_copies() {
    let sealed: Vec<PathBuf> = COPIES
        .lock()
        .iter()
        .map(|(source, ..)| source.clone())
        .filter(|source| oryn_core::services::age_lock::is_sealed(source))
        .collect();
    drop_copies(&sealed);
}

fn removed(dir: &Path) -> bool {
    std::fs::remove_dir_all(dir).is_ok() || !dir.exists()
}

pub fn drop_stale() {
    let day = std::time::Duration::from_secs(24 * 60 * 60);
    drop_older(&temp_root(), std::time::SystemTime::now() - day);
}

fn drop_older(root: &Path, before: std::time::SystemTime) {
    let private = private_root(root).and_then(|()| std::fs::read_dir(root).ok());
    for entry in private.into_iter().flatten().flatten() {
        let old = entry
            .metadata()
            .and_then(|meta| meta.modified())
            .is_ok_and(|at| at < before);
        if old {
            let _ = std::fs::remove_dir_all(entry.path());
        }
    }
}

#[cfg(unix)]
fn private_root(path: &Path) -> Option<()> {
    use std::os::unix::fs::{MetadataExt, PermissionsExt};
    let _ = private_dir(path);
    let meta = std::fs::symlink_metadata(path).ok()?;
    let mine = meta.uid() == unsafe { libc::geteuid() };
    (mine && meta.is_dir() && meta.permissions().mode() & 0o077 == 0).then_some(())
}

#[cfg(unix)]
fn private_dir(path: &Path) -> Option<()> {
    use std::os::unix::fs::DirBuilderExt;
    std::fs::DirBuilder::new().mode(0o700).create(path).ok()
}

#[cfg(not(unix))]
fn private_root(path: &Path) -> Option<()> {
    std::fs::create_dir_all(path).ok()
}

#[cfg(not(unix))]
fn private_dir(path: &Path) -> Option<()> {
    std::fs::create_dir(path).ok()
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, SystemTime, UNIX_EPOCH};

    #[test]
    fn only_copies_older_than_the_cut_are_swept() {
        let tmp = tempfile::tempdir().unwrap();
        #[cfg(unix)]
        std::fs::set_permissions(
            tmp.path(),
            std::os::unix::fs::PermissionsExt::from_mode(0o700),
        )
        .unwrap();
        let copy = tmp.path().join("1").join("plan.txt");
        std::fs::create_dir_all(copy.parent().unwrap()).unwrap();
        std::fs::write(&copy, b"plan").unwrap();

        super::drop_older(tmp.path(), UNIX_EPOCH);
        assert!(copy.exists());
        super::drop_older(tmp.path(), SystemTime::now() + Duration::from_secs(60));
        assert!(!tmp.path().join("1").exists());
        super::drop_older(&tmp.path().join("gone"), SystemTime::now());

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::create_dir(tmp.path().join("2")).unwrap();
            let open = std::fs::Permissions::from_mode(0o777);
            std::fs::set_permissions(tmp.path(), open).unwrap();
            super::drop_older(tmp.path(), SystemTime::now() + Duration::from_secs(60));
            assert!(tmp.path().join("2").exists());
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_copy_that_could_not_be_deleted_is_tried_again_later() {
        use std::os::unix::fs::PermissionsExt;
        let tmp = tempfile::tempdir().unwrap();
        let shut = tmp.path().join("shut");
        let dir = shut.join("1");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("plan.txt"), b"plan").unwrap();
        let zip = tmp.path().join("vault.zip");
        super::COPIES
            .lock()
            .push((zip.join("plan.txt"), dir.clone(), false));

        std::fs::set_permissions(&shut, std::fs::Permissions::from_mode(0o500)).unwrap();
        super::drop_copies(std::slice::from_ref(&zip));
        assert!(dir.exists());
        std::fs::set_permissions(&shut, std::fs::Permissions::from_mode(0o700)).unwrap();
        super::drop_copies(&[]);
        assert!(!dir.exists());
    }

    #[cfg(unix)]
    #[test]
    fn copies_land_only_in_a_folder_no_one_else_can_reach() {
        use std::os::unix::fs::PermissionsExt;
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("root");
        assert!(super::private_root(&root).is_some());
        let mode = std::fs::metadata(&root).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o700);
        assert!(super::private_dir(&root.join("one")).is_some());
        assert!(super::private_dir(&root.join("one")).is_none());

        std::fs::set_permissions(&root, std::fs::Permissions::from_mode(0o777)).unwrap();
        assert!(super::private_root(&root).is_none());
        let link = tmp.path().join("link");
        std::fs::set_permissions(&root, std::fs::Permissions::from_mode(0o700)).unwrap();
        std::os::unix::fs::symlink(&root, &link).unwrap();
        assert!(super::private_root(&link).is_none());
    }
}
