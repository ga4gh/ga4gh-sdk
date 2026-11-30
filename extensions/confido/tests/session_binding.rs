//! Admission regressions against a live rustls peer; no hardware evidence claims.
#[path = "../../../lib/tests/support/connection_fixture.rs"]
mod native_gate;
#[path = "support/session_binding.rs"]
mod support;
use ga4gh_extension_protocol::connection::Prepare;
use ga4gh_sdk::utils::extension::ExtensionError;
use ga4gh_sdk::{
    clients::serviceinfo::ServiceInfo,
    utils::{
        connection::ConnectionError,
        operation::{AmbiguousSubmissionError, OperationError, ReplaySafety},
        transport::{RequestOptions, Transport},
    },
};
use std::{sync::Arc, time::Duration};
use support::session_binding::SessionError;
use support::{Mode, Peer};

#[tokio::test]
async fn enablement_discovers_the_hook_and_disable_never_downgrades_existing_gate() {
    use ga4gh_sdk::utils::{extension::ExtensionErrorKind, extension_manager::ExtensionManager};
    let peer = Peer::start(Mode::Good).await;
    let mut config = peer.config.clone();
    // No explicit capability request or SDK-specific security flag is needed.
    config.extra.get_mut("extensions").unwrap()[0]["capabilities"] = serde_json::json!({});
    let mut server = mockito::Server::new_async().await;
    let ordinary = server
        .mock("GET", "/service-info")
        .with_body("ordinary")
        .expect(1)
        .create_async()
        .await;
    config.base_path = server.url().parse().unwrap();
    let gated = Transport::new(&config);
    assert!(matches!(
        gated
            .get("service-info", None)
            .await
            .unwrap_err()
            .downcast_ref::<ConnectionError>(),
        Some(ConnectionError::Unsupported)
    ));
    let mut manager = ExtensionManager::open(config.extension_registry.as_ref().unwrap()).unwrap();
    let secure_gate = Transport::new(&peer.config);
    manager.disable_extension("confido").unwrap();
    let error = secure_gate.get("service-info", None).await.unwrap_err();
    assert_eq!(
        error.downcast_ref::<ExtensionError>().unwrap().kind,
        ExtensionErrorKind::Disabled
    );
    // A required service declaration prevents a fresh client weakening silently.
    assert!(Transport::new(&config)
        .get("service-info", None)
        .await
        .is_err());
    config.extra.get_mut("extensions").unwrap()[0]["required"] = serde_json::json!(false);
    assert_eq!(
        Transport::new(&config)
            .get("service-info", None)
            .await
            .unwrap(),
        "ordinary"
    );
    manager.enable_extension("confido").unwrap();
    assert!(Transport::new(&config)
        .get("service-info", None)
        .await
        .is_err());
    ordinary.assert_async().await;
    assert_eq!(
        peer.accepted_connections
            .load(std::sync::atomic::Ordering::SeqCst),
        0
    );
}

#[tokio::test]
async fn enabled_but_unconfigured_hook_blocks_before_tls() {
    let peer = Peer::start(Mode::Good).await;
    let mut config = peer.config.clone();
    config.extra.get_mut("extensions").unwrap()[0]["configuration"] = serde_json::json!({});
    let error = Transport::new(&config)
        .get("service-info", None)
        .await
        .unwrap_err();
    assert_eq!(
        error.downcast_ref::<ExtensionError>().unwrap().status,
        Some(4)
    );
    assert_eq!(
        peer.accepted_connections
            .load(std::sync::atomic::Ordering::SeqCst),
        0
    );
}

#[tokio::test]
async fn accepts_live_binding_then_dispatches_same_connection() {
    let peer = Peer::start(Mode::Good).await;
    let mut config = peer.config.clone();
    // Native artifact admission competes with the concurrent-call regression
    // under the default test runner. This case checks binding, not its duration.
    config.timeouts.discovery = Duration::from_secs(60);
    let service = ServiceInfo::new(&config).unwrap().get().await.unwrap();
    assert_eq!(service.id, "fixture");
    let observations = peer.observations.lock().unwrap();
    assert_eq!(observations.len(), 2);
    assert_eq!(observations[0].path, "/api/attest");
    assert_eq!(observations[1].path, "/api/service-info");
    assert_eq!(observations[0].connection, observations[1].connection);
    assert!(observations[1]
        .headers
        .contains("Bearer SECRET-SERVICE-TOKEN"));
}

