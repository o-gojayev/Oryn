use anyhow::{anyhow, Context, Result};
use parking_lot::Mutex;
use ssh2::{RenameFlags, Session, Sftp};
use std::io::{Read, Write};
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::time::Duration;
use suppaftp::{RustlsConnector, RustlsFtpStream, TlsConnector, TransferStream};

use super::ftp;
use super::profile::{AuthMethod, Protocol, RemoteProfile};

const S_IFMT: u32 = 0o170000;
const S_IFLNK: u32 = 0o120000;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct RemoteStat {
    pub is_dir: bool,
    pub link: bool,
    pub size: Option<u64>,
    pub mtime: Option<u64>,
}

impl From<ssh2::FileStat> for RemoteStat {
    fn from(stat: ssh2::FileStat) -> Self {
        Self {
            is_dir: stat.is_dir(),
            link: stat.perm.is_some_and(|perm| perm & S_IFMT == S_IFLNK),
            size: stat.size,
            mtime: stat.mtime,
        }
    }
}

enum Link {
    Sftp {
        _session: Session,
        sftp: Sftp,
    },
    /// One control connection: a call waits on this lock, and fails while a `RemoteFile` of it is open.
    Ftp(Mutex<RustlsFtpStream>),
}

type FtpTransfer = ftp::Paced<TransferStream<<RustlsConnector as TlsConnector>::Stream>>;

/// An FTP file reads the server's transfer reply at end of file, so a transfer the server failed
/// errors before the caller treats the bytes as complete. Finish it before the next session call.
pub enum RemoteFile {
    Sftp(ssh2::File),
    Ftp(Option<FtpTransfer>),
}

impl RemoteFile {
    pub fn finish(mut self) -> Result<()> {
        self.flush()?;
        match self {
            RemoteFile::Sftp(_) => Ok(()),
            RemoteFile::Ftp(slot) => Ok(slot.map_or(Ok(()), |s| s.into_inner().finish())?),
        }
    }
}

impl Read for RemoteFile {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        match self {
            RemoteFile::Sftp(file) => file.read(buf),
            RemoteFile::Ftp(slot) => {
                let n = slot.as_mut().map_or(Ok(0), |stream| stream.read(buf))?;
                if n == 0 && !buf.is_empty() {
                    let done = slot.take().map_or(Ok(()), |s| s.into_inner().finish());
                    done.map_err(std::io::Error::other)?;
                }
                Ok(n)
            }
        }
    }
}

impl Write for RemoteFile {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        match self {
            RemoteFile::Sftp(file) => file.write(buf),
            RemoteFile::Ftp(slot) => slot.as_mut().map_or(Ok(0), |stream| stream.write(buf)),
        }
    }

    fn flush(&mut self) -> std::io::Result<()> {
        match self {
            RemoteFile::Sftp(file) => file.flush(),
            RemoteFile::Ftp(slot) => slot.as_mut().map_or(Ok(()), |stream| stream.flush()),
        }
    }
}

pub struct RemoteSession {
    #[allow(dead_code)]
    pub profile: RemoteProfile,
    link: Link,
}

