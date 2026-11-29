use base64::{engine::general_purpose::STANDARD, Engine};
use ga4gh_sdk::utils::{extension::ExtensionErrorKind, extension_manager::ExtensionManager};
use serde_json::{json, Value};
use std::{env, fs};

const CAPABILITY: &str = "ga4gh.attestation.verifier";
// A real backend invocation without Evidence. Its appraisal outcome is not an SDK
// assertion: the contract here is delegation and unchanged result serialization.
fn invocation() -> Vec<u8> {
    let configuration: Value =
        serde_json::from_slice(include_bytes!("../examples/observer-configuration.json")).unwrap();
    let local = &configuration["appraisal"];
    let mut request = local["verifier"].clone();
    request["schema_version"] = json!(confido_core::INPUT_SCHEMA_VERSION);
    request["inputs"]["report"] = json!("");
    request["context"] = local["context"].clone();
    serde_json::to_vec(&request).unwrap()
}

#[tokio::test]
async fn one_registered_method_calls_confido_from_the_existing_sdk_api() {
    let dir = tempfile::tempdir().unwrap();
    let mut manager = ExtensionManager::with_paths(
        dir.path().join("registry.json"),
        dir.path().join("installed"),
    )
    .unwrap();
    manager
        .add_extension(env::var("GA4GH_CONFIDO_MANIFEST").expect("run make confido-extension"))
        .await
        .unwrap();
    manager.enable_extension("confido").unwrap();
    let resolved = manager
        .resolve(
            "confido",
            None,
            None,
            &[(CAPABILITY.into(), vec![1])].into(),
        )
        .unwrap();
    let instance = unsafe { manager.create_instance(&resolved, b"{}") }.unwrap();
    let method = instance.method(CAPABILITY, "appraise").unwrap();
    let support = confido_core::supported_profiles();
    let metadata = &instance.descriptor().capability_metadata[CAPABILITY][&1];
    assert_eq!(metadata["scope"], support.scope);
    assert_eq!(
        metadata["input_schema_versions"],
        json!(support.input_schema_versions)
    );
    assert_eq!(
        metadata["policy_schema_versions"],
        json!(support.policy_schema_versions)
    );
    assert_eq!(
        metadata["input_schema"],
        format!(
            "confido.verification-input/{}",
            confido_core::INPUT_SCHEMA_VERSION
        )
    );
    assert_eq!(
        metadata["configuration_schema_versions"],
        json!(support.configuration_schema_versions())
    );
    let advertised = metadata["profiles"].as_array().unwrap();
    assert_eq!(advertised.len(), support.profiles.len());
    for (actual, expected) in advertised.iter().zip(support.profiles) {
        assert_eq!(actual["profile"], expected.profile);
        assert_eq!(actual["wire_versions"], json!(expected.wire_versions));
        assert_eq!(actual["binding_profiles"], json!([]));
    }

    let input = invocation();
    let expected =
        serde_json::to_value(confido_core::verify_request_json(&input).unwrap()).unwrap();
    let result: Value = serde_json::from_slice(&method.call(&input).unwrap()).unwrap();
    assert_eq!(result, expected);
    let mut parity = vec![json!({"input":STANDARD.encode(&input), "result":result})];
    let error = method.call(b"PRIVATE_BAD_INPUT").unwrap_err();
    assert_eq!(error.status, Some(1));
    assert!(!format!("{error:?} {error}").contains("PRIVATE_BAD_INPUT"));
    parity.push(json!({"input":STANDARD.encode(b"PRIVATE_BAD_INPUT"), "error_status":1}));

    // Invalid local configuration fails at creation, before HTTP observation.
    let resolved = manager
        .resolve("confido", None, None, &Default::default())
        .unwrap();
    let configuration = br#"{"appraisal":{"verifier":"PRIVATE_BAD_CONFIGURATION","context":{}}}"#;
    let error = unsafe { manager.create_instance(&resolved, configuration) }.unwrap_err();
    assert_eq!(error.kind, ExtensionErrorKind::InitializationFailed);
    assert_eq!(error.status, Some(1));
    assert!(!format!("{error:?} {error}").contains("PRIVATE_BAD_CONFIGURATION"));
    parity.push(json!({"configuration":STANDARD.encode(configuration), "error_status":1}));
    let error = instance
        .invoke(CAPABILITY, "verify_bound", &input)
        .unwrap_err();
    assert_eq!(error.status, Some(2)); // no fallback to standalone appraisal

    if let Some(path) = env::var_os("GA4GH_CONFIDO_PARITY") {
        fs::write(path, serde_json::to_vec(&parity).unwrap()).unwrap();
    }
}