#[tokio::test]
async fn rejects_evidence_before_any_protected_io_and_cannot_reuse_failed_socket() {
    for (mode, expected) in [
        (Mode::Rejected, SessionError::Rejected),
        (Mode::InvalidSignature, SessionError::InvalidSignature),
        (Mode::Malformed, SessionError::MalformedEvidence),
        (Mode::Missing, SessionError::MissingEvidence),
        (Mode::Downgrade, SessionError::Unsupported),
        (Mode::Oversized, SessionError::MalformedEvidence),
    ] {
        let peer = Peer::start(mode).await;
        let transport = Transport::new(&peer.config);
        for _ in 0..2 {
            let error = transport
                .post("tasks", Some(serde_json::json!({"SECRET":"BODY"})))
                .await
                .unwrap_err();
            if matches!(mode, Mode::Oversized) {
                assert!(matches!(
                    error.downcast_ref::<ConnectionError>(),
                    Some(ConnectionError::Protocol)
                ));
            } else {
                assert_eq!(
                    error
                        .downcast_ref::<ExtensionError>()
                        .and_then(|e| e.status),
                    Some(expected as i32)
                );
            }
            assert!(!format!("{error:?}").contains("SECRET"));
            tokio::time::timeout(Duration::from_secs(30), peer.closed.notified())
                .await
                .unwrap();
        }
        assert_eq!(peer.protected_count(), 0);
        let observations = peer.observations.lock().unwrap();
        assert_eq!(observations.len(), 2);
        assert_ne!(observations[0].connection, observations[1].connection);
    }
}

#[tokio::test]
async fn evidence_from_another_connection_fails_even_with_the_same_certificate_key() {
    for mode in [Mode::Replay, Mode::RelayExporter] {
        let peer = Peer::start(mode).await;
        let transport = Transport::new(&peer.config);
        transport.get("service-info", None).await.unwrap();
        let error = transport
            .post("tasks", Some(serde_json::json!({"SECRET":"BODY"})))
            .await
            .unwrap_err();
        assert_eq!(
            error
                .downcast_ref::<ExtensionError>()
                .and_then(|e| e.status),
            Some(SessionError::BindingMismatch as i32)
        );
        assert_eq!(peer.protected_count(), 1);
    }
}

#[tokio::test]
async fn concurrent_clones_independently_verify_each_connection() {
    let peer = Peer::start(Mode::Good).await;
    let transport = Transport::new(&peer.config);
    let calls = (0..12).map(|_| {
        let transport = transport.clone();
        async move { transport.get("service-info", None).await.unwrap() }
    });
    futures_util::future::join_all(calls).await;
    let observations = peer.observations.lock().unwrap();
    assert_eq!(observations.len(), 24);
    for connection in 1..=12 {
        let calls: Vec<_> = observations
            .iter()
            .filter(|o| o.connection == connection)
            .collect();
        assert_eq!(calls.len(), 2);
        assert_eq!(calls[0].path, "/api/attest");
        assert_eq!(calls[1].path, "/api/service-info");
    }
}

#[tokio::test]
async fn deadline_and_cancellation_close_bootstrap_without_tokens_or_body() {
    for cancel in [false, true] {
        let peer = Peer::start(Mode::Stall).await;
        let transport = Transport::new(&peer.config);
        let options = RequestOptions::new(Duration::from_secs(60));
        let operation = options.operation.clone();
        let call = tokio::spawn(async move {
            transport
                .request_with_policy(
                    reqwest::Method::POST,
                    "tasks",
                    Some(serde_json::json!({"SECRET":"BODY"})),
                    None,
                    &options,
                )
                .await
        });
        tokio::time::timeout(Duration::from_secs(30), peer.bootstrapped.notified())
            .await
            .unwrap();
        assert_eq!(peer.protected_count(), 0);
        if cancel {
            operation.cancellation.cancel();
        } else {
            // Start virtual time only after the server observed bootstrap, so
            // native installation/admission cost cannot choose the tested phase.
            tokio::time::pause();
            tokio::time::advance(Duration::from_secs(61)).await;
        }
        let error = call.await.unwrap().unwrap_err();
        if !cancel {
            tokio::time::resume();
        }
        assert_eq!(
            error.downcast_ref::<OperationError>(),
            Some(&if cancel {
                OperationError::Cancelled
            } else {
                OperationError::Deadline
            })
        );
        assert!(error.downcast_ref::<AmbiguousSubmissionError>().is_none());
        tokio::time::timeout(Duration::from_secs(30), peer.closed.notified())
            .await
            .unwrap();
        assert_eq!(peer.protected_count(), 0);
    }
}

