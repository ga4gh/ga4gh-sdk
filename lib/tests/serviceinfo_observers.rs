//! Service Info host resource/lifecycle contracts, independent of any Verifier.
use ga4gh_sdk::{
    clients::serviceinfo::{ServiceInfo, OBSERVER_CAPABILITY},
    utils::{
        configuration::Configuration, extension::HOST_TARGET, extension_manager::ExtensionManager,
    },
};
use serde_json::json;
use sha2::{Digest, Sha512};
use std::{
    fs,
    sync::{Arc, OnceLock},
};

#[path = "support/native_fixture.rs"]
mod native_fixture;

fn opaque_payload() -> String {
    r#"{ "opaque" : [1, 2] }"#.into()
}
fn body(value: Option<&str>) -> String {
    let info = r#""id":"peer-id", "name":"service", "type":{"group":"g","artifact":"tes","version":"1"}, "organization":{"name":"o","url":"https://o.example"},"version":"1""#;
    match value {
        Some(value) => format!("{{{info},\"opaque\":{value}}}"),
        None => format!("{{{info}}}"),
    }
}
async fn reader(endpoint: &str) -> (tempfile::TempDir, ExtensionManager, ServiceInfo) {
    let (directory, manager, reader, _observer) = reader_with_handle(endpoint).await;
    (directory, manager, reader)
}

async fn reader_with_handle(
    endpoint: &str,
) -> (
    tempfile::TempDir,
    ExtensionManager,
    ServiceInfo,
    ga4gh_sdk::utils::extension::ExtensionInstance,
) {
    // Compile once so all managers load exactly the same bytes/digest in-process.
    static BINARY: OnceLock<Vec<u8>> = OnceLock::new();
    let bytes = BINARY.get_or_init(|| {
        let build = tempfile::tempdir().unwrap();
        fs::read(native_fixture::compile(
            build.path(),
            "service-info-echo",
            "1.0.0",
            &[("OBSERVER_ECHO_FIXTURE", "1")],
            HOST_TARGET,
        ))
        .unwrap()
    });
    let directory = tempfile::tempdir().unwrap();
    let library = directory.path().join("observer-library");
    fs::write(&library, bytes).unwrap();
    let manifest = directory.path().join("manifest.json");
    fs::write(&manifest, json!({
        "manifest_version":1,"name":"service-info-echo","version":"1.0.0",
        "target":HOST_TARGET,"abi_version":1,"path":library,"digest":Sha512::digest(bytes).iter().map(|b| format!("{b:02x}")).collect::<String>(),
        "capabilities":{"test":[1,2],OBSERVER_CAPABILITY:[1]}
    }).to_string()).unwrap();
    let mut manager = ExtensionManager::with_paths(
        directory.path().join("registry.json"),
        directory.path().join("installed"),
    )
    .unwrap();
    manager.add_extension(&manifest).await.unwrap();
    manager.enable_extension("service-info-echo").unwrap();
    let resolved = manager
        .resolve(
            "service-info-echo",
            None,
            None,
            &[
                (OBSERVER_CAPABILITY.into(), vec![1]),
                ("test".into(), vec![1]),
            ]
            .into(),
        )
        .unwrap();
    let observer = unsafe { manager.create_instance(&resolved, b"{}") }.unwrap();
    let config = Configuration::new(endpoint.parse().unwrap());
    let reader = ServiceInfo::new(&config)
        .unwrap()
        .with_observers(vec![observer.clone()])
        .unwrap();
    (directory, manager, reader, observer)
}

