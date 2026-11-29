use base64::{engine::general_purpose::STANDARD, Engine};
use ga4gh_sdk::{
    clients::serviceinfo::{ServiceInfo, OBSERVER_CAPABILITY},
    utils::{configuration::Configuration, extension_manager::ExtensionManager},
};
use serde_json::{json, Value};
use std::{env, fs, sync::Arc};

fn local_appraisal() -> Value {
    serde_json::from_slice::<Value>(include_bytes!("observer-configuration.json")).unwrap()
        ["appraisal"]
        .clone()
}
fn report() -> String {
    let bytes = STANDARD
        .decode(
            serde_json::from_slice::<Value>(include_bytes!("synthetic.json")).unwrap()["inputs"]
                ["report"]
                .as_str()
                .unwrap(),
        )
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
    let (_directory, mut manager, client) = reader(&server.url(), Some(local_appraisal())).await;
    let clone = client.clone();
    manager.disable_extension("confido").unwrap(); // retained instance continues
    let info = client.get().await.unwrap();
    assert_eq!(info.id, "PEER_CLAIMED_ID");
    let record = client.extension_records().pop().unwrap();
    assert!(record.error.is_none());
    assert_eq!(record.provider, "confido");
    assert_eq!(record.endpoint, format!("{}/service-info", server.url()));
    assert_eq!(record.response_sha256, confido_core::sha256(raw.as_bytes()));
    let result: Value = serde_json::from_str(record.result.as_ref().unwrap().get()).unwrap();
    let local = local_appraisal();
    let verifier =
        confido_core::PreparedVerifier::from_json(&serde_json::to_vec(&local["verifier"]).unwrap())
            .unwrap();
    let context =
        confido_core::decode_context_json(&serde_json::to_vec(&local["context"]).unwrap()).unwrap();
    assert_eq!(
        result,
        serde_json::to_value(verifier.verify(raw_report.as_bytes(), &context).unwrap()).unwrap()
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
        serde_json::from_str::<Value>(latest.result.as_ref().unwrap().get()).unwrap()["status"],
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
    assert_eq!(
        serde_json::from_str::<Value>(record.result.as_ref().unwrap().get()).unwrap()["status"],
        "not_appraised"
    );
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