#[tokio::test]
async fn request_timeout_and_dropped_future_close_pending_socket() {
    let peer = Peer::start(Mode::Stall).await;
    let transport = Transport::new(&peer.config);
    let call = tokio::spawn(async move { transport.get("service-info", None).await });
    tokio::time::timeout(Duration::from_secs(30), peer.bootstrapped.notified())
        .await
        .unwrap();
    tokio::time::pause();
    tokio::time::advance(Duration::from_secs(61)).await;
    let error = call.await.unwrap().unwrap_err();
    tokio::time::resume();
    assert!(matches!(
        error.downcast_ref::<ConnectionError>(),
        Some(ConnectionError::Timeout)
    ));
    tokio::time::timeout(Duration::from_secs(30), peer.closed.notified())
        .await
        .unwrap();
    let transport = Transport::new(&peer.config);
    let call = tokio::spawn(async move {
        transport
            .post("tasks", Some(serde_json::json!({"SECRET":"BODY"})))
            .await
    });
    tokio::time::timeout(Duration::from_secs(30), peer.bootstrapped.notified())
        .await
        .unwrap();
    call.abort();
    let _ = call.await;
    tokio::time::timeout(Duration::from_secs(30), peer.closed.notified())
        .await
        .unwrap();
    assert_eq!(peer.protected_count(), 0);
}

#[tokio::test]
async fn raw_builders_and_injected_clients_cannot_bypass_required_mode() {
    let peer = Peer::start(Mode::Good).await;
    let transport = Transport::new(&peer.config);
    assert!(transport
        .request_builder(reqwest::Method::POST, "tasks")
        .unwrap()
        .body("SECRET")
        .send()
        .await
        .is_err());
    assert!(transport
        .client()
        .get(peer.config.base_path.clone())
        .send()
        .await
        .is_err());
    let trusted_client = || {
        let pem = peer.config.extra["extensions"][0]["configuration"]["session_binding"]
            ["root_certificate_pem"]
            .as_str()
            .unwrap();
        reqwest::Client::builder()
            .add_root_certificate(reqwest::Certificate::from_pem(pem.as_bytes()).unwrap())
            .build()
            .unwrap()
    };
    for injected in [
        Transport::with_client(&peer.config, trusted_client()),
        Transport::with_client_and_configured_auth(&peer.config, trusted_client()),
    ] {
        let error = injected.get("service-info", None).await.unwrap_err();
        assert!(matches!(
            error.downcast_ref::<ConnectionError>(),
            Some(ConnectionError::Unsupported)
        ));
        assert!(injected
            .client()
            .post(peer.config.base_path.join("tasks").unwrap())
            .bearer_auth("SECRET-TOKEN")
            .body("SECRET-BODY")
            .send()
            .await
            .is_err());
    }
    let foreign = reqwest::Client::builder()
        .proxy(reqwest::Proxy::all("http://127.0.0.1:9").unwrap())
        .build()
        .unwrap()
        .post(peer.config.base_path.join("tasks").unwrap())
        .body("SECRET");
    let operation = ga4gh_sdk::utils::operation::Operation::new(Duration::from_secs(30));
    let error = transport
        .send_once(foreign, &operation, Default::default())
        .await
        .unwrap_err();
    assert!(matches!(
        error.downcast_ref::<ConnectionError>(),
        Some(ConnectionError::Unsupported)
    ));
    let other = Transport::new(&peer.config);
    let request = other
        .request_builder(reqwest::Method::GET, "service-info")
        .unwrap();
    assert!(matches!(
        transport
            .send_once(request, &operation, Default::default())
            .await
            .unwrap_err()
            .downcast_ref::<ConnectionError>(),
        Some(ConnectionError::Unsupported)
    ));
    assert!(peer.observations.lock().unwrap().is_empty());
    assert_eq!(
        peer.accepted_connections
            .load(std::sync::atomic::Ordering::SeqCst),
        0
    );
}

