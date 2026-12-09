use async_trait::async_trait;
use libunftp::ServerBuilder;
use parking_lot::Mutex;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use suppaftp::rustls::pki_types::CertificateDer;
use suppaftp::rustls::RootCertStore;
use unftp_core::auth::{AuthenticationError, Authenticator, Credentials, Principal};
use unftp_sbe_fs::Filesystem;

use crate::services::remote::profile::{Protocol, RemoteProfile};

pub const USER: &str = "tester";
pub const PASSWORD: &str = "ftp-test-pass";

static TRUSTED: Mutex<Vec<Vec<u8>>> = Mutex::new(Vec::new());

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
        if username == USER && creds.password.as_deref() == Some(PASSWORD) {
            Ok(Principal {
                username: username.to_string(),
            })
        } else {
            Err(AuthenticationError::BadPassword)
        }
    }
}

pub struct FtpServer {
    pub profile: RemoteProfile,
    pub served: PathBuf,
    pub cert: Option<Vec<u8>>,
    _runtime: tokio::runtime::Runtime,
}

pub fn start(dir: &Path, tls: bool) -> FtpServer {
    let served = dir.join("served");
    std::fs::create_dir_all(&served).unwrap();
    let root = served.clone();
    let mut builder = ServerBuilder::with_authenticator(
        Box::new(move || Filesystem::new(root.clone()).unwrap()),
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
    runtime.spawn(async move {
        let listener = tokio::net::TcpListener::from_std(listener).unwrap();
        let _ = server.listen_with_listener(listener).await;
    });
    let profile = RemoteProfile {
        id: format!("ftp-test-{port}"),
        name: "FTP test server".into(),
        protocol: if tls { Protocol::Ftps } else { Protocol::Ftp },
        host: "127.0.0.1".into(),
        port,
        username: USER.into(),
        password: Some(PASSWORD.into()),
        ..RemoteProfile::default()
    };
    FtpServer {
        profile,
        served,
        cert,
        _runtime: runtime,
    }
}
