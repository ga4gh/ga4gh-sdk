//! Live TLS fixture shared by SDK, CLI and installed-Python boundary checks.
//! Each endpoint derives the exporter from its own rustls connection. Test keys
//! are generated in memory; no private keys or evidence are written to disk.
#![allow(dead_code)]

#[path = "../../src/session_errors.rs"]
pub mod session_binding;
use ga4gh_sdk::utils::{configuration::Configuration, extension_manager::ExtensionManager};
use ring::signature::KeyPair;
use serde_json::{json, Value};
#[path = "binding_fixture.rs"]
mod fixture;
use fixture::BindingContext;
use sha2::{Digest, Sha256};
use std::sync::{Arc, Mutex};
use tokio::{
    io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader},
    net::{TcpListener, TcpStream},
    sync::Notify,
};

#[derive(Clone, Copy)]
pub enum Mode {
    Good,
    Rejected,
    InvalidSignature,
    Malformed,
    Missing,
    Downgrade,
    Replay,
    RelayExporter,
    Stall,
    LoseAck,
    BodyStall,
    BodyBarrier,
    BodyTruncated,
    Redirect,
    Oversized,
}

#[derive(Clone)]
pub struct Observed {
    pub connection: usize,
    pub path: String,
    pub headers: String,
    pub body: Vec<u8>,
}

pub struct Peer {
    _directory: tempfile::TempDir,
    pub accepted_connections: Arc<std::sync::atomic::AtomicUsize>,
    pub config: Configuration,
    pub observations: Arc<Mutex<Vec<Observed>>>,
    pub bootstrapped: Arc<Notify>,
    pub closed: Arc<Notify>,
    pub body_release: Arc<Notify>,
    server: tokio::task::JoinHandle<()>,
}
impl Drop for Peer {
    fn drop(&mut self) {
        self.server.abort();
    }
}

impl Peer {
    pub async fn start(mode: Mode) -> Self {
        Self::with_tls(mode, false, false).await
    }

    pub async fn with_tls(mode: Mode, tls12: bool, no_alpn: bool) -> Self {
        Self::with_host(mode, tls12, no_alpn, "localhost").await
    }

    pub async fn with_host(mode: Mode, tls12: bool, no_alpn: bool, host: &str) -> Self {
        let name = host.trim_matches(['[', ']']);
        let cert = rcgen::generate_simple_self_signed(vec![name.into()]).unwrap();
        let certificate = cert.cert.der().clone();
        let certificate_hash: [u8; 32] = Sha256::digest(certificate.as_ref()).into();
        let key =
            rustls::pki_types::PrivatePkcs8KeyDer::from(cert.signing_key.serialize_der()).into();
        let protocols = if tls12 {
            vec![&rustls::version::TLS12]
        } else {
            vec![&rustls::version::TLS13]
        };
        let mut tls = rustls::ServerConfig::builder_with_provider(Arc::new(
            rustls::crypto::ring::default_provider(),
        ))
        .with_protocol_versions(&protocols)
        .unwrap()
        .with_no_client_auth()
        .with_single_cert(vec![certificate], key)
        .unwrap();
        if !no_alpn {
            tls.alpn_protocols = vec![b"http/1.1".to_vec()];
        }
        let acceptor = tokio_rustls::TlsAcceptor::from(Arc::new(tls));
        let signing_key = Arc::new(
            ring::signature::Ed25519KeyPair::from_pkcs8(
                ring::signature::Ed25519KeyPair::generate_pkcs8(&ring::rand::SystemRandom::new())
                    .unwrap()
                    .as_ref(),
            )
            .unwrap(),
        );
        let bind_host = if host == "localhost" {
            "127.0.0.1"
        } else {
            name
        };
        let listener = TcpListener::bind((bind_host, 0)).await.unwrap();
        let origin = format!("https://{host}:{}", listener.local_addr().unwrap().port());
        let mut config = Configuration::new(format!("{origin}/api/").parse().unwrap());
        config.bearer_access_token = Some("SECRET-SERVICE-TOKEN".into());
        let directory = tempfile::tempdir().unwrap();
        let registry = directory.path().join("extensions.json");
        let mut manager = ExtensionManager::open(&registry).unwrap();
        let manifest = std::env::var_os("GA4GH_CONFIDO_MANIFEST")
            .map(std::path::PathBuf::from)
            .unwrap_or_else(|| {
                std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                    .join("../../target/confido-package/manifest.json")
            });
        manager.add_extension(manifest).await.unwrap();
        manager.enable_extension("confido").unwrap();
        config.extension_registry = Some(registry);
        config.extra.insert("extensions".into(), json!([{
            "name":"confido", "required":true,
            "capabilities":{(ga4gh_extension_protocol::connection::CAPABILITY):[1]},
            "configuration":{"session_binding":{
                "bootstrap_path":"attest",
                "verification_key": signing_key.public_key().as_ref(), "root_certificate_pem": cert.cert.pem()
            }}
        }]));
        let observations = Arc::new(Mutex::new(Vec::new()));
        let accepted_connections = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let bootstrapped = Arc::new(Notify::new());
        let closed = Arc::new(Notify::new());
        let body_release = Arc::new(Notify::new());
        let saved = Arc::new(Mutex::new(None::<Vec<u8>>));
        let server = {
            let observations = observations.clone();
            let accepted_connections = accepted_connections.clone();
            let bootstrapped = bootstrapped.clone();
            let closed = closed.clone();
            let body_release = body_release.clone();
            tokio::spawn(async move {
                let mut tasks = tokio::task::JoinSet::new();
                let mut connection = 0;
                loop {
                    let (tcp, _) = listener.accept().await.unwrap();
                    accepted_connections.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                    connection += 1;
                    let acceptor = acceptor.clone();
                    let signing_key = signing_key.clone();
                    let observations = observations.clone();
                    let bootstrapped = bootstrapped.clone();
                    let closed = closed.clone();
                    let saved = saved.clone();
                    let origin = origin.clone();
                    let body_release = body_release.clone();
                    tasks.spawn(async move {
                        if let Ok(socket) = acceptor.accept(tcp).await {
                            serve(
                                socket,
                                connection,
                                mode,
                                &origin,
                                certificate_hash,
                                signing_key,
                                saved,
                                observations,
                                bootstrapped,
                                body_release,
                            )
                            .await;
                        }
                        closed.notify_one();
                    });
                }
            })
        };
        Self {
            _directory: directory,
            accepted_connections,
            config,
            observations,
            bootstrapped,
            closed,
            body_release,
            server,
        }
    }

