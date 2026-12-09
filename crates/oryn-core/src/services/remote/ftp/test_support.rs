use async_trait::async_trait;
use libunftp::ServerBuilder;
use parking_lot::Mutex;
use std::cell::Cell;
use std::fmt::Debug;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::Arc;
use std::task::{Context, Poll};
use std::time::Duration;
use suppaftp::rustls::pki_types::CertificateDer;
use suppaftp::rustls::RootCertStore;
use tokio::io::{AsyncRead, ReadBuf};
use unftp_core::auth::{AuthenticationError, Authenticator, Credentials, DefaultUser, Principal};
use unftp_core::storage::{Fileinfo, Result as StorageResult, StorageBackend};
use unftp_sbe_fs::{Filesystem, Meta};

use crate::services::remote::profile::{Protocol, RemoteProfile};

pub const USER: &str = "tester";
pub fn password() -> &'static str {
    static MADE: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    MADE.get_or_init(crate::services::remote::profile::new_id)
}

pub fn wrong_password() -> String {
    format!("{}-wrong", password())
}

static TRUSTED: Mutex<Vec<Vec<u8>>> = Mutex::new(Vec::new());

thread_local! {
    static TIMEOUT: Cell<Option<Duration>> = const { Cell::new(None) };
    static LIST_LIMITS: Cell<Option<(usize, u64)>> = const { Cell::new(None) };
}

pub fn set_timeout(timeout: Duration) {
    TIMEOUT.set(Some(timeout));
}

pub(super) fn timeout() -> Option<Duration> {
    TIMEOUT.get()
}

pub fn set_list_limits(lines: usize, bytes: u64) {
    LIST_LIMITS.set(Some((lines, bytes)));
}

pub(super) fn list_limits() -> Option<(usize, u64)> {
    LIST_LIMITS.get()
}

pub fn trust(der: &[u8]) {
    TRUSTED.lock().push(der.to_vec());
}

pub(super) fn add_trusted(roots: &mut RootCertStore) {
    for der in TRUSTED.lock().iter() {
        let _ = roots.add(CertificateDer::from(der.clone()));
    }
}

#[derive(Debug)]
struct OneUser;

#[async_trait]
impl Authenticator for OneUser {
    async fn authenticate(
        &self,
        username: &str,
        creds: &Credentials,
    ) -> Result<Principal, AuthenticationError> {
        if username == USER && creds.password.as_deref() == Some(password()) {
            Ok(Principal {
                username: username.to_string(),
            })
        } else {
            Err(AuthenticationError::BadPassword)
        }
    }
}

struct Cut {
    inner: Box<dyn AsyncRead + Send + Sync + Unpin>,
    left: u64,
}

impl AsyncRead for Cut {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<std::io::Result<()>> {
        if self.left == 0 {
            return Poll::Ready(Err(std::io::Error::other("the disk failed")));
        }
        let room = buf.remaining().min(self.left as usize);
        let mut part = ReadBuf::new(&mut buf.initialize_unfilled()[..room]);
        let polled = Pin::new(&mut self.inner).poll_read(cx, &mut part);
        let got = part.filled().len();
        buf.advance(got);
        self.left -= got as u64;
        polled
    }
}

#[derive(Debug)]
struct Store {
    fs: Filesystem,
    cut_after: Option<u64>,
}

#[async_trait]
impl StorageBackend<DefaultUser> for Store {
    type Metadata = Meta;

    async fn metadata<P: AsRef<Path> + Send + Debug>(
        &self,
        user: &DefaultUser,
        path: P,
    ) -> StorageResult<Meta> {
        self.fs.metadata(user, path).await
    }

    async fn list<P: AsRef<Path> + Send + Debug>(
        &self,
        user: &DefaultUser,
        path: P,
    ) -> StorageResult<Vec<Fileinfo<PathBuf, Meta>>> {
        self.fs.list(user, path).await
    }

