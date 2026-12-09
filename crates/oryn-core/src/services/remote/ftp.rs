use anyhow::{anyhow, Context, Result};
use std::net::ToSocketAddrs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, UNIX_EPOCH};
use suppaftp::list::ListParser;
use suppaftp::rustls::{ClientConfig, RootCertStore};
use suppaftp::types::FileType;
use suppaftp::{RustlsConnector, RustlsFtpStream};

use super::profile::{Protocol, RemoteProfile};
use super::session::RemoteStat;

#[cfg(feature = "test-support")]
pub mod test_support;

pub fn connect(profile: &RemoteProfile) -> Result<RustlsFtpStream> {
    let addr = format!("{}:{}", profile.host, profile.port);
    let resolved = addr
        .to_socket_addrs()
        .ok()
        .and_then(|mut found| found.next())
        .ok_or_else(|| anyhow!("Failed to resolve address {addr}"))?;
    let mut stream = RustlsFtpStream::connect_timeout(resolved, Duration::from_secs(10))
        .with_context(|| format!("Failed to connect to {addr}"))?;
    stream.set_passive_nat_workaround(true);
    if profile.protocol == Protocol::Ftps {
        stream = stream
            .into_secure(RustlsConnector::from(tls_config()?), &profile.host)
            .map_err(|e| anyhow!("Could not open a secure connection to {}: {e}. The server certificate is not trusted, does not match the host name, or the server does not offer FTPS. The password was not sent.", profile.host))?;
    }
    let password = profile.password.as_deref().unwrap_or_default();
    stream
        .login(profile.username.as_str(), password)
        .context("FTP login failed. Check the user name and password")?;
    stream.transfer_type(FileType::Binary)?;
    Ok(stream)
}

fn tls_config() -> Result<Arc<ClientConfig>> {
    #[allow(unused_mut)]
    let mut roots = RootCertStore::from_iter(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
    #[cfg(feature = "test-support")]
    test_support::add_trusted(&mut roots);
    let provider = Arc::new(suppaftp::rustls::crypto::ring::default_provider());
    let config = ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()?
        .with_root_certificates(roots)
        .with_no_client_auth();
    Ok(Arc::new(config))
}

pub fn text(path: &Path) -> String {
    path.to_string_lossy().replace('\\', "/")
}

pub fn safe_name(name: &str) -> bool {
    !matches!(name, "" | "." | "..") && !name.contains(['/', '\\', '\0'])
}

fn entry(dir: &Path, line: &str) -> Option<(PathBuf, RemoteStat)> {
    let file = ListParser::parse_posix(line)
        .or_else(|_| ListParser::parse_dos(line))
        .ok()?;
    if !safe_name(file.name()) {
        tracing::warn!(
            "skipped a server entry with an unsafe name: {:?}",
            file.name()
        );
        return None;
    }
    let is_dir = file.is_directory();
    let stat = RemoteStat {
        is_dir,
        link: false,
        size: (!is_dir).then_some(file.size() as u64),
        mtime: file
            .modified()
            .duration_since(UNIX_EPOCH)
            .ok()
            .map(|d| d.as_secs()),
    };
    Some((dir.join(file.name()), stat))
}

pub fn read_dir(stream: &mut RustlsFtpStream, dir: &Path) -> Result<Vec<(PathBuf, RemoteStat)>> {
    let lines = stream.list(Some(&text(dir)))?;
    Ok(lines.iter().filter_map(|line| entry(dir, line)).collect())
}

pub fn stat(stream: &mut RustlsFtpStream, path: &Path) -> Result<RemoteStat> {
    let (Some(dir), Some(name)) = (path.parent(), path.file_name()) else {
        return Ok(RemoteStat {
            is_dir: true,
            ..RemoteStat::default()
        });
    };
    read_dir(stream, dir)?
        .into_iter()
        .find(|(found, _)| found.file_name() == Some(name))
        .map(|(_, stat)| stat)
        .ok_or_else(|| anyhow!("No such file on the server: {}", text(path)))
}

pub fn rename(stream: &mut RustlsFtpStream, from: &Path, to: &Path, replace: bool) -> Result<()> {
    if !replace && stat(stream, to).is_ok() {
        return Err(anyhow!("{} already exists on the server", text(to)));
    }
    Ok(stream.rename(text(from), text(to))?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unsafe_server_names_are_refused() {
        for bad in ["", ".", "..", "a/b", "../up", "a\\b", "nul\0name"] {
            assert!(!safe_name(bad), "{bad:?}");
        }
        for good in ["a", "a..b", ".hidden", "with space.txt", "ünï"] {
            assert!(safe_name(good), "{good:?}");
        }
    }

    #[test]
    fn list_lines_become_entries() {
        let dir = Path::new("/srv");
        let (path, stat) = entry(
            dir,
            "-rw-r--r-- 1 owner group 12 Nov 22 2025 hello world.txt",
        )
        .unwrap();
        assert_eq!(text(&path), "/srv/hello world.txt");
        assert!(!stat.is_dir && !stat.link);
        assert_eq!(stat.size, Some(12));
        assert!(stat.mtime.is_some());
        let (path, stat) = entry(dir, "drwxr-xr-x 1 owner group 4096 Nov 22 2025 docs").unwrap();
        assert_eq!(path.file_name().unwrap(), "docs");
        assert!(stat.is_dir);
        assert_eq!(stat.size, None);
        let (_, dos) = entry(dir, "04-08-14  03:09PM  403 readme.txt").unwrap();
        assert_eq!(dos.size, Some(403));
    }

    #[test]
    fn list_lines_that_do_not_parse_or_escape_are_dropped() {
        let dir = Path::new("/srv");
        assert!(entry(dir, "total 12").is_none());
        assert!(entry(dir, "drwxr-xr-x 1 owner group 4096 Nov 22 2025 ..").is_none());
        assert!(entry(dir, "-rw-r--r-- 1 owner group 1 Nov 22 2025 a\\b").is_none());
    }

    #[test]
    fn windows_separators_become_slashes() {
        assert_eq!(text(Path::new("/srv\\docs")), "/srv/docs");
    }
}
