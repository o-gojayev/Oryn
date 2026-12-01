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

fn temp_root() -> PathBuf {
    std::env::temp_dir().join("oryn-archive")
}

pub fn is_temp_copy(path: &Path) -> bool {
    path.starts_with(temp_root())
}

pub fn temp_copy(name: &str) -> Option<PathBuf> {
    let dir = temp_root();
    private_dir(&dir)?;
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or_default();
    let sub = dir.join(stamp.to_string());
    private_dir(&sub)?;
    Some(sub.join(name))
}

#[cfg(unix)]
fn private_dir(path: &Path) -> Option<()> {
    use std::os::unix::fs::DirBuilderExt;
    std::fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(path)
        .ok()
}

#[cfg(not(unix))]
fn private_dir(path: &Path) -> Option<()> {
    std::fs::create_dir_all(path).ok()
}