impl RemoteSession {
    pub fn connect(profile: &RemoteProfile) -> Result<Self> {
        if profile.protocol != Protocol::Sftp {
            return Ok(Self {
                profile: profile.clone(),
                link: Link::Ftp(Mutex::new(ftp::connect(profile)?)),
            });
        }
        let addr = format!("{}:{}", profile.host, profile.port);
        let tcp = TcpStream::connect_timeout(
            &addr.parse().or_else(|_| {
                use std::net::ToSocketAddrs;
                addr.to_socket_addrs()?
                    .next()
                    .ok_or_else(|| anyhow!("Failed to resolve address {}", addr))
            })?,
            Duration::from_secs(10),
        )
        .with_context(|| format!("Failed to connect to {}", addr))?;

        let mut session = Session::new().context("Failed to create SSH session")?;
        session.set_tcp_stream(tcp);
        session.handshake().context("SSH handshake failed")?;

        verify_ssh_host_key(&mut session, profile)?;

        match profile.auth_type {
            AuthMethod::Password => {
                let password = profile
                    .password
                    .as_deref()
                    .ok_or_else(|| anyhow!("Password is required for password authentication"))?;
                session
                    .userauth_password(&profile.username, password)
                    .context("SSH password authentication failed")?;
            }
            AuthMethod::Key => {
                let key_path_str = profile
                    .key_path
                    .as_deref()
                    .ok_or_else(|| anyhow!("Private key path is required"))?;
                let expanded_key_path = if let Some(stripped) = key_path_str.strip_prefix("~/") {
                    if let Some(home) = dirs::home_dir() {
                        home.join(stripped)
                    } else {
                        Path::new(key_path_str).to_path_buf()
                    }
                } else {
                    Path::new(key_path_str).to_path_buf()
                };

                if !expanded_key_path.exists() {
                    return Err(anyhow!(
                        "Private key file not found: {}",
                        expanded_key_path.display()
                    ));
                }

                session
                    .userauth_pubkey_file(
                        &profile.username,
                        None,
                        &expanded_key_path,
                        profile.passphrase.as_deref(),
                    )
                    .with_context(|| {
                        format!(
                            "SSH public key authentication failed for key: {}",
                            expanded_key_path.display()
                        )
                    })?;
            }
            AuthMethod::Agent => {
                let mut agent = session.agent().context("Failed to connect to SSH agent")?;
                agent.connect().context("SSH agent connection failed")?;
                agent
                    .list_identities()
                    .context("Failed to list SSH agent identities")?;
                let mut authed = false;
                for identity in agent.identities()? {
                    if agent.userauth(&profile.username, &identity).is_ok() {
                        authed = true;
                        break;
                    }
                }
                if !authed {
                    return Err(anyhow!(
                        "SSH agent authentication failed for user {}",
                        profile.username
                    ));
                }
            }
        }

        if !session.authenticated() {
            return Err(anyhow!("SSH authentication was not completed successfully"));
        }

        let sftp = session
            .sftp()
            .context("Failed to initialize SFTP subsystem")?;

        Ok(Self {
            profile: profile.clone(),
            link: Link::Sftp {
                _session: session,
                sftp,
            },
        })
    }

    pub fn read_dir(&self, dir: &Path) -> Result<Vec<(PathBuf, RemoteStat)>> {
        match &self.link {
            Link::Sftp { sftp, .. } => Ok(sftp
                .readdir(dir)?
                .into_iter()
                .map(|(path, stat)| (path, stat.into()))
                .collect()),
            Link::Ftp(ftp) => ftp::read_dir(&mut ftp.lock(), dir),
        }
    }

    pub fn stat(&self, path: &Path) -> Result<RemoteStat> {
        match &self.link {
            Link::Sftp { sftp, .. } => Ok(sftp.stat(path)?.into()),
            Link::Ftp(ftp) => ftp::stat(&mut ftp.lock(), path, true),
        }
    }

    pub fn lstat(&self, path: &Path) -> Result<RemoteStat> {
        match &self.link {
            Link::Sftp { sftp, .. } => Ok(sftp.lstat(path)?.into()),
            Link::Ftp(ftp) => ftp::stat(&mut ftp.lock(), path, false),
        }
    }

    pub fn realpath(&self, path: &Path) -> Result<PathBuf> {
        match &self.link {
            Link::Sftp { sftp, .. } => Ok(sftp.realpath(path)?),
            Link::Ftp(_) => Ok(path.to_path_buf()),
        }
    }

    pub fn readlink(&self, path: &Path) -> Result<PathBuf> {
        match &self.link {
            Link::Sftp { sftp, .. } => Ok(sftp.readlink(path)?),
            Link::Ftp(_) => Err(anyhow!("FTP servers do not report link targets")),
        }
    }

    pub fn open(&self, path: &Path) -> Result<RemoteFile> {
        match &self.link {
            Link::Sftp { sftp, .. } => Ok(RemoteFile::Sftp(sftp.open(path)?)),
            Link::Ftp(ftp) => Ok(RemoteFile::Ftp(Some(ftp::Paced::new(
                ftp.lock().retr_as_stream(ftp::text(path))?,
            )))),
        }
    }

    pub fn create(&self, path: &Path) -> Result<RemoteFile> {
        match &self.link {
            Link::Sftp { sftp, .. } => Ok(RemoteFile::Sftp(sftp.create(path)?)),
            Link::Ftp(ftp) => Ok(RemoteFile::Ftp(Some(ftp::Paced::new(
                ftp.lock().put_with_stream(ftp::text(path))?,
            )))),
        }
    }

