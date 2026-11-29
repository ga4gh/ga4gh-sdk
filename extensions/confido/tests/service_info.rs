use base64::{engine::general_purpose::STANDARD, Engine};
use ga4gh_sdk::{
    clients::serviceinfo::{ServiceInfo, OBSERVER_CAPABILITY},
    utils::{configuration::Configuration, extension_manager::ExtensionManager},
};
use serde_json::{json, Value};
use std::{env, fs, sync::Arc};

fn template() -> Value {
    serde_json::from_slice(include_bytes!("synthetic.json")).unwrap()
}
fn report() -> String {
    let bytes = STANDARD
        .decode(template()["inputs"]["report"].as_str().unwrap())
        .unwrap();
    serde_json::to_string_pretty(&serde_json::from_slice::<Value>(&bytes).unwrap()).unwrap()
}
fn body(report: Option<&str>) -> String {
    let info = r#""id":"PEER_CLAIMED_ID", "name":"service", "type":{"group":"g","artifact":"tes","version":"1"}, "organization":{"name":"o","url":"https://o.example"},"version":"1""#;
    match report {
        Some(report) => format!("{{{info},\"attestation\":{report}}}"),
        None => format!("{{{info}}}"),
    }
}
async fn reader(
    endpoint: &str,
    appraisal: Option<Value>,
) -> (tempfile::TempDir, ExtensionManager, ServiceInfo) {
    let directory = tempfile::tempdir().unwrap();
    let mut manager = ExtensionManager::with_paths(
        directory.path().join("registry.json"),
        directory.path().join("installed"),
    )
    .unwrap();
    manager
        .add_extension(env::var("GA4GH_CONFIDO_MANIFEST").unwrap())
        .await
        .unwrap();
    manager.enable_extension("confido").unwrap();
    let mut config = Configuration::new(endpoint.parse().unwrap());
    let settings = appraisal.map_or_else(|| json!({}), |input| json!({"appraisal":input}));
    config.extra.insert(
        "extensions".into(),
        json!([{"name":"confido", "required":true,
        "capabilities":{OBSERVER_CAPABILITY:[1]}, "configuration":settings}]),
    );
    let instances = unsafe { manager.from_configuration(&config).unwrap() };
    (
        directory,
        manager,
        ServiceInfo::new(&config)
            .unwrap()
            .with_observers(instances)
            .unwrap(),
    )
}

#[tokio::test]
async fn raw_evidence_appraisal_and_files_belong_to_the_configured_service() {
    let mut server = mockito::Server::new_async().await;
    let raw_report = report();
    let raw = body(Some(&raw_report));
    let raw = format!("{},\"policy\":\"PEER_POLICY\",\"context\":{{\"expected_nonce_base64\":\"PEER_NONCE\",\"evaluation_unix_seconds\":0}}}}", raw.strip_suffix('}').unwrap());
    let response = server
        .mock("GET", "/service-info")
        .with_body(&raw)
        .create_async()
        .await;
    let (_directory, mut manager, client) = reader(&server.url(), Some(template())).await;
    let clone = client.clone();
    manager.disable_extension("confido").unwrap(); // retained instance continues
    let info = client.get().await.unwrap();
    assert_eq!(info.id, "PEER_CLAIMED_ID");
    let record = client.extension_records().pop().unwrap();
    assert!(record.error.is_none());
    assert_eq!(record.provider, "confido");
    assert_eq!(record.endpoint, format!("{}/service-info", server.url()));
    assert_eq!(record.response_sha256, confido_core::sha256(raw.as_bytes()));
    let result = record.result.as_ref().unwrap();
    assert_eq!(result["status"], "verified");
    assert_eq!(result["scope"], "evidence_only");
    assert_eq!(
        result["report_sha256"],
        confido_core::sha256(raw_report.as_bytes())
    );
    let local_policy = STANDARD
        .decode(template()["policy"].as_str().unwrap())
        .unwrap();
    assert_eq!(result["policy_sha256"], confido_core::sha256(&local_policy));
    assert_eq!(
        result["expected_nonce_base64"],
        template()["context"]["expected_nonce_base64"]
    );
    assert_eq!(
        result["evaluated_at"],
        template()["context"]["evaluation_unix_seconds"]
    );
    assert_eq!(record.artifacts[0].content(), raw_report);
    let path = record.artifacts[0].path().to_owned();
    assert_eq!(fs::read_to_string(&path).unwrap(), raw_report);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(
            fs::metadata(&path).unwrap().permissions().mode() & 0o777,
            0o600
        );
    }
    assert_eq!(
        format!("{record:?}"),
        format!(
        "ExtensionRecord {{ provider: \"confido\", response_sha256: \"{}\", failed: false, .. }}",
        confido_core::sha256(raw.as_bytes())
    )
    );
    assert!(Arc::ptr_eq(&record, &clone.extension_records()[0]));
    let other = server
        .mock("GET", "/another-service-info")
        .with_body(body(None))
        .create_async()
        .await;
    client.get_at("another-service-info").await.unwrap();
    {
        let records = client.extension_records();
        assert_eq!(records.len(), 2);
        assert!(records.iter().any(|r| Arc::ptr_eq(r, &record)));
    }
    other.assert_async().await;
    response.assert_async().await;
    drop(response);
    let missing = server
        .mock("GET", "/service-info")
        .with_body(body(None))
        .create_async()
        .await;
    clone.get().await.unwrap();
    let latest = clone.extension_records().pop().unwrap();
    assert_eq!(
        latest.result.as_ref().unwrap()["status"],
        "missing_evidence"
    );
    assert!(latest.artifacts.is_empty());
    assert!(path.exists()); // explicitly retained historical record owns its file
    drop(record);
    assert!(!path.exists());
    missing.assert_async().await;
}