#[tokio::test]
async fn owned_builder_clones_keep_request_headers_and_body() {
    let peer = Peer::start(Mode::Good).await;
    let transport = Transport::new(&peer.config);
    let request = transport
        .clone()
        .request_builder(reqwest::Method::POST, "tasks")
        .unwrap()
        .header("x-fixture", "custom")
        .body("SECRET-PROTECTED-BODY");
    let request = request.try_clone().unwrap();
    let operation = ga4gh_sdk::utils::operation::Operation::new(Duration::from_secs(30));
    transport
        .send_once(request, &operation, Default::default())
        .await
        .unwrap();
    let observations = peer.observations.lock().unwrap();
    assert_eq!(observations.len(), 2);
    assert_eq!(observations[0].connection, observations[1].connection);
    assert_eq!(observations[1].path, "/api/tasks");
    assert!(observations[1].headers.contains("x-fixture: custom"));
    assert_eq!(observations[1].body, b"SECRET-PROTECTED-BODY");
}

#[tokio::test]
async fn streamed_submission_body_is_not_polled_before_admission() {
    use std::sync::atomic::{AtomicBool, Ordering};
    let peer = Peer::start(Mode::Stall).await;
    let transport = Transport::new(&peer.config);
    let polled = Arc::new(AtomicBool::new(false));
    let body_polled = polled.clone();
    let body = reqwest::Body::wrap_stream(futures_util::stream::once(async move {
        body_polled.store(true, Ordering::SeqCst);
        Ok::<_, std::io::Error>("SECRET-BODY")
    }));
    let request = transport
        .request_builder(reqwest::Method::POST, "tasks")
        .unwrap()
        .body(body);
    let operation = ga4gh_sdk::utils::operation::Operation::new(Duration::from_secs(30));
    let cancellation = operation.cancellation.clone();
    let call = tokio::spawn(async move {
        transport
            .send_once(request, &operation, Default::default())
            .await
    });
    tokio::time::timeout(Duration::from_secs(30), peer.bootstrapped.notified())
        .await
        .unwrap();
    assert!(!polled.load(Ordering::SeqCst));
    cancellation.cancel();
    let error = call.await.unwrap().unwrap_err();
    assert_eq!(
        error.downcast_ref::<OperationError>(),
        Some(&OperationError::Cancelled)
    );
    tokio::time::timeout(Duration::from_secs(30), peer.closed.notified())
        .await
        .unwrap();
    assert!(!polled.load(Ordering::SeqCst));
    assert_eq!(peer.protected_count(), 0);
}

#[tokio::test]
async fn rejects_unsupported_tls_and_preserves_certificate_authentication() {
    for (tls12, no_alpn) in [(true, false), (false, true)] {
        let peer = Peer::with_tls(Mode::Good, tls12, no_alpn).await;
        assert!(Transport::new(&peer.config)
            .get("service-info", None)
            .await
            .is_err());
        assert!(peer.observations.lock().unwrap().is_empty());
    }
    let peer = Peer::start(Mode::Good).await;
    let mut config = peer.config.clone();
    config.base_path.set_host(Some("127.0.0.1")).unwrap();
    let error = Transport::new(&config)
        .get("service-info", None)
        .await
        .unwrap_err();
    assert!(matches!(
        error.downcast_ref::<ConnectionError>(),
        Some(ConnectionError::Tls(_))
    ));
    assert!(std::error::Error::source(error.downcast_ref::<ConnectionError>().unwrap()).is_some());
    config = peer.config.clone();
    config.extra.get_mut("extensions").unwrap()[0]["configuration"]["session_binding"]
        .as_object_mut()
        .unwrap()
        .remove("root_certificate_pem");
    assert!(Transport::new(&config)
        .get("service-info", None)
        .await
        .is_err());
    assert!(peer.observations.lock().unwrap().is_empty());
}

