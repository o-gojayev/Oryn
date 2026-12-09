use anyhow::{anyhow, bail, Context, Result};
use std::io::Read;
use std::net::{SocketAddr, TcpStream, ToSocketAddrs};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, UNIX_EPOCH};
use suppaftp::list::{File, ListParser};
use suppaftp::rustls::{ClientConfig, RootCertStore};
use suppaftp::types::FileType;
use suppaftp::{FtpError, FtpResult, RustlsConnector, RustlsFtpStream, Status};

use super::profile::{Protocol, RemoteProfile};
use super::session::RemoteStat;

#[cfg(feature = "test-support")]
pub mod test_support;

const IO_TIMEOUT: Duration = Duration::from_secs(30);
const MAX_LIST_LINES: usize = 200_000;
const MAX_LIST_BYTES: u64 = 64 << 20;

fn io_timeout() -> Duration {
    #[cfg(feature = "test-support")]
    if let Some(short) = test_support::timeout() {
        return short;
    }
    IO_TIMEOUT
}

fn list_limits() -> (usize, u64) {
    #[cfg(feature = "test-support")]
    if let Some(limits) = test_support::list_limits() {
        return limits;
    }
    (MAX_LIST_LINES, MAX_LIST_BYTES)
}

fn socket(addr: SocketAddr, timeout: Duration) -> std::io::Result<TcpStream> {
    let socket = TcpStream::connect_timeout(&addr, Duration::from_secs(10))?;
    socket.set_read_timeout(Some(timeout))?;
    socket.set_write_timeout(Some(timeout))?;
    Ok(socket)
}

fn data_socket(addr: SocketAddr, timeout: Duration) -> FtpResult<TcpStream> {
    socket(addr, timeout).map_err(FtpError::ConnectionError)
}