    pub fn mkdir(&self, path: &Path) -> Result<()> {
        match &self.link {
            Link::Sftp { sftp, .. } => Ok(sftp.mkdir(path, 0o755)?),
            Link::Ftp(ftp) => Ok(ftp.lock().mkdir(ftp::text(path))?),
        }
    }

    pub fn unlink(&self, path: &Path) -> Result<()> {
        match &self.link {
            Link::Sftp { sftp, .. } => Ok(sftp.unlink(path)?),
            Link::Ftp(ftp) => Ok(ftp.lock().rm(ftp::text(path))?),
        }
    }

    pub fn rmdir(&self, path: &Path) -> Result<()> {
        match &self.link {
            Link::Sftp { sftp, .. } => Ok(sftp.rmdir(path)?),
            Link::Ftp(ftp) => Ok(ftp.lock().rmdir(ftp::text(path))?),
        }
    }

    pub fn rename(&self, from: &Path, to: &Path, replace: bool) -> Result<()> {
        match &self.link {
            Link::Sftp { sftp, .. } => {
                let flags = if replace {
                    RenameFlags::OVERWRITE | RenameFlags::ATOMIC | RenameFlags::NATIVE
                } else {
                    RenameFlags::empty()
                };
                Ok(sftp.rename(from, to, Some(flags))?)
            }
            Link::Ftp(ftp) => ftp::rename(&mut ftp.lock(), from, to, replace),
        }
    }
}

pub fn compute_ssh_key_fingerprint(key: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    let mut hasher = Sha256::new();
    hasher.update(key);
    use base64::Engine;
    base64::engine::general_purpose::STANDARD_NO_PAD.encode(hasher.finalize())
}

