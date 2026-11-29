use ga4gh_sdk::{
    clients::serviceinfo::{ServiceInfo, OBSERVER_CAPABILITY},
    utils::{configuration::Configuration, extension_manager::ExtensionManager},
};
use serde_json::{json, Value};
use std::env;

fn local_appraisal() -> Value {
    serde_json::from_slice::<Value>(include_bytes!("../examples/observer-configuration.json"))
        .unwrap()["appraisal"]
        .clone()
}
fn report() -> String {
    r#"{ "sdk_marker" : [1, 2] }"#.into()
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
async fn extracted_bytes_and_local_configuration_are_delegated_to_the_backend() {
    let mut server = mockito::Server::new_async().await;
    let evidence = report();
    let raw = body(Some(&evidence));
    let raw = format!("{},\"policy\":\"PEER_POLICY\",\"context\":{{\"expected_nonce_base64\":\"PEER_NONCE\",\"evaluation_unix_seconds\":0}}}}", raw.strip_suffix('}').unwrap());
    let response = server
        .mock("GET", "/service-info")
        .with_body(&raw)
        .create_async()
        .await;
    let local = local_appraisal();
    let verifier =
        confido_core::PreparedVerifier::from_json(&serde_json::to_vec(&local["verifier"]).unwrap())
            .unwrap();
    let context =
        confido_core::decode_context_json(&serde_json::to_vec(&local["context"]).unwrap()).unwrap();
    let expected =
        serde_json::to_value(verifier.verify(evidence.as_bytes(), &context).unwrap()).unwrap();
    let (_directory, _manager, client) = reader(&server.url(), Some(local)).await;
    client.get_raw().await.unwrap();
    let record = client.extension_records().pop().unwrap();
    assert!(record.error.is_none());
    let actual: Value = serde_json::from_str(record.result.as_ref().unwrap().get()).unwrap();
    assert_eq!(actual, expected); // transport/delegation, not an expected verdict
    assert_eq!(record.artifacts[0].name, "evidence");
    assert_eq!(record.artifacts[0].media_type, "application/json");
    assert_eq!(record.artifacts[0].content(), evidence);
    response.assert_async().await;
}

#[tokio::test]
async fn collection_mode_and_invalid_json_use_adapter_states() {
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
    response.assert_async().await;
}