pub fn connect(profile: &RemoteProfile) -> Result<RustlsFtpStream> {
    let addr = format!("{}:{}", profile.host, profile.port);
    let resolved = addr
        .to_socket_addrs()
        .ok()
        .and_then(|mut found| found.next())
        .ok_or_else(|| anyhow!("Failed to resolve address {addr}"))?;
    let timeout = io_timeout();
    let control =
        socket(resolved, timeout).with_context(|| format!("Failed to connect to {addr}"))?;
    let mut stream = RustlsFtpStream::connect_with_stream(control)
        .with_context(|| format!("{addr} did not answer as an FTP server"))?
        .passive_stream_builder(move |data| data_socket(data, timeout));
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

/// As in ssh2, only Windows paths turn `\` into `/`. Elsewhere it is part of a name.
#[cfg(windows)]
pub fn text(path: &Path) -> String {
    path.to_string_lossy().replace('\\', "/")
}

#[cfg(not(windows))]
pub fn text(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

pub fn safe_name(name: &str) -> bool {
    !matches!(name, "" | "." | "..") && !name.contains(['/', '\\', '\0', '\r', '\n'])
}

fn parse(line: &str) -> Option<File> {
    ListParser::parse_posix(line)
        .or_else(|_| ListParser::parse_dos(line))
        .ok()
}

fn entry(dir: &Path, line: &str) -> Option<(PathBuf, RemoteStat)> {
    let file = parse(line)?;
    let name = file.name();
    let unclear = file.is_symlink() && line.matches(" -> ").count() > 1;
    if unclear || !safe_name(name) {
        tracing::warn!("skipped a server entry with an unsafe or unclear name: {name:?}");
        return None;
    }
    let is_dir = file.is_directory();
    let link = file.is_symlink();
    let stat = RemoteStat {
        is_dir,
        link,
        size: (!is_dir && !link).then_some(file.size() as u64),
        mtime: file
            .modified()
            .duration_since(UNIX_EPOCH)
            .ok()
            .map(|d| d.as_secs()),
    };
    Some((dir.join(file.name()), stat))
}

fn list_lines(stream: &mut RustlsFtpStream, dir: &Path) -> Result<Vec<String>> {
    let (max_lines, max_bytes) = list_limits();
    let command = format!("LIST {}", text(dir));
    let (_, mut data) =
        stream.custom_data_command(command, &[Status::AboutToSend, Status::AlreadyOpen])?;
    let mut raw = Vec::new();
    (&mut data).take(max_bytes + 1).read_to_end(&mut raw)?;
    if raw.len() as u64 > max_bytes {
        bail!(
            "The server sent a listing of {} over {} MiB, so Oryn stopped reading it",
            text(dir),
            max_bytes >> 20
        );
    }
    data.finish()?;
    let lines: Vec<String> = String::from_utf8_lossy(&raw)
        .lines()
        .filter(|line| !line.is_empty())
        .map(str::to_string)
        .collect();
    if lines.len() > max_lines {
        bail!(
            "The listing of {} has over {max_lines} lines, so Oryn stopped reading it",
            text(dir)
        );
    }
    Ok(lines)
}

pub fn read_dir(stream: &mut RustlsFtpStream, dir: &Path) -> Result<Vec<(PathBuf, RemoteStat)>> {
    let lines = list_lines(stream, dir)?;
    let unreadable = |line: &String| !line.starts_with("total ") && parse(line).is_none();
    if !lines.is_empty() && lines.iter().all(unreadable) {
        bail!(
            "Oryn could not read the server's listing of {}: {:?}",
            text(dir),
            lines[0]
        );
    }
    Ok(lines.iter().filter_map(|line| entry(dir, line)).collect())
}

pub fn stat(stream: &mut RustlsFtpStream, path: &Path, follow: bool) -> Result<RemoteStat> {
    let (Some(dir), Some(name)) = (path.parent(), path.file_name()) else {
        return Ok(RemoteStat {
            is_dir: true,
            ..RemoteStat::default()
        });
    };
    let found = read_dir(stream, dir)?
        .into_iter()
        .find(|(found, _)| found.file_name() == Some(name))
        .map(|(_, stat)| stat)
        .ok_or_else(|| anyhow!("No such file on the server: {}", text(path)))?;
    if follow && found.link {
        let is_dir = stream.cwd(text(path)).is_ok();
        return Ok(RemoteStat {
            is_dir,
            ..RemoteStat::default()
        });
    }
    Ok(found)
}

/// FTP has no rename that refuses to replace, so the target is checked first. A file created
/// at the target between the check and the rename is replaced.
pub fn rename(stream: &mut RustlsFtpStream, from: &Path, to: &Path, replace: bool) -> Result<()> {
    if !replace && stat(stream, to, false).is_ok() {
        return Err(anyhow!("{} already exists on the server", text(to)));
    }
    Ok(stream.rename(text(from), text(to))?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unsafe_server_names_are_refused() {
        for bad in [
            "",
            ".",
            "..",
            "a/b",
            "../up",
            "a\\b",
            "nul\0name",
            "a\r\nDELE b",
        ] {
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
        let (path, link) = entry(
            dir,
            "lrwxrwxrwx 1 owner group 11 Nov 22 2025 www -> public_html",
        )
        .unwrap();
        assert_eq!(text(&path), "/srv/www");
        assert!(link.link && !link.is_dir);
        assert_eq!(link.size, None);
        let (_, dos) = entry(dir, "04-08-14  03:09PM  403 readme.txt").unwrap();
        assert_eq!(dos.size, Some(403));
    }

    #[test]
    fn list_lines_that_do_not_parse_or_escape_are_dropped() {
        let dir = Path::new("/srv");
        assert!(entry(dir, "total 12").is_none());
        assert!(entry(dir, "drwxr-xr-x 1 owner group 4096 Nov 22 2025 ..").is_none());
        assert!(entry(dir, "-rw-r--r-- 1 owner group 1 Nov 22 2025 a\\b").is_none());
        assert!(entry(dir, "lrwxrwxrwx 1 owner group 1 Nov 22 2025 a -> b -> c").is_none());
        let (path, _) = entry(dir, "-rw-r--r-- 1 owner group 1 Nov 22 2025 a -> b").unwrap();
        assert_eq!(path.file_name().unwrap(), "a -> b");
    }

    #[cfg(windows)]
    #[test]
    fn windows_separators_become_slashes() {
        assert_eq!(text(Path::new("/srv\\docs")), "/srv/docs");
    }

    #[cfg(not(windows))]
    #[test]
    fn a_backslash_stays_part_of_a_name() {
        assert_eq!(
            text(Path::new("/uploads/..\\victim.txt")),
            "/uploads/..\\victim.txt"
        );
    }
}
