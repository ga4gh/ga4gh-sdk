use base64::{engine::general_purpose::STANDARD, Engine};
use ga4gh_sdk::utils::{
    configuration::Configuration, extension::ExtensionErrorKind,
    extension_manager::ExtensionManager,
};
use serde_json::{json, Value};
use std::{env, fs};

const CAPABILITY: &str = "ga4gh.attestation.verifier";
const SIGNED: &[u8] = include_bytes!("synthetic.json");

fn changed(edit: impl FnOnce(&mut Value)) -> Vec<u8> {
    let mut value = serde_json::from_slice(SIGNED).unwrap();
    edit(&mut value);
    serde_json::to_vec(&value).unwrap()
}

fn part(value: &mut Value, key: &str, edit: impl FnOnce(&mut Value)) {
    let bytes = STANDARD.decode(value.as_str().unwrap()).unwrap();
    let mut decoded: Value = serde_json::from_slice(&bytes).unwrap();
    edit(&mut decoded[key]);
    *value = json!(STANDARD.encode(serde_json::to_vec(&decoded).unwrap()));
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
    let advertised = metadata["profiles"].as_array().unwrap();
    assert_eq!(advertised.len(), support.profiles.len());
    for (actual, expected) in advertised.iter().zip(support.profiles) {
        assert_eq!(actual["profile"], expected.profile);
        assert_eq!(actual["wire_versions"], json!(expected.wire_versions));
        assert_eq!(actual["binding_profiles"], json!([]));
    }

    let corrupt = changed(|input| {
        part(&mut input["inputs"]["report"], "evidence", |evidence| {
            let byte = &mut evidence["quote"]["signature"][0];
            *byte = json!(byte.as_u64().unwrap() ^ 1);
        })
    });
    // Re-enroll a different reference while keeping signatures valid. This must
    // reach and fail the measurement comparison, rather than just a digest check.
    let wrong_reference = changed(|input| {
        part(
            &mut input["inputs"]["reference"],
            "ima_measurements",
            |entries| {
                entries[0]["filedata_hash"] = json!("00".repeat(32));
            },
        );
        let reference = STANDARD
            .decode(input["inputs"]["reference"].as_str().unwrap())
            .unwrap();
        part(&mut input["policy"], "reference", |reference_policy| {
            reference_policy["sha256"] = json!(confido_core::sha256(&reference));
        });
    });
    let nonce = changed(|input| {
        input["context"]["expected_nonce_base64"] = json!(STANDARD.encode([255; 32]))
    });
    let unsupported = changed(|input| {
        part(&mut input["inputs"]["report"], "wireVersion", |v| {
            *v = json!(2)
        })
    });
    let missing = changed(|input| input["inputs"]["amd_chain"] = json!(""));
    let cases = [
        (SIGNED.to_vec(), "verified", "reference_match"),
        (corrupt, "invalid_evidence", "quote_binding_invalid"),
        (wrong_reference, "policy_mismatch", "measurement_mismatch"),
        (nonce, "invalid_evidence", "quote_binding_invalid"),
        (
            unsupported,
            "unsupported_profile",
            "unsupported_wire_version",
        ),
        (missing, "incomplete_input", "missing_input"),
    ];
    let mut parity = vec![];
    for (input, status, reason) in &cases {
        let result: Value = serde_json::from_slice(&method.call(input).unwrap()).unwrap();
        assert_eq!(result["status"], *status);
        assert_eq!(result["reason"], *reason);
        assert_eq!(result["scope"], "evidence_only");
        let envelope: Value = serde_json::from_slice(input).unwrap();
        let report = STANDARD
            .decode(envelope["inputs"]["report"].as_str().unwrap())
            .unwrap();
        assert_eq!(result["report_sha256"], confido_core::sha256(&report));
        assert_eq!(
            result["expected_nonce_base64"],
            envelope["context"]["expected_nonce_base64"]
        );
        parity.push(json!({"input":STANDARD.encode(input), "result":result}));
    }
    let error = method.call(b"PRIVATE_BAD_INPUT").unwrap_err();
    assert_eq!(error.status, Some(1));
    assert!(!format!("{error:?} {error}").contains("PRIVATE_BAD_INPUT"));
    let missing_context = changed(|input| {
        input.as_object_mut().unwrap().remove("context");
    });
    assert_eq!(method.call(&missing_context).unwrap_err().status, Some(1));
    for unsupported in [
        changed(|i| {
            part(&mut i["policy"], "profile", |p| {
                *p = json!("unsupported/99")
            })
        }),
        changed(|i| part(&mut i["policy"], "schema_version", |v| *v = json!(99))),
        changed(|i| i["schema_version"] = json!(99)),
    ] {
        let error = method.call(&unsupported).unwrap_err();
        assert_eq!(error.status, Some(4));
        parity.push(json!({"input": STANDARD.encode(unsupported), "error_status":4}));
    }
    for invalid in [
        changed(|i| i["policy"] = json!(STANDARD.encode(b"PRIVATE_BAD_POLICY"))),
        changed(|i| i["context"]["evaluation_unix_seconds"] = json!(-1)),
        changed(|i| {
            i["inputs"]["report"] = json!(STANDARD.encode(vec![0; confido_core::MAX_BODY + 1]))
        }),
    ] {
        assert_eq!(method.call(&invalid).unwrap_err().status, Some(1));
    }
    // Delegation preserves Confido's canonical version/error semantics at the ABI.
    // Policy is base64, so the only literal schema_version is the outer field.
    let envelope = String::from_utf8(changed(|_| {})).unwrap();
    assert_eq!(envelope.matches("\"schema_version\":2").count(), 1);
    let huge_version = envelope
        .replacen(
            "\"schema_version\":2",
            "\"schema_version\":18446744073709551616",
            1,
        )
        .into_bytes();
    let fractional_version = changed(|i| i["schema_version"] = json!(2.0));
    for (input, expected) in [(huge_version, 4), (fractional_version, 1)] {
        let error = method.call(&input).unwrap_err();
        assert_eq!(error.kind, ExtensionErrorKind::InvocationFailed);
        assert_eq!(error.status, Some(expected));
        parity.push(json!({"input": STANDARD.encode(input), "error_status":expected}));
    }
    // Local templates are decoded once at creation, before any HTTP observation.
    let resolved = manager
        .resolve("confido", None, None, &Default::default())
        .unwrap();
    for (template, expected) in [
        (
            changed(|i| i["context"]["expected_nonce_base64"] = json!("PRIVATE_BAD_NONCE")),
            1,
        ),
        (changed(|i| i["schema_version"] = json!(99)), 4),
    ] {
        let template: Value = serde_json::from_slice(&template).unwrap();
        let configuration = serde_json::to_vec(&json!({"appraisal":template})).unwrap();
        let error = unsafe { manager.create_instance(&resolved, &configuration) }.unwrap_err();
        assert_eq!(error.kind, ExtensionErrorKind::InitializationFailed);
        assert_eq!(error.status, Some(expected));
        assert!(!format!("{error:?} {error}").contains("PRIVATE_BAD_NONCE"));
        parity
            .push(json!({"configuration":STANDARD.encode(configuration), "error_status":expected}));
    }
    let error = instance
        .invoke(CAPABILITY, "verify_bound", SIGNED)
        .unwrap_err();
    assert_eq!(error.status, Some(2)); // no fallback to standalone appraisal

    std::thread::scope(|threads| {
        for (input, expected, _) in &cases {
            let method = &method;
            threads.spawn(move || {
                let result: Value = serde_json::from_slice(&method.call(input).unwrap()).unwrap();
                assert_eq!(result["status"], *expected);
            });
        }
    });
    manager.disable_extension("confido").unwrap();
    assert!(unsafe { manager.from_configuration(&config) }.is_err());
    drop(manager);
    drop(instances);
    assert_eq!(
        serde_json::from_slice::<Value>(&method.call(SIGNED).unwrap()).unwrap()["status"],
        "verified"
    );
    if let Some(path) = env::var_os("GA4GH_CONFIDO_PARITY") {
        fs::write(path, serde_json::to_vec(&parity).unwrap()).unwrap();
    }
}