#[tokio::test]
async fn redirect_and_lost_acknowledgement_never_replay_submission() {
    let peer = Peer::start(Mode::Redirect).await;
    let response = Transport::new(&peer.config)
        .request_response(reqwest::Method::POST, "tasks", None, None)
        .await
        .unwrap();
    assert_eq!(response.status(), reqwest::StatusCode::TEMPORARY_REDIRECT);
    assert_eq!(peer.protected_count(), 1);
    let peer = Peer::start(Mode::LoseAck).await;
    let mut options = RequestOptions::new(Duration::from_secs(30));
    options.safety = ReplaySafety::NonReplayable;
    options.retry.max_attempts = 3;
    let error = Transport::new(&peer.config)
        .request_with_policy(reqwest::Method::POST, "tasks", None, None, &options)
        .await
        .unwrap_err();
    assert!(
        error.downcast_ref::<AmbiguousSubmissionError>().is_some(),
        "{error}"
    );
    assert_eq!(peer.protected_count(), 1);
}

#[tokio::test]
async fn response_owns_the_socket_and_original_deadline_until_body_completion() {
    for drop_body in [true, false] {
        let peer = Peer::start(Mode::BodyStall).await;
        let mut config = peer.config.clone();
        config.timeouts.request = Duration::from_secs(60);
        let mut response = Transport::new(&config)
            .request_response(reqwest::Method::GET, "service-info", None, None)
            .await
            .unwrap();
        assert_eq!(
            response.url(),
            &config.base_path.join("service-info").unwrap()
        );
        if !drop_body {
            tokio::time::pause();
            tokio::time::advance(Duration::from_secs(61)).await;
            assert!(response.chunk().await.is_err());
            tokio::time::resume();
        }
        drop(response);
        tokio::time::timeout(Duration::from_secs(30), peer.closed.notified())
            .await
            .unwrap();
        assert_eq!(peer.protected_count(), 1);
    }
}
#[tokio::test]
async fn denied_or_late_native_completion_prevents_protected_dispatch() {
    for outcome in ["deny", "cancel", "timeout", "drop"] {
        let peer = Peer::start(Mode::Good).await;
        let mut config = peer.config.clone();
        let settings = serde_json::from_value(
            config.extra["extensions"][0]["configuration"]["session_binding"].clone(),
        )
        .unwrap();
        let binding = support::session_binding::SessionBinding::new(settings).unwrap();
        let plan = binding
            .prepare(Prepare {
                origin: config.base_path.origin().ascii_serialization(),
            })
            .unwrap();
        let directory = tempfile::tempdir().unwrap();
        native_gate::install(&mut config, directory.path(), &plan).await;
        let transport = Transport::new(&config);
        let options = RequestOptions::new(Duration::from_secs(60));
        let cancellation = options.operation.cancellation.clone();
        let call = tokio::spawn(async move {
            transport
                .request_with_policy(reqwest::Method::POST, "tasks", None, None, &options)
                .await
        });
        native_gate::wait(directory.path(), "entered").await;
        assert_eq!(peer.protected_count(), 0);
        match outcome {
            "deny" => native_gate::release(directory.path(), false),
            "cancel" => cancellation.cancel(),
            "drop" => call.abort(),
            "timeout" => {
                tokio::time::pause();
                tokio::time::advance(Duration::from_secs(61)).await;
            }
            _ => unreachable!(),
        }
        let result = call.await;
        if outcome == "timeout" {
            tokio::time::resume();
        }
        if outcome == "drop" {
            assert!(result.unwrap_err().is_cancelled());
        } else {
            let error = result.unwrap().unwrap_err();
            if outcome == "deny" {
                assert!(matches!(
                    error.downcast_ref::<ConnectionError>(),
                    Some(ConnectionError::Denied)
                ));
            } else {
                assert!(error.downcast_ref::<OperationError>().is_some());
            }
        }
        tokio::time::timeout(Duration::from_secs(30), peer.closed.notified())
            .await
            .unwrap();
        // The actual blocking ABI call now succeeds after its caller is gone.
        // Its stale permission must have no path back to protected dispatch.
        if outcome != "deny" {
            native_gate::release(directory.path(), true);
        }
        native_gate::wait(directory.path(), "finished").await;
        assert_eq!(peer.protected_count(), 0);
    }
}