    pub fn protected_count(&self) -> usize {
        self.observations
            .lock()
            .unwrap()
            .iter()
            .filter(|o| o.path != "/api/attest")
            .count()
    }
}

async fn read_request(
    socket: &mut BufReader<tokio_rustls::server::TlsStream<TcpStream>>,
    connection: usize,
) -> Option<Observed> {
    let mut headers = String::new();
    while !headers.ends_with("\r\n\r\n") {
        if socket.read_line(&mut headers).await.ok()? == 0 {
            return None;
        }
        assert!(headers.len() < 16 * 1024);
    }
    let path = headers.split_whitespace().nth(1)?.to_owned();
    let len = headers
        .lines()
        .find_map(|line| {
            line.to_ascii_lowercase()
                .strip_prefix("content-length:")
                .map(|s| s.trim().parse::<usize>().unwrap())
        })
        .unwrap_or(0);
    assert!(len < 64 * 1024);
    let mut body = vec![0; len];
    socket.read_exact(&mut body).await.ok()?;
    Some(Observed {
        connection,
        path,
        headers,
        body,
    })
}

#[allow(clippy::too_many_arguments)]
async fn serve(
    socket: tokio_rustls::server::TlsStream<TcpStream>,
    connection: usize,
    mode: Mode,
    origin: &str,
    certificate_hash: [u8; 32],
    key: Arc<ring::signature::Ed25519KeyPair>,
    saved: Arc<Mutex<Option<Vec<u8>>>>,
    observations: Arc<Mutex<Vec<Observed>>>,
    bootstrapped: Arc<Notify>,
    body_release: Arc<Notify>,
) {
    let mut socket = BufReader::new(socket);
    assert_eq!(
        socket.get_ref().get_ref().1.handshake_kind(),
        Some(rustls::HandshakeKind::Full)
    );
    let Some(request) = read_request(&mut socket, connection).await else {
        return;
    };
    // Record before assertions: a forbidden request must remain observable even
    // if its presence violates the fixture's expected bootstrap protocol.
    observations.lock().unwrap().push(request.clone());
    assert_eq!(request.path, "/api/attest");
    assert!(!request
        .headers
        .to_ascii_lowercase()
        .contains("authorization"));
    assert!(!request.body.windows(6).any(|part| part == b"SECRET"));
    let bootstrap: Value = serde_json::from_slice(&request.body).unwrap();
    assert_eq!(bootstrap.as_object().unwrap().len(), 2);
    assert_eq!(bootstrap["profile"], fixture::PROFILE);
    let challenge: [u8; 32] = serde_json::from_value(bootstrap["challenge"].clone()).unwrap();
    // Derived independently from the server's connection, never from an exporter
    // or commitment supplied by the client. Role/origin/profile encoding is v1.
    let context = serde_json::to_vec(&(fixture::PROFILE, "server", origin, challenge)).unwrap();
    let exporter = socket
        .get_ref()
        .get_ref()
        .1
        .export_keying_material([0; 32], fixture::EXPORTER_LABEL.as_bytes(), Some(&context))
        .unwrap();
    let exporter = if matches!(mode, Mode::RelayExporter) {
        // Use A's actual exporter with B's fresh challenge and the same peer
        // identity. This isolates exporter binding from challenge freshness.
        let mut saved = saved.lock().unwrap();
        match saved.as_ref() {
            Some(previous) => previous.as_slice().try_into().unwrap(),
            None => {
                *saved = Some(exporter.to_vec());
                exporter
            }
        }
    } else {
        exporter
    };
    let binding = fixture::commitment(&BindingContext {
        challenge,
        exporter,
        peer_certificate_sha256: certificate_hash,
    });
    let approved = !matches!(mode, Mode::Rejected);
    let mut signature = key
        .sign(&fixture::signing_input(&binding, approved))
        .as_ref()
        .to_vec();
    if matches!(mode, Mode::InvalidSignature) {
        signature[0] ^= 1;
    }
    let mut evidence = serde_json::to_vec(&json!({"profile": fixture::PROFILE, "binding":binding,"approved":approved,"signature":signature})).unwrap();
    match mode {
        Mode::Replay => {
            let mut saved = saved.lock().unwrap();
            if let Some(previous) = saved.as_ref() {
                evidence = previous.clone();
            } else {
                *saved = Some(evidence.clone());
            }
        }
        Mode::Malformed => evidence = b"{bad".to_vec(),
        Mode::Downgrade => {
            let mut value: Value = serde_json::from_slice(&evidence).unwrap();
            value["profile"] = json!("weaker-v0");
            evidence = serde_json::to_vec(&value).unwrap();
        }
        Mode::Oversized => evidence = vec![b'x'; 65537],
        _ => {}
    }
    bootstrapped.notify_one();
    if matches!(mode, Mode::Stall) {
        // Continue reading so a forbidden protected request is observable while
        // the client waits, times out or cancels. EOF establishes socket cleanup.
        if let Some(request) = read_request(&mut socket, connection).await {
            observations.lock().unwrap().push(request);
        }
        return;
    }
    let status = if matches!(mode, Mode::Missing) {
        "404 Not Found"
    } else {
        "200 OK"
    };
    let head = format!(
        "HTTP/1.1 {status}\r\nContent-Length: {}\r\nContent-Type: application/json\r\n\r\n",
        evidence.len()
    );
    if socket.write_all(head.as_bytes()).await.is_err()
        || socket.write_all(&evidence).await.is_err()
        || socket.flush().await.is_err()
    {
        return;
    }
    while let Some(request) = read_request(&mut socket, connection).await {
        observations.lock().unwrap().push(request);
        if matches!(mode, Mode::LoseAck) {
            return;
        }
        if matches!(mode, Mode::BodyStall | Mode::BodyBarrier) {
            if socket
                .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 12\r\n\r\n")
                .await
                .is_err()
                || socket.flush().await.is_err()
            {
                return;
            }
            if matches!(mode, Mode::BodyBarrier) {
                body_release.notified().await;
                if socket.write_all(b"fixture-body").await.is_err() || socket.flush().await.is_err()
                {
                    return;
                }
            }
            let _ = read_request(&mut socket, connection).await;
            return;
        }
        let body = br#"{"id":"fixture","name":"fixture","type":{"group":"org.ga4gh","artifact":"tes","version":"1.1.0"},"organization":{"name":"test","url":"https://example.org"},"version":"1"}"#;
        let status = if matches!(mode, Mode::Redirect) {
            "307 Temporary Redirect\r\nLocation: https://example.org/stolen"
        } else {
            "200 OK"
        };
        let head = format!(
            "HTTP/1.1 {status}\r\nContent-Length: {}\r\nContent-Type: application/json\r\n\r\n",
            body.len()
                + if matches!(mode, Mode::BodyTruncated) {
                    10
                } else {
                    0
                }
        );
        if socket.write_all(head.as_bytes()).await.is_err()
            || socket.write_all(body).await.is_err()
            || socket.flush().await.is_err()
        {
            return;
        }
        if matches!(mode, Mode::BodyTruncated) {
            return;
        }
    }
}

/// Obtain a native plan through the same public SDK loader as the transport.
pub fn prepare_plan(config: &Configuration) -> ga4gh_extension_protocol::connection::Plan {
    let manager = ExtensionManager::open(config.extension_registry.as_ref().unwrap()).unwrap();
    let resolved = manager
        .resolve(
            "confido",
            None,
            None,
            &[(
                ga4gh_extension_protocol::connection::CAPABILITY.into(),
                vec![1],
            )]
            .into(),
        )
        .unwrap();
    let bytes = serde_json::to_vec(&config.extra["extensions"][0]["configuration"]).unwrap();
    let instance = unsafe { manager.create_instance(&resolved, &bytes) }.unwrap();
    let input = serde_json::to_vec(&ga4gh_extension_protocol::connection::Prepare {
        origin: config.base_path.origin().ascii_serialization(),
    })
    .unwrap();
    let output = instance
        .invoke(
            ga4gh_extension_protocol::connection::CAPABILITY,
            ga4gh_extension_protocol::connection::PREPARE,
            &input,
        )
        .unwrap();
    serde_json::from_slice(&output).unwrap()
}
