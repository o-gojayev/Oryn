use parking_lot::Mutex;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};

use super::session::RemoteSession;

const SCHEME: &str = "sftp:/";

struct Mount {
    name: String,
    session: Arc<Mutex<RemoteSession>>,
}

type Registry = Mutex<HashMap<String, Mount>>;

fn registry() -> &'static Registry {
    static REGISTRY: OnceLock<Registry> = OnceLock::new();
    REGISTRY.get_or_init(|| Mutex::new(HashMap::new()))
}

pub fn mount(id: &str, session: Arc<Mutex<RemoteSession>>) {
    let name = session.lock().profile.name.clone();
    registry()
        .lock()
        .insert(id.to_string(), Mount { name, session });
}

pub fn unmount(id: &str) {
    registry().lock().remove(id);
}

pub fn session(id: &str) -> Option<Arc<Mutex<RemoteSession>>> {
    registry().lock().get(id).map(|m| Arc::clone(&m.session))
}

pub fn name(id: &str) -> Option<String> {
    registry().lock().get(id).map(|m| m.name.clone())
}

pub fn remote_path(id: &str, dir: &str) -> PathBuf {
    PathBuf::from(format!("{SCHEME}{id}/{}", dir.trim_start_matches('/')))
}

pub fn parse(path: &Path) -> Option<(String, String)> {
    let mut text = path.to_string_lossy().replace('\\', "/");
    while text.contains("//") {
        text = text.replace("//", "/");
    }
    let rest = text.strip_prefix(SCHEME)?;
    let (id, dir) = rest.split_once('/').unwrap_or((rest, ""));
    if id.is_empty() {
        return None;
    }
    let dir = dir.trim_matches('/');
    let dir = if dir.is_empty() {
        "/".to_string()
    } else {
        format!("/{dir}")
    };
    Some((id.to_string(), dir))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_server_folder_path_round_trips() {
        let path = remote_path("abc123", "/docs/a b");
        assert_eq!(parse(&path), Some(("abc123".into(), "/docs/a b".into())));
    }

    #[test]
    fn the_server_root_is_slash() {
        assert_eq!(remote_path("abc123", "/"), PathBuf::from("sftp:/abc123/"));
        assert_eq!(
            parse(&remote_path("abc123", "/")),
            Some(("abc123".into(), "/".into()))
        );
        assert_eq!(
            parse(Path::new("sftp:/abc123")),
            Some(("abc123".into(), "/".into()))
        );
    }

    #[test]
    fn a_windows_separator_reads_back_as_slash() {
        assert_eq!(
            parse(Path::new(r"sftp:/abc123\docs\file.txt")),
            Some(("abc123".into(), "/docs/file.txt".into()))
        );
        let joined = PathBuf::from("sftp:/abc123").join("docs").join("x");
        assert_eq!(parse(&joined), Some(("abc123".into(), "/docs/x".into())));
    }

    #[test]
    fn doubled_slashes_collapse() {
        assert_eq!(
            parse(Path::new("sftp://abc123//docs//")),
            Some(("abc123".into(), "/docs".into()))
        );
    }

    #[test]
    fn local_and_empty_paths_are_not_server_folders() {
        assert_eq!(parse(Path::new("/Users/me/Documents")), None);
        assert_eq!(parse(Path::new("C:\\Users\\me")), None);
        assert_eq!(parse(Path::new("sftp:/")), None);
        assert_eq!(parse(Path::new("")), None);
    }

    #[test]
    fn an_unmounted_server_has_no_session_or_name() {
        assert!(session("never-mounted").is_none());
        assert!(name("never-mounted").is_none());
    }
}