#[tokio::test]
async fn obsolete_profile_settings_fail_before_connection_io() {
    let peer = Peer::start(Mode::Good).await;
    for value in ["ga4gh-sdk-fixture-v1", "confido-binding-fixture-v1"] {
        let mut config = peer.config.clone();
        config.extra.get_mut("extensions").unwrap()[0]["configuration"]["session_binding"]
            ["profile"] = serde_json::json!(value);
        let error = Transport::new(&config)
            .get("service-info", None)
            .await
            .unwrap_err();
        assert_eq!(
            error.downcast_ref::<ExtensionError>().unwrap().status,
            Some(1)
        );
    }
    assert_eq!(peer.protected_count(), 0);
    assert_eq!(
        peer.accepted_connections
            .load(std::sync::atomic::Ordering::SeqCst),
        0
    );
}

#[tokio::test]
async fn invalid_configuration_and_unsupported_http_features_fail_before_io() {
    let peer = Peer::start(Mode::Good).await;
    for settings in [
        serde_json::Value::Null,
        serde_json::json!({}),
        serde_json::json!({"mode":"optional"}),
    ] {
        let mut config = peer.config.clone();
        config.extra.get_mut("extensions").unwrap()[0]["configuration"]["session_binding"] =
            settings;
        assert!(Transport::new(&config)
            .get("service-info", None)
            .await
            .is_err());
    }
    let transport = Transport::new(&peer.config);
    let operation = ga4gh_sdk::utils::operation::Operation::new(Duration::from_secs(30));
    let request = transport
        .request_builder(reqwest::Method::GET, "service-info")
        .unwrap()
        .version(reqwest::Version::HTTP_2);
    let error = transport
        .send_once(request, &operation, Default::default())
        .await
        .unwrap_err();
    assert!(matches!(
        error.downcast_ref::<ConnectionError>(),
        Some(ConnectionError::Unsupported)
    ));
    assert!(peer.observations.lock().unwrap().is_empty());
    assert_eq!(
        peer.accepted_connections
            .load(std::sync::atomic::Ordering::SeqCst),
        0
    );
}

/// Observe callback readiness without polling the request until its deadline has passed.
struct AdmissionWake {
    parent: std::task::Waker,
    ready: tokio::sync::Notify,
}
impl futures_util::task::ArcWake for AdmissionWake {
    fn wake_by_ref(this: &Arc<Self>) {
        this.ready.notify_one();
        this.parent.wake_by_ref();
    }
}

#[tokio::test]
async fn expired_request_cannot_dispatch_when_native_permission_is_already_ready() {
    use futures_util::{future::poll_fn, FutureExt};
    use std::{
        future::Future,
        task::{Context, Poll},
    };
    let peer = Peer::start(Mode::Good).await;
    let mut config = peer.config.clone();
    let settings = serde_json::from_value(
        config.extra["extensions"][0]["configuration"]["session_binding"].clone(),
    )
    .unwrap();
    let binding = support::session_binding::SessionBinding::new(settings).unwrap();
    let plan = binding
        .prepare(Prepare {
            origin: config.base_path.origin().ascii_serialization(),
        })
        .unwrap();
    let directory = tempfile::tempdir().unwrap();
    native_gate::install(&mut config, directory.path(), &plan).await;
    let transport = Transport::new(&config);
    let wake = poll_fn(|cx| {
        Poll::Ready(Arc::new(AdmissionWake {
            parent: cx.waker().clone(),
            ready: tokio::sync::Notify::new(),
        }))
    })
    .await;
    let waker = futures_util::task::waker_ref(&wake);
    let mut call = Box::pin(transport.post("tasks", Some(serde_json::json!({"SECRET":"BODY"}))));
    tokio::select! {
        _ = native_gate::wait(directory.path(), "entered") => {},
        result = poll_fn(|_| call.as_mut().poll(&mut Context::from_waker(&waker))) => {
            panic!("request completed before the native barrier: {result:?}");
        }
    }
    // Keep the request unpolled until both its timer and native outcome are ready.
    tokio::time::pause();
    tokio::time::advance(Duration::from_secs(61)).await;
    tokio::task::yield_now().await;
    tokio::time::resume();
    while wake.ready.notified().now_or_never().is_some() {}
    native_gate::release(directory.path(), true);
    tokio::time::timeout(Duration::from_secs(30), wake.ready.notified())
        .await
        .unwrap();
    let error = call.await.unwrap_err();
    assert!(
        matches!(
            error.downcast_ref::<ConnectionError>(),
            Some(ConnectionError::Timeout)
        ),
        "{error}"
    );
    tokio::time::timeout(Duration::from_secs(30), peer.closed.notified())
        .await
        .unwrap();
    assert_eq!(peer.protected_count(), 0);
}

