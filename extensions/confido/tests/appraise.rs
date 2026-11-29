use base64::{engine::general_purpose::STANDARD, Engine};
use ga4gh_sdk::utils::{
    configuration::Configuration, extension::ExtensionErrorKind,
    extension_manager::ExtensionManager,
};
use serde_json::{json, Value};
use std::{env, fs};

const CAPABILITY: &str = "ga4gh.attestation.verifier";
const SIGNED: &[u8] = include_bytes!("synthetic.json");
const NEGATIVE: &[u8] = include_bytes!("negative.json");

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
    assert!(manager
        .resolve("confido", None, None, &Default::default())
        .is_err());
    manager.enable_extension("confido").unwrap();
    assert_eq!(
        manager
            .resolve(
                "confido",
                None,
                None,
                &[(CAPABILITY.into(), vec![2])].into()
            )
            .unwrap_err()
            .kind,
        ExtensionErrorKind::MissingCapability
    );

    // A host selects configured extensions once, then calls the capability at its
    // hook. Neither Configuration nor ExtensionManager knows an Evidence model.
    let mut config = Configuration::new("https://service.example/".parse().unwrap());
    config.extra.insert(
        "extensions".into(),
        json!([{"name":"confido", "required":true,
        "capabilities":{CAPABILITY:[1]}, "configuration":{}}]),
    );
    let instances = unsafe { manager.from_configuration(&config).unwrap() };
    let instance = instances
        .iter()
        .find(|i| i.capabilities().contains_key(CAPABILITY))
        .unwrap();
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

    // Confido owns fixture meanings and the complete crypto/decoder matrix.
    // The adapter must delegate and preserve the complete typed result.
    let cases = [SIGNED, NEGATIVE];
    let mut parity = vec![];
    for input in cases {
        let expected =
            serde_json::to_value(confido_core::verify_request_json(input).unwrap()).unwrap();
        let result: Value = serde_json::from_slice(&method.call(input).unwrap()).unwrap();
        assert_eq!(result, expected);
        parity.push(json!({"input":STANDARD.encode(input), "result":result}));
    }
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
        .invoke(CAPABILITY, "verify_bound", SIGNED)
        .unwrap_err();
    assert_eq!(error.status, Some(2)); // no fallback to standalone appraisal

    std::thread::scope(|threads| {
        for input in cases {
            let method = &method;
            threads.spawn(move || {
                let result: Value = serde_json::from_slice(&method.call(input).unwrap()).unwrap();
                assert_eq!(
                    result,
                    serde_json::to_value(confido_core::verify_request_json(input).unwrap())
                        .unwrap()
                );
            });
        }
    });
    manager.disable_extension("confido").unwrap();
    assert!(unsafe { manager.from_configuration(&config) }.is_err());
    drop(manager);
    drop(instances);
    assert_eq!(
        serde_json::from_slice::<Value>(&method.call(SIGNED).unwrap()).unwrap(),
        parity[0]["result"]
    );
    if let Some(path) = env::var_os("GA4GH_CONFIDO_PARITY") {
        fs::write(path, serde_json::to_vec(&parity).unwrap()).unwrap();
    }
}