#[tokio::test]
async fn missing_policy_collects_evidence_and_invalid_inputs_do_not_become_trusted() {
    let mut server = mockito::Server::new_async().await;
    let report = report();
    let response = server
        .mock("GET", "/service-info")
        .with_body(body(Some(&report)))
        .create_async()
        .await;
    let (_dir, _manager, client) = reader(&server.url(), None).await;
    client.get_raw().await.unwrap();
    let record = client.extension_records().pop().unwrap();
    assert_eq!(record.result.as_ref().unwrap()["status"], "not_appraised");
    assert_eq!(record.artifacts[0].content(), report);
    drop(response);
    let malformed = server
        .mock("GET", "/service-info")
        .with_body("PRIVATE_INVALID_JSON")
        .create_async()
        .await;
    assert_eq!(client.get_raw().await.unwrap(), "PRIVATE_INVALID_JSON");
    let failed = client.extension_records().pop().unwrap();
    assert!(failed.error.is_some());
    assert!(failed.result.is_none());
    assert!(failed.artifacts.is_empty());
    assert!(!format!("{failed:?}").contains("PRIVATE_INVALID_JSON"));
    malformed.assert_async().await;
}

#[tokio::test]
async fn older_response_cannot_replace_newer_missing_evidence_or_retained_records_after_http_error()
{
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
        let old = body(Some(&report()));
        let new = body(None);
        let server = std::thread::spawn(move || {
            let (mut baseline, _) = listener.accept().unwrap();
            request(&mut baseline);
            write!(
                baseline,
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                new.len(),
                new
            )
            .unwrap();
            drop(baseline);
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
        let (_dir, _manager, client) = reader(&endpoint, Some(template())).await;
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
        let record = client.extension_records().pop().unwrap();
        assert_eq!(
            record.result.as_ref().unwrap()["status"],
            "missing_evidence"
        );
        assert!(record.artifacts.is_empty());
        if new_status == 503 {
            assert!(Arc::ptr_eq(&retained, &record));
        }
    }
}

#[tokio::test]
async fn near_body_limit_evidence_survives_json_string_transport_expansion() {
    let mut server = mockito::Server::new_async().await;
    let evidence =
        serde_json::to_string(&json!({"value":"\\".repeat((8 << 20) / 2 - 16)})).unwrap();
    let raw = format!("{{\"attestation\":{evidence}}}");
    assert!(raw.len() <= 8 << 20);
    let reply = serde_json::to_vec(&json!({"result":{"status":"not_appraised"},
        "artifacts":[{"name":"evidence","media_type":"application/json","content":evidence}]}))
    .unwrap();
    assert!(reply.len() > 16 << 20); // reproduces the former native-reply bound
    let response = server
        .mock("GET", "/service-info")
        .with_body(raw.clone())
        .create_async()
        .await;
    let (_dir, _manager, client) = reader(&server.url(), None).await;
    assert_eq!(client.get_raw().await.unwrap(), raw);
    let record = client.extension_records().pop().unwrap();
    assert!(record.error.is_none());
    assert_eq!(record.artifacts[0].content(), evidence);
    assert_eq!(
        fs::read_to_string(record.artifacts[0].path()).unwrap(),
        evidence
    );
    response.assert_async().await;
}

#[tokio::test]
async fn endpoint_cache_evicts_files_and_failed_fetches_do_not_consume_its_capacity() {
    let mut server = mockito::Server::new_async().await;
    let response = server
        .mock("GET", "/service-info")
        .with_body(body(Some(&report())))
        .create_async()
        .await;
    let (_directory, _manager, client) = reader(&server.url(), None).await;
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
        .with_body(body(Some(&report())))
        .create_async()
        .await;
    let (_dir, _manager, client) = reader(&server.url(), None).await;
    client.get_at("service-info#first").await.unwrap();
    let old_path = client.extension_records()[0].artifacts[0].path().to_owned();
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
    assert_eq!(
        records[0].result.as_ref().unwrap()["status"],
        "missing_evidence"
    );
    assert!(!old_path.exists());
    second.assert_async().await;
}

#[tokio::test]
async fn aggregate_reply_budget_evicts_old_artifacts_before_endpoint_limit() {
    let mut server = mockito::Server::new_async().await;
    let evidence =
        serde_json::to_string(&json!({"value":"\\".repeat((8 << 20) / 2 - 1024)})).unwrap();
    let raw = body(Some(&evidence));
    let response = server
        .mock("GET", mockito::Matcher::Regex("^/large/[0-9]+$".into()))
        .with_body(raw)
        .expect(5)
        .create_async()
        .await;
    let (_dir, _manager, client) = reader(&server.url(), None).await;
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
                let response = body(Some(&report()));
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
    let (_dir, _manager, client) = reader(&endpoint, None).await;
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
    let (_dir, _manager, reader) = reader(&server.url(), None).await;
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