#[tokio::test]
async fn truncated_protected_submission_body_is_ambiguous_without_replay() {
    let peer = Peer::start(Mode::BodyTruncated).await;
    let mut options = RequestOptions::new(Duration::from_secs(60));
    options.safety = ReplaySafety::NonReplayable;
    options.retry.max_attempts = 3;
    let error = Transport::new(&peer.config)
        .request_with_policy(reqwest::Method::POST, "tasks", None, None, &options)
        .await
        .unwrap_err();
    assert!(
        error.downcast_ref::<AmbiguousSubmissionError>().is_some(),
        "{error}"
    );
    assert_eq!(peer.protected_count(), 1);
}

#[tokio::test]
async fn ip_san_services_keep_ip_address_certificate_authentication() {
    for host in ["127.0.0.1", "[::1]"] {
        if host == "[::1]" && std::net::TcpListener::bind("[::1]:0").is_err() {
            continue;
        }
        let peer = Peer::with_host(Mode::Good, false, false, host).await;
        Transport::new(&peer.config)
            .get("service-info", None)
            .await
            .unwrap();
        assert_eq!(peer.protected_count(), 1);
    }
}

#[tokio::test]
async fn scoped_operation_deadline_survives_nested_operations_and_response_return() {
    use futures_util::FutureExt;
    use ga4gh_sdk::utils::operation::Operation;
    let peer = Peer::start(Mode::BodyStall).await;
    let mut config = peer.config.clone();
    config.timeouts.request = Duration::from_secs(180);
    let operation = Operation::new(Duration::from_secs(120));
    tokio::time::pause();
    tokio::time::advance(Duration::from_secs(61)).await;
    tokio::time::resume();
    let child = Operation::new(Duration::from_secs(180));
    let transport = Transport::new(&config);
    let mut response = operation
        .run(child.run(transport.request_response(
            reqwest::Method::GET,
            "service-info",
            None,
            None,
        )))
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    tokio::time::pause();
    tokio::time::advance(Duration::from_secs(61)).await;
    tokio::time::resume();
    let result = response.chunk().now_or_never();
    assert!(
        matches!(result, Some(Err(_))),
        "response extended the parent deadline"
    );
    drop(response);
    tokio::time::timeout(Duration::from_secs(30), peer.closed.notified())
        .await
        .unwrap();
    assert_eq!(peer.protected_count(), 1);
}

#[tokio::test]
async fn ready_buffered_response_frames_cannot_beat_an_expired_deadline() {
    use futures_util::future::poll_fn;
    use std::{
        future::Future,
        task::{Context, Poll},
    };
    let peer = Peer::start(Mode::BodyBarrier).await;
    let transport = Transport::new(&peer.config);
    let mut response = transport
        .request_response(reqwest::Method::GET, "service-info", None, None)
        .await
        .unwrap();
    let wake = poll_fn(|cx| {
        Poll::Ready(Arc::new(AdmissionWake {
            parent: cx.waker().clone(),
            ready: tokio::sync::Notify::new(),
        }))
    })
    .await;
    let waker = futures_util::task::waker_ref(&wake);
    let mut chunk = Box::pin(response.chunk());
    assert!(
        poll_fn(|_| Poll::Ready(chunk.as_mut().poll(&mut Context::from_waker(&waker))))
            .await
            .is_pending()
    );
    peer.body_release.notify_one();
    tokio::time::timeout(Duration::from_secs(30), wake.ready.notified())
        .await
        .unwrap();
    tokio::time::pause();
    tokio::time::advance(Duration::from_secs(61)).await;
    tokio::time::resume();
    assert!(chunk.await.is_err());
    drop(response);
    tokio::time::timeout(Duration::from_secs(30), peer.closed.notified())
        .await
        .unwrap();
    assert_eq!(peer.protected_count(), 1);
}