pub fn verify_ssh_host_key(session: &mut Session, profile: &RemoteProfile) -> Result<()> {
    let (key, key_type) = session
        .host_key()
        .ok_or_else(|| anyhow!("Failed to retrieve host key from remote server"))?;

    let fingerprint = compute_ssh_key_fingerprint(key);

    let mut known_hosts = session
        .known_hosts()
        .context("Failed to init known_hosts manager")?;

    let known_hosts_path = dirs::home_dir().map(|h| h.join(".ssh").join("known_hosts"));
    if let Some(ref kh_path) = known_hosts_path {
        if kh_path.exists() {
            known_hosts
                .read_file(kh_path, ssh2::KnownHostFileKind::OpenSSH)
                .with_context(|| format!("Failed to read known_hosts file at {:?}", kh_path))?;
        }
    }

    let check_res = known_hosts.check_port(&profile.host, profile.port, key);
    match check_res {
        ssh2::CheckResult::Match => {
            if let Some(ref expected) = profile.expected_fingerprint {
                let clean_expected = expected.trim_start_matches("SHA256:").trim();
                if clean_expected != fingerprint {
                    return Err(anyhow!(
                        "Host key fingerprint mismatch for {}:{}. Expected SHA256:{}, got SHA256:{}",
                        profile.host,
                        profile.port,
                        clean_expected,
                        fingerprint
                    ));
                }
            }
            Ok(())
        }
        ssh2::CheckResult::NotFound => {
            match evaluate_unknown_host(
                profile.expected_fingerprint.as_deref(),
                profile.accept_unknown_host == Some(true),
                &fingerprint,
            ) {
                HostTrust::PinnedMismatch => {
                    return Err(anyhow!(
                        "SECURITY WARNING: SSH host key for {}:{} does not match the pinned fingerprint (expected {}, got SHA256:{}). If you intentionally changed the server key, clear or update the pinned fingerprint in the connection settings.",
                        profile.host,
                        profile.port,
                        profile.expected_fingerprint.as_deref().unwrap_or(""),
                        fingerprint
                    ));
                }
                HostTrust::Untrusted => {
                    return Err(anyhow!(
                        "Unknown SSH host key for {}:{} (Fingerprint: SHA256:{}). To connect, verify this host fingerprint and enable 'Accept Unknown Host' or set the expected fingerprint in your connection settings.",
                        profile.host,
                        profile.port,
                        fingerprint
                    ));
                }
                HostTrust::Trusted => {}
            }

            if let Some(ref kh_path) = known_hosts_path {
                if let Some(parent) = kh_path.parent() {
                    std::fs::create_dir_all(parent)?;
                    #[cfg(unix)]
                    {
                        use std::os::unix::fs::PermissionsExt;
                        let _ = std::fs::set_permissions(
                            parent,
                            std::fs::Permissions::from_mode(0o700),
                        );
                    }
                }

                let fmt = match key_type {
                    ssh2::HostKeyType::Rsa => ssh2::KnownHostKeyFormat::SshRsa,
                    ssh2::HostKeyType::Dss => ssh2::KnownHostKeyFormat::SshDss,
                    ssh2::HostKeyType::Ecdsa256 => ssh2::KnownHostKeyFormat::Ecdsa256,
                    ssh2::HostKeyType::Ecdsa384 => ssh2::KnownHostKeyFormat::Ecdsa384,
                    ssh2::HostKeyType::Ecdsa521 => ssh2::KnownHostKeyFormat::Ecdsa521,
                    ssh2::HostKeyType::Ed25519 => ssh2::KnownHostKeyFormat::Ed25519,
                    _ => ssh2::KnownHostKeyFormat::Unknown,
                };

                known_hosts
                    .add(&profile.host, key, &format!("{}:{}", profile.host, profile.port), fmt)
                    .context("Failed to add host key to known_hosts")?;

                known_hosts
                    .write_file(kh_path, ssh2::KnownHostFileKind::OpenSSH)
                    .with_context(|| {
                        format!("Failed to write known_hosts file at {:?}", kh_path)
                    })?;

                #[cfg(unix)]
                {
                    use std::os::unix::fs::PermissionsExt;
                    let _ = std::fs::set_permissions(
                        kh_path,
                        std::fs::Permissions::from_mode(0o600),
                    );
                }
            }

            if profile.expected_fingerprint.is_none() {
                super::profile::pin_fingerprint(&profile.id, &fingerprint).context(
                    "Trusted a new SSH host key but could not persist its fingerprint; refusing to continue so TOFU cannot silently re-accept an unknown key on the next connection",
                )?;
            }
            Ok(())
        }
        ssh2::CheckResult::Mismatch => {
            Err(anyhow!(
                "SECURITY WARNING: Remote host identification has changed for {}:{}! Possible Man-in-the-Middle attack. Remote fingerprint: SHA256:{}",
                profile.host,
                profile.port,
                fingerprint
            ))
        }
        ssh2::CheckResult::Failure => {
            Err(anyhow!(
                "SSH host key verification failed or host key file was invalid for {}:{}",
                profile.host,
                profile.port
            ))
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
enum HostTrust {
    Trusted,
    PinnedMismatch,
    Untrusted,
}

fn evaluate_unknown_host(
    expected_fingerprint: Option<&str>,
    accept_unknown: bool,
    presented: &str,
) -> HostTrust {
    match expected_fingerprint.map(|s| s.trim_start_matches("SHA256:").trim() == presented) {
        Some(true) => HostTrust::Trusted,
        Some(false) => HostTrust::PinnedMismatch,
        None if accept_unknown => HostTrust::Trusted,
        None => HostTrust::Untrusted,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unknown_host_trust_decisions() {
        assert_eq!(evaluate_unknown_host(None, true, "abc"), HostTrust::Trusted);
        assert_eq!(
            evaluate_unknown_host(None, false, "abc"),
            HostTrust::Untrusted
        );
        assert_eq!(
            evaluate_unknown_host(Some("abc"), false, "abc"),
            HostTrust::Trusted
        );
        assert_eq!(
            evaluate_unknown_host(Some("SHA256:abc"), false, "abc"),
            HostTrust::Trusted
        );
        assert_eq!(
            evaluate_unknown_host(Some("abc"), true, "def"),
            HostTrust::PinnedMismatch
        );
    }

    #[test]
    fn test_compute_ssh_key_fingerprint() {
        let dummy_key = b"ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIExampleKey";
        let fp = compute_ssh_key_fingerprint(dummy_key);
        assert!(!fp.is_empty());
        assert_eq!(fp.len(), 43);
    }
}
