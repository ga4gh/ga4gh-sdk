use ga4gh_sdk::{
    clients::serviceinfo::{ServiceInfo, OBSERVER_CAPABILITY},
    utils::{configuration::Configuration, extension_manager::ExtensionManager},
};
use serde_json::{json, Value};
use std::env;

#[path = "support/native.rs"]
mod native;
fn sample_evidence() -> String {
    r#"{ "sdk_marker" : [1, 2] }"#.into()
}
fn body(evidence: Option<&str>) -> String {
    let info = r#""id":"PEER_CLAIMED_ID", "name":"service", "type":{"group":"g","artifact":"tes","version":"1"}, "organization":{"name":"o","url":"https://o.example"},"version":"1""#;
    match evidence {
        Some(evidence) => format!("{{{info},\"evidence\":{evidence}}}"),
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
async fn concurrent_observations_keep_opaque_inputs_and_local_contexts_associated() {
    let mut server = mockito::Server::new_async().await;
    let mut cases = Vec::new();
    for name in ["measured", "strict-negative"] {
        let evidence = String::from_utf8(native::fixture(name, "wire.json")).unwrap();
        let raw = body(Some(&evidence));
        let raw = format!(
            "{},\"policy\":\"PEER_POLICY\",\"context\":{{\"nonce\":\"PEER_NONCE\"}}}}",
            raw.strip_suffix('}').unwrap()
        );
        let response = server
            .mock("GET", format!("/{name}/service-info").as_str())
            .with_body(&raw)
            .create_async()
            .await;
        let config = native::configuration(name);
        let (directory, manager, client) = reader(
            &format!("{}/{name}", server.url()),
            Some(config["appraisal"].clone()),
        )
        .await;
        cases.push((directory, manager, client, config, evidence, response, name));
    }
    let (first, second) = tokio::join!(cases[0].2.get_raw(), cases[1].2.get_raw());
    first.unwrap();
    second.unwrap();
    for (_directory, _manager, client, config, evidence, response, name) in cases {
        let record = client.extension_records().pop().unwrap();
        assert!(record.error.is_none());
        let actual: Value = serde_json::from_str(record.result.as_ref().unwrap().get()).unwrap();
        assert_eq!(
            native::tier(&actual["ear"]),
            if name.ends_with("negative") {
                "contraindicated"
            } else {
                "affirming"
            }
        );
        let app = &config["appraisal"];
        let request = confido_core::snapshot_request_from_wire(
            serde_json::from_value(app["selection"]["context"].clone()).unwrap(),
            evidence.as_bytes(),
            &serde_json::from_value::<Vec<u8>>(app["certificate_table"].clone()).unwrap(),
            &serde_json::from_value::<[u8; 32]>(app["attempt"]["nonce"].clone()).unwrap(),
            app["selection"]["material_sha256"].as_str().unwrap(),
            app["selection"]["model_sha256"].as_str().unwrap(),
        )
        .unwrap();
        assert_eq!(
            actual["source_sha256"],
            confido_core::sha256(evidence.as_bytes())
        );
        assert_eq!(actual["request_sha256"], confido_core::sha256(&request));
        assert_ne!(actual["source_sha256"], actual["request_sha256"]);
        assert_eq!(record.artifacts[0].name, "evidence");
        assert_eq!(record.artifacts[0].media_type, "application/json");
        assert_eq!(record.artifacts[0].content(), evidence);
        response.assert_async().await;
    }
}

#[tokio::test]
async fn collection_mode_and_invalid_json_use_adapter_states() {
    let mut server = mockito::Server::new_async().await;
    let evidence = sample_evidence();
    let response = server
        .mock("GET", "/service-info")
        .with_body(body(Some(&evidence)))
        .create_async()
        .await;
    let (_dir, _manager, client) = reader(&server.url(), None).await;
    client.get_raw().await.unwrap();
    let record = client.extension_records().pop().unwrap();
    assert_eq!(
        serde_json::from_str::<Value>(record.result.as_ref().unwrap().get()).unwrap()["status"],
        "not_appraised"
    );
    assert_eq!(record.artifacts[0].content(), evidence);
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
async fn appraisal_failure_retains_exact_source_and_safe_classification() {
    let mut server = mockito::Server::new_async().await;
    let evidence = r#"{ "PRIVATE_UNSUPPORTED_WIRE" : true }"#;
    let response = server
        .mock("GET", "/service-info")
        .with_body(body(Some(evidence)))
        .create_async()
        .await;
    let (_directory, _manager, client) = reader(
        &server.url(),
        Some(native::configuration("measured")["appraisal"].clone()),
    )
    .await;
    client.get_raw().await.unwrap();
    let record = client.extension_records().pop().unwrap();
    assert!(record.error.is_none());
    let result: Value = serde_json::from_str(record.result.as_ref().unwrap().get()).unwrap();
    assert_eq!(result["status"], "appraisal_error");
    assert_eq!(result["error"]["stage"], "request_mapping");
    assert!(!result.to_string().contains("PRIVATE_UNSUPPORTED_WIRE"));
    assert_eq!(record.artifacts[0].content(), evidence);
    response.assert_async().await;
}

#[tokio::test]
async fn near_body_limit_evidence_survives_json_string_transport_expansion() {
    let mut server = mockito::Server::new_async().await;
    let evidence =
        serde_json::to_string(&json!({"value":"\\".repeat((8 << 20) / 2 - 16)})).unwrap();
    let raw = format!("{{\"evidence\":{evidence}}}");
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