    async fn get<P: AsRef<Path> + Send + Debug>(
        &self,
        user: &DefaultUser,
        path: P,
        start_pos: u64,
    ) -> StorageResult<Box<dyn AsyncRead + Send + Sync + Unpin>> {
        let inner = self.fs.get(user, path, start_pos).await?;
        Ok(match self.cut_after {
            Some(left) => Box::new(Cut { inner, left }),
            None => inner,
        })
    }

    async fn put<P: AsRef<Path> + Send + Debug, R: AsyncRead + Send + Sync + Unpin + 'static>(
        &self,
        user: &DefaultUser,
        input: R,
        path: P,
        start_pos: u64,
    ) -> StorageResult<u64> {
        self.fs.put(user, input, path, start_pos).await
    }

    async fn del<P: AsRef<Path> + Send + Debug>(
        &self,
        user: &DefaultUser,
        path: P,
    ) -> StorageResult<()> {
        self.fs.del(user, path).await
    }

    async fn mkd<P: AsRef<Path> + Send + Debug>(
        &self,
        user: &DefaultUser,
        path: P,
    ) -> StorageResult<()> {
        self.fs.mkd(user, path).await
    }

    async fn rename<P: AsRef<Path> + Send + Debug>(
        &self,
        user: &DefaultUser,
        from: P,
        to: P,
    ) -> StorageResult<()> {
        self.fs.rename(user, from, to).await
    }

    async fn rmd<P: AsRef<Path> + Send + Debug>(
        &self,
        user: &DefaultUser,
        path: P,
    ) -> StorageResult<()> {
        self.fs.rmd(user, path).await
    }

    async fn cwd<P: AsRef<Path> + Send + Debug>(
        &self,
        user: &DefaultUser,
        path: P,
    ) -> StorageResult<()> {
        self.fs.cwd(user, path).await
    }
}

pub struct FtpServer {
    pub profile: RemoteProfile,
    pub served: PathBuf,
    pub cert: Option<Vec<u8>>,
    _runtime: tokio::runtime::Runtime,
}

pub fn start(dir: &Path, tls: bool) -> FtpServer {
    launch(dir, tls, None)
}

pub fn start_cutting_downloads(dir: &Path, after: u64) -> FtpServer {
    launch(dir, false, Some(after))
}

fn launch(dir: &Path, tls: bool, cut_after: Option<u64>) -> FtpServer {
    let served = dir.join("served");
    std::fs::create_dir_all(&served).unwrap();
    let root = served.clone();
    let mut builder = ServerBuilder::with_authenticator(
        Box::new(move || Store {
            fs: Filesystem::new(root.clone()).unwrap(),
            cut_after,
        }),
        Arc::new(OneUser),
    )
    .greeting("oryn test server");
    let mut cert = None;
    if tls {
        let made = rcgen::generate_simple_self_signed(vec!["127.0.0.1".into(), "localhost".into()])
            .unwrap();
        let cert_file = dir.join("cert.pem");
        let key_file = dir.join("key.pem");
        std::fs::write(&cert_file, made.cert.pem()).unwrap();
        std::fs::write(&key_file, made.signing_key.serialize_pem()).unwrap();
        cert = Some(made.cert.der().to_vec());
        builder = builder.ftps(cert_file, key_file);
    }
    let server = builder.build().unwrap();
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .unwrap();
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    listener.set_nonblocking(true).unwrap();
    let entered = runtime.enter();
    let listener = tokio::net::TcpListener::from_std(listener).unwrap();
    runtime.spawn(server.listen_with_listener(listener));
    drop(entered);
    let profile = RemoteProfile {
        id: format!("ftp-test-{port}"),
        name: "FTP test server".into(),
        protocol: if tls { Protocol::Ftps } else { Protocol::Ftp },
        host: "127.0.0.1".into(),
        port,
        username: USER.into(),
        password: Some(password().into()),
        ..RemoteProfile::default()
    };
    FtpServer {
        profile,
        served,
        cert,
        _runtime: runtime,
    }
}