#[tokio::test]
async fn older_response_cannot_replace_newer_observation_or_retained_records_after_http_error() {
    use std::{
        io::{Read, Write},
        net::{TcpListener, TcpStream},
    };
    fn request(stream: &mut TcpStream) {
        let mut header = vec![];
        while !header.ends_with(b"\r\n\r\n") {
            assert!(header.len() < 8192);
            let mut byte = [0];
            stream.read_exact(&mut byte).unwrap();
            header.push(byte[0]);
        }
    }
    for new_status in [200, 503] {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let endpoint = format!("http://{}", listener.local_addr().unwrap());
        let (entered, waiting) = tokio::sync::oneshot::channel();
        let (release, resume) = std::sync::mpsc::channel();
        let old = body(Some(&opaque_payload()));
        let baseline = body(Some(r#"{"baseline":true}"#));
        let expected_baseline = baseline.clone();
        let new = body(None);
        let server = std::thread::spawn(move || {
            let (mut initial, _) = listener.accept().unwrap();
            request(&mut initial);
            write!(
                initial,
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                baseline.len(),
                baseline
            )
            .unwrap();
            drop(initial);
            let (mut first, _) = listener.accept().unwrap();
            request(&mut first);
            entered.send(()).unwrap();
            let (mut second, _) = listener.accept().unwrap();
            request(&mut second);
            write!(
                second,
                "HTTP/1.1 {new_status} OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                new.len(),
                new
            )
            .unwrap();
            drop(second);
            resume.recv().unwrap();
            write!(
                first,
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                old.len(),
                old
            )
            .unwrap();
        });
        let (_dir, _manager, client, observer) = reader_with_handle(&endpoint).await;
        client.get_raw().await.unwrap();
        let retained = client.extension_records().pop().unwrap();
        let older = client.clone();
        let task = tokio::spawn(async move { older.get_raw().await.unwrap() });
        waiting.await.unwrap();
        let latest = client.get_raw().await;
        if new_status == 200 {
            latest.unwrap();
        } else {
            assert!(latest.is_err());
        }
        release.send(()).unwrap();
        task.await.unwrap();
        server.join().unwrap();
        // Baseline plus the newer successful response only. The completed old
        // fetch must not mutate the native instance, even after a newer failure.
        let calls = observer.invoke("test", "observer_calls", b"").unwrap();
        assert_eq!(calls, if new_status == 200 { b"2" } else { b"1" });
        let record = client.extension_records().pop().unwrap();
        if new_status == 503 {
            assert!(Arc::ptr_eq(&retained, &record));
            assert_eq!(record.artifacts[0].content(), expected_baseline);
        } else {
            assert!(!Arc::ptr_eq(&retained, &record));
            assert_eq!(record.artifacts[0].content(), body(None));
        }
    }
}

#[tokio::test]
async fn endpoint_cache_evicts_files_and_failed_fetches_do_not_consume_its_capacity() {
    let mut server = mockito::Server::new_async().await;
    let response = server
        .mock("GET", "/service-info")
        .with_body(body(Some(&opaque_payload())))
        .create_async()
        .await;
    let (_directory, _manager, client) = reader(&server.url()).await;
    client.get_raw().await.unwrap();
    let path = client.extension_records()[0].artifacts[0].path().to_owned();
    let failed = server
        .mock("GET", mockito::Matcher::Regex("^/failed/[0-9]+$".into()))
        .with_status(503)
        .with_body("{}")
        .expect(64)
        .create_async()
        .await;
    for n in 0..32 {
        assert!(client.get_at(&format!("failed/{n}")).await.is_err());
    }
    assert_eq!(client.extension_records().len(), 1);
    assert!(path.exists());
    let others = server
        .mock("GET", mockito::Matcher::Regex("^/other/[0-9]+$".into()))
        .with_body(body(None))
        .expect(16)
        .create_async()
        .await;
    for n in 0..16 {
        client.get_at(&format!("other/{n}")).await.unwrap();
    }
    others.assert_async().await;
    let retained = client.extension_records();
    for n in 0..32 {
        assert!(client.get_at(&format!("failed/{n}")).await.is_err());
    }
    let after_failure = client.extension_records();
    assert!(retained
        .iter()
        .zip(&after_failure)
        .all(|(a, b)| Arc::ptr_eq(a, b)));
    failed.assert_async().await;
    assert_eq!(client.extension_records().len(), 16);
    assert!(!path.exists());
    response.assert_async().await;
}

#[tokio::test]
async fn fragments_share_one_observation_and_keep_relative_transport_paths() {
    let mut server = mockito::Server::new_async().await;
    let first = server
        .mock("GET", "/service-info")
        .with_body(body(Some(&opaque_payload())))
        .create_async()
        .await;
    let (_dir, _manager, client) = reader(&server.url()).await;
    client.get_at("service-info#first").await.unwrap();
    let retained = client.extension_records().pop().unwrap();
    let old_path = retained.artifacts[0].path().to_owned();
    assert_eq!(
        fs::read_to_string(&old_path).unwrap(),
        body(Some(&opaque_payload()))
    );
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(
            fs::metadata(&old_path).unwrap().permissions().mode() & 0o777,
            0o600
        );
    }
    first.remove_async().await;
    let second = server
        .mock("GET", "/service-info")
        .with_body(body(None))
        .create_async()
        .await;
    client.get_at("service-info#second").await.unwrap();
    let records = client.extension_records();
    assert_eq!(records.len(), 1);
    assert_eq!(
        records[0].endpoint,
        format!("{}/service-info", server.url())
    );
    assert_eq!(records[0].artifacts[0].content(), body(None));
    assert!(old_path.exists());
    drop(retained);
    assert!(!old_path.exists());
    second.assert_async().await;
}

#[tokio::test]
async fn aggregate_reply_budget_evicts_old_artifacts_before_endpoint_limit() {
    let mut server = mockito::Server::new_async().await;
    let payload =
        serde_json::to_string(&json!({"value":"\\".repeat((8 << 20) / 2 - 1024)})).unwrap();
    let raw = body(Some(&payload));
    let response = server
        .mock("GET", mockito::Matcher::Regex("^/large/[0-9]+$".into()))
        .with_body(raw)
        .expect(5)
        .create_async()
        .await;
    let (_dir, _manager, client) = reader(&server.url()).await;
    let mut paths = Vec::new();
    for n in 0..5 {
        client.get_at(&format!("large/{n}")).await.unwrap();
        let records = client.extension_records();
        assert!(records.iter().all(|r| r.error.is_none()));
        paths.push(records.last().unwrap().artifacts[0].path().to_owned());
    }
    assert!(client.extension_records().len() < 5);
    assert!(!paths[0].exists());
    assert!(paths.last().unwrap().exists());
    response.assert_async().await;
}

#[tokio::test]
async fn cancelled_fetches_preserve_full_cache_and_release_pending_capacity() {
    use std::io::{Read, Write};
    use std::net::TcpListener;
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let endpoint = format!("http://{}", listener.local_addr().unwrap());
    let (entered, mut waiting) = tokio::sync::mpsc::unbounded_channel();
    let server = std::thread::spawn(move || {
        for n in 0..49 {
            let (mut stream, _) = listener.accept().unwrap();
            stream
                .set_read_timeout(Some(std::time::Duration::from_secs(10)))
                .unwrap();
            let mut request = Vec::new();
            while !request.ends_with(b"\r\n\r\n") {
                let mut byte = [0];
                assert_eq!(stream.read(&mut byte).unwrap(), 1);
                request.push(byte[0]);
            }
            if (16..48).contains(&n) {
                entered.send(()).unwrap();
                // Cancellation must drop the unfinished HTTP response/connection.
                let mut rest = Vec::new();
                stream.read_to_end(&mut rest).unwrap();
            } else {
                let response = body(Some(&opaque_payload()));
                write!(
                    stream,
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    response.len(),
                    response
                )
                .unwrap();
            }
        }
    });
    let (_dir, _manager, client) = reader(&endpoint).await;
    for n in 0..16 {
        client.get_at(&format!("cached/{n}")).await.unwrap();
    }
    let records = client.extension_records();
    let paths: Vec<_> = records
        .iter()
        .map(|r| r.artifacts[0].path().to_owned())
        .collect();
    for n in 0..32 {
        let reader = client.clone();
        let task = tokio::spawn(async move { reader.get_at(&format!("cancelled/{n}")).await });
        waiting.recv().await.unwrap();
        task.abort();
        assert!(task.await.unwrap_err().is_cancelled());
    }
    let after = client.extension_records();
    assert_eq!(after.len(), 16);
    assert!(records.iter().zip(&after).all(|(a, b)| Arc::ptr_eq(a, b)));
    assert!(paths.iter().all(|p| p.exists()));
    drop(after);
    drop(records);
    client.get_at("after-cancellation").await.unwrap();
    assert_eq!(client.extension_records().len(), 16);
    server.join().unwrap();
}

#[tokio::test]
async fn endpoint_queries_are_explicit_record_data_and_excluded_from_debug() {
    let mut server = mockito::Server::new_async().await;
    let response = server
        .mock("GET", "/service-info")
        .match_query(mockito::Matcher::Any)
        .with_body(body(None))
        .create_async()
        .await;
    let (_dir, _manager, reader) = reader(&server.url()).await;
    reader
        .get_at("service-info?token=PRIVATE_QUERY")
        .await
        .unwrap();
    let record = reader.extension_records().pop().unwrap();
    assert_eq!(
        record.endpoint,
        format!("{}/service-info?token=PRIVATE_QUERY", server.url())
    );
    assert!(!format!("{record:?}").contains("PRIVATE_QUERY"));
    response.assert_async().await;
}

#[tokio::test]
async fn opaque_results_preserve_large_integer_and_decimal_tokens() {
    let mut server = mockito::Server::new_async().await;
    let raw = r#"{ "large":18446744073709551616012345, "decimal":1.2300, "small":1e-400 }"#;
    let response = server
        .mock("GET", "/service-info")
        .with_body(raw)
        .create_async()
        .await;
    let (_dir, _manager, client) = reader(&server.url()).await;
    client.get_raw().await.unwrap();
    let records = client.extension_records();
    assert!(records[0].error.is_none());
    assert_eq!(records[0].result.as_ref().unwrap().get(), raw);
    assert_eq!(records[0].artifacts[0].content(), raw);
    response.assert_async().await;
}

struct ObserverWarnings(std::sync::Mutex<Vec<String>>);
impl log::Log for ObserverWarnings {
    fn enabled(&self, metadata: &log::Metadata<'_>) -> bool {
        metadata.target() == "ga4gh_sdk::clients::serviceinfo::observer"
            && metadata.level() == log::Level::Warn
    }
    fn log(&self, record: &log::Record<'_>) {
        if self.enabled(record.metadata()) {
            self.0.lock().unwrap().push(record.args().to_string());
        }
    }
    fn flush(&self) {}
}
static WARNINGS: ObserverWarnings = ObserverWarnings(std::sync::Mutex::new(Vec::new()));

#[tokio::test]
async fn observer_attachment_is_bounded_even_for_empty_invocation_errors() {
    log::set_logger(&WARNINGS).unwrap();
    log::set_max_level(log::LevelFilter::Warn);
    let mut server = mockito::Server::new_async().await;
    let response = server
        .mock("GET", "/service-info")
        .with_body("{}")
        .expect(1)
        .create_async()
        .await;
    let (_directory, manager, _reader) = reader(&server.url()).await;
    let resolved = manager
        .resolve(
            "service-info-echo",
            None,
            None,
            &[(OBSERVER_CAPABILITY.into(), vec![1])].into(),
        )
        .unwrap();
    let observer = unsafe { manager.create_instance(&resolved, b"empty-error") }.unwrap();
    let config = Configuration::new(server.url().parse().unwrap());
    let client = ServiceInfo::new(&config)
        .unwrap()
        .with_observers(vec![observer.clone(); 16])
        .unwrap();
    client.get_raw().await.unwrap();
    let records = client.extension_records();
    assert_eq!(records.len(), 16);
    for record in records {
        let error = record
            .error
            .as_ref()
            .unwrap()
            .downcast_ref::<ga4gh_sdk::utils::extension::ExtensionError>()
            .unwrap();
        assert_eq!(error.status, Some(3));
        assert!(error.private_payload().is_empty());
        assert!(record.result.is_none());
        assert!(record.artifacts.is_empty());
    }
    let error = ServiceInfo::new(&config)
        .unwrap()
        .with_observers(vec![observer; 17])
        .err()
        .unwrap();
    assert_eq!(
        error.downcast_ref::<std::io::Error>().unwrap().kind(),
        std::io::ErrorKind::InvalidInput
    );
    assert!(error.to_string().contains("maximum 16"));
    response.assert_async().await; // Excess attachment failed before any HTTP work.
    let warnings = WARNINGS.0.lock().unwrap();
    assert!(warnings.len() >= 16);
    assert!(warnings.iter().all(
        |text| text == "Service Info observer failed; inspect extension_records() for details"
    ));
}
