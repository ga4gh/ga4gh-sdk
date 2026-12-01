//! Own one TLS socket from bootstrap through protected response consumption.

use super::{Complete, ConnectionError as Failure, Policy, Prepare};
use crate::utils::{configuration::Configuration, transport::Transport};
use ga4gh_extension_protocol::connection::MAX_BOOTSTRAP;
use http_body_util::BodyExt;
use reqwest::ResponseBuilderExt;
use rustls::pki_types::pem::PemObject;
use std::{
    future::Ready,
    sync::atomic::{AtomicBool, Ordering},
    task::{Context, Poll},
};
use tokio::net::TcpStream;
use tokio_util::task::AbortOnDropHandle;

/// Keep builders scoped to their SDK transport. A foreign builder's client may
/// carry proxy/TLS/default-header policy that this backend cannot preserve.
/// The marker lives in HTTP extensions and is never serialized onto the wire.
#[derive(Clone, Default)]
pub(crate) struct RequestOwner(std::sync::Arc<()>);
impl RequestOwner {
    pub(crate) fn bind(
        &self,
        builder: reqwest::RequestBuilder,
    ) -> crate::Result<reqwest::RequestBuilder> {
        let (client, request) = builder.build_split();
        let mut request: http::Request<reqwest::Body> = request?.try_into()?;
        request.extensions_mut().insert(self.clone());
        Ok(reqwest::RequestBuilder::from_parts(
            client,
            request.try_into()?,
        ))
    }

    pub(crate) fn check(&self, request: reqwest::Request) -> crate::Result<reqwest::Request> {
        let mut request: http::Request<reqwest::Body> = request.try_into()?;
        let owner = request.extensions_mut().remove::<Self>();
        if !owner.is_some_and(|owner| std::sync::Arc::ptr_eq(&self.0, &owner.0)) {
            return Err(crate::Error::other(Failure::Unsupported));
        }
        Ok(request.try_into()?)
    }
}

/// Prevent raw reqwest builders and `client()` clones from bypassing admission.
/// Reqwest has no public socket/exporter ownership API; only `Transport` dispatch
/// uses the rustls/hyper path below. Never poll or call the wrapped connector.
#[derive(Clone, Copy)]
pub(crate) struct RejectConnections;
impl<S> tower::Layer<S> for RejectConnections {
    type Service = RejectedConnector<S>;
    fn layer(&self, inner: S) -> Self::Service {
        RejectedConnector(inner)
    }
}
#[derive(Clone)]
pub(crate) struct RejectedConnector<S>(S);
impl<S, R> tower::Service<R> for RejectedConnector<S>
where
    S: tower::Service<R>,
{
    type Response = S::Response;
    type Error = crate::error::BoxError;
    type Future = Ready<Result<Self::Response, Self::Error>>;
    fn poll_ready(&mut self, _: &mut Context<'_>) -> Poll<Result<(), Self::Error>> {
        Poll::Ready(Ok(()))
    }
    fn call(&mut self, _: R) -> Self::Future {
        std::future::ready(Err(Failure::Unsupported.into()))
    }
}

/// An I/O failure once a protected request may have begun. Reconcile submissions
/// before trying again. The transport never automatically replays them.
#[derive(thiserror::Error)]
#[error("protected HTTP request failed after dispatch")]
pub struct ProtectedRequestError(#[source] pub(super) crate::error::BoxError);
impl std::fmt::Debug for ProtectedRequestError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        std::fmt::Display::fmt(self, f)
    }
}

pub(crate) async fn send(
    transport: &Transport,
    policy: &Policy,
    request: reqwest::Request,
    sent: Option<&AtomicBool>,
) -> crate::Result<reqwest::Response> {
    let local_sent = AtomicBool::new(false);
    let sent = sent.unwrap_or(&local_sent);
    let config = transport.configuration();
    let budget = request
        .timeout()
        .copied()
        .unwrap_or(config.timeouts.request);
    let request_deadline = crate::utils::operation::Operation::new(budget).deadline;
    let deadline = crate::utils::operation::current_deadline()
        .map_or(request_deadline, |operation| {
            operation.min(request_deadline)
        });
    match tokio::time::timeout_at(
        deadline,
        exchange(transport, policy, request, sent, deadline),
    )
    .await
    {
        Ok(result) => result,
        Err(error) if sent.load(Ordering::SeqCst) => {
            Err(crate::Error::other(ProtectedRequestError(error.into())))
        }
        Err(_) => Err(crate::Error::other(Failure::Timeout)),
    }
}

async fn exchange(
    transport: &Transport,
    policy: &Policy,
    mut request: reqwest::Request,
    sent: &AtomicBool,
    deadline: tokio::time::Instant,
) -> crate::Result<reqwest::Response> {
    let config: &Configuration = transport.configuration();
    let url = request.url();
    let base = transport.endpoint("")?;
    if url.scheme() != "https"
        || url.origin() != base.origin()
        || !url.path().starts_with(base.path())
        || !url.username().is_empty()
        || url.password().is_some()
        || url.fragment().is_some()
        || request.version() != http::Version::HTTP_11
        || request.headers().contains_key(http::header::UPGRADE)
        || request
            .headers()
            .contains_key(http::header::PROXY_AUTHORIZATION)
    {
        return Err(crate::Error::other(Failure::Unsupported));
    }
    let hook = policy.activate().await.map_err(crate::Error::other)?;
    let plan = hook
        .prepare(Prepare {
            origin: request.url().origin().ascii_serialization(),
        })
        .await
        .map_err(crate::Error::other)?;
    if !plan.exporter.label.starts_with("EXPORTER-")
        // TLS 1.3's uint8 label length includes the six-byte "tls13 " prefix.
        || plan.exporter.label.len() > 249
        || !plan.exporter.label.bytes().all(|byte| (0x20..=0x7e).contains(&byte))
        || plan.exporter.length == 0
        || plan.exporter.length > 1024
        || plan.exporter.context.len() > 65536
        || plan.state.len() > 65536
        || plan.bootstrap.body.len() > MAX_BOOTSTRAP
    {
        return Err(crate::Error::other(Failure::Protocol));
    }
    let bootstrap = transport.endpoint(&plan.bootstrap.path)?;
    if bootstrap.fragment().is_some() {
        return Err(crate::Error::other(Failure::Protocol));
    }
    let content_type = http::HeaderValue::from_str(&plan.bootstrap.content_type)
        .map_err(|_| crate::Error::other(Failure::Protocol))?;
    let mut roots = rustls::RootCertStore::empty();
    if let Some(pem) = &plan.root_certificate_pem {
        if pem.len() > 128 * 1024 {
            return Err(crate::Error::other(Failure::Protocol));
        }
        for cert in rustls::pki_types::CertificateDer::pem_slice_iter(pem.as_bytes()) {
            roots
                .add(cert.map_err(|_| crate::Error::other(Failure::Configuration))?)
                .map_err(|_| crate::Error::other(Failure::Configuration))?;
        }
    } else {
        // Native trust-store access may block on disk or an OS service. Keep it
        // off the executor, under the same bounded blocking-work limit.
        roots = super::blocking(|| {
            let mut roots = rustls::RootCertStore::empty();
            for cert in rustls_native_certs::load_native_certs().certs {
                roots.add(cert).map_err(|_| Failure::Configuration)?;
            }
            Ok(roots)
        })
        .await
        .map_err(crate::Error::other)?;
    }
    if roots.is_empty() {
        return Err(crate::Error::other(Failure::Configuration));
    }
    let host = match url
        .host()
        .ok_or_else(|| crate::Error::other(Failure::Configuration))?
    {
        url::Host::Domain(name) => name.to_owned(),
        url::Host::Ipv4(address) => address.to_string(),
        url::Host::Ipv6(address) => address.to_string(),
    };
    let port = url
        .port_or_known_default()
        .ok_or_else(|| crate::Error::other(Failure::Configuration))?;
    let authority = url[url::Position::BeforeHost..url::Position::AfterPort].to_owned();
    let server_name = rustls::pki_types::ServerName::try_from(host.clone())
        .map_err(|_| crate::Error::other(Failure::Configuration))?;
    let provider = std::sync::Arc::new(rustls::crypto::ring::default_provider());
    let mut tls_config = rustls::ClientConfig::builder_with_provider(provider)
        .with_protocol_versions(&[&rustls::version::TLS13])
        .map_err(|_| crate::Error::other(Failure::Unsupported))?
        .with_root_certificates(roots)
        .with_no_client_auth();
    tls_config.alpn_protocols = vec![b"http/1.1".to_vec()];
    tls_config.resumption = rustls::client::Resumption::disabled();
    tls_config.enable_early_data = false;
    let socket = tokio::time::timeout(config.timeouts.connect, async {
        let tcp = TcpStream::connect((host.as_str(), port)).await?;
        tokio_rustls::TlsConnector::from(std::sync::Arc::new(tls_config))
            .connect(server_name, tcp)
            .await
    })
    .await
    .map_err(|_| crate::Error::other(Failure::Timeout))?
    .map_err(|error| crate::Error::other(Failure::Tls(error)))?;
    let tls = socket.get_ref().1;
    if tls.protocol_version() != Some(rustls::ProtocolVersion::TLSv1_3)
        || tls.alpn_protocol() != Some(b"http/1.1")
        || tls.handshake_kind() != Some(rustls::HandshakeKind::Full)
    {
        return Err(crate::Error::other(Failure::Unsupported));
    }
    let exporter = tls
        .export_keying_material(
            vec![0; plan.exporter.length],
            plan.exporter.label.as_bytes(),
            Some(&plan.exporter.context),
        )
        .map_err(|error| crate::Error::other(Failure::Technical(error.into())))?;
    let certificate = tls
        .peer_certificates()
        .and_then(|chain| chain.first())
        .ok_or_else(|| {
            crate::Error::other(Failure::Tls(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "missing authenticated peer certificate",
            )))
        })?
        .as_ref()
        .to_vec();
    let (mut sender, connection) = hyper::client::conn::http1::handshake::<_, reqwest::Body>(
        hyper_util::rt::TokioIo::new(socket),
    )
    .await
    .map_err(|error| crate::Error::other(Failure::Technical(error.into())))?;
    // This guard aborts the driver on verification error, timeout, cancellation,
    // dropped request future or dropped response. No socket is returned to a pool.
    let driver = AbortOnDropHandle::new(tokio::spawn(async move {
        let _ = connection.await;
    }));
    let bootstrap_request = http::Request::builder()
        .method("POST")
        .uri(&bootstrap[url::Position::BeforePath..url::Position::AfterQuery])
        .header(http::header::HOST, &authority)
        .header(http::header::CONTENT_TYPE, content_type)
        .body(reqwest::Body::from(plan.bootstrap.body))
        .map_err(|_| crate::Error::other(Failure::Configuration))?;
    let response = sender
        .send_request(bootstrap_request)
        .await
        .map_err(|error| crate::Error::other(Failure::Technical(error.into())))?;
    let status = response.status().as_u16();
    let mut incoming = response.into_body();
    let mut body = Vec::new();
    while let Some(frame) = incoming.frame().await {
        let frame = frame.map_err(|error| crate::Error::other(Failure::Technical(error.into())))?;
        if let Ok(data) = frame.into_data() {
            if data.len() > MAX_BOOTSTRAP.saturating_sub(body.len()) {
                return Err(crate::Error::other(Failure::Protocol));
            }
            body.extend_from_slice(&data);
        }
    }
    let decision = hook
        .complete(Complete {
            state: plan.state,
            exporter,
            peer_certificate_der: certificate,
            status,
            body,
        })
        .await
        .map_err(crate::Error::other)?;
    if !decision.allow {
        return Err(crate::Error::other(Failure::Denied));
    }
    sender
        .ready()
        .await
        .map_err(|error| crate::Error::other(Failure::Technical(error.into())))?;
    let uri = &request.url()[url::Position::BeforePath..url::Position::AfterQuery];
    let mut protected = http::Request::builder()
        .method(request.method().clone())
        .uri(uri)
        .body(
            request
                .body_mut()
                .take()
                .unwrap_or_else(|| reqwest::Body::from(Vec::new())),
        )
        .map_err(|_| crate::Error::other(Failure::Configuration))?;
    *protected.headers_mut() = request.headers().clone();
    protected.headers_mut().insert(
        http::header::HOST,
        authority
            .parse()
            .map_err(|_| crate::Error::other(Failure::Configuration))?,
    );
    // Timeout polls a ready inner future first. A native decision that becomes
    // ready after expiry must never cross the protected-dispatch boundary.
    if tokio::time::Instant::now() >= deadline {
        return Err(crate::Error::other(Failure::Timeout));
    }
    sent.store(true, Ordering::SeqCst);
    let response = sender
        .send_request(protected)
        .await
        .map_err(|error| crate::Error::other(ProtectedRequestError(error.into())))?;
    let (parts, incoming) = response.into_parts();
    let response_url = request.url().clone();
    // Retain ownership and the original request deadline through body streaming.
    let stream = futures_util::stream::unfold(
        (incoming, driver, false),
        move |(mut body, driver, done)| async move {
            if done {
                return None;
            }
            loop {
                let error: crate::error::BoxError =
                    match tokio::time::timeout_at(deadline, body.frame()).await {
                        // Ready buffered frames can beat timeout's timer poll.
                        // Check before accepting bytes or end-of-stream too.
                        _ if tokio::time::Instant::now() >= deadline => std::io::Error::new(
                            std::io::ErrorKind::TimedOut,
                            "request deadline exceeded",
                        )
                        .into(),
                        Ok(Some(Ok(frame))) => {
                            if let Ok(data) = frame.into_data() {
                                return Some((
                                    Ok::<_, ProtectedRequestError>(data),
                                    (body, driver, false),
                                ));
                            }
                            continue;
                        }
                        Ok(None) => return None,
                        Ok(Some(Err(error))) => error.into(),
                        Err(error) => error.into(),
                    };
                driver.abort();
                return Some((Err(ProtectedRequestError(error)), (body, driver, true)));
            }
        },
    );
    let mut response = http::Response::builder()
        .status(parts.status)
        .version(parts.version)
        .url(response_url)
        .body(reqwest::Body::wrap_stream(stream))
        .map_err(|error| crate::Error::other(ProtectedRequestError(error.into())))?;
    *response.headers_mut() = parts.headers;
    response.extensions_mut().extend(parts.extensions);
    Ok(reqwest::Response::from(response))
}
