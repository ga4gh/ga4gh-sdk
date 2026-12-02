//! Real packaged native appraisal and EAR admission through the public SDK.
#[path = "support/native.rs"]
mod support;
use base64::{engine::general_purpose::STANDARD, Engine};
use serde_json::{json, Value};
use support::*;

#[tokio::test]
async fn public_sdk_preserves_signed_positive_negative_and_exact_request_identity() {
    let (_dir, manager) = manager().await;
    let resolved = resolve(&manager);
    let mut parity = Vec::new();
    for name in [
        "enrolled",
        "measured",
        "strict",
        "measured-negative",
        "strict-negative",
    ] {
        let config = configuration(name);
        let request = fixture(name, "request.json");
        let instance =
            unsafe { manager.create_instance(&resolved, &serde_json::to_vec(&config).unwrap()) }
                .unwrap();
        let metadata = &instance.descriptor().capability_metadata[CAPABILITY][&2];
        assert_eq!(metadata["native_c_abi"], 3);
        assert_eq!(metadata["native_embedded"], true);
        assert_eq!(metadata["scope"], "evidence_only");
        let notices: Value =
            serde_json::from_slice(&instance.invoke(CAPABILITY, "notices", b"").unwrap()).unwrap();
        let archive = STANDARD
            .decode(notices["archive_base64"].as_str().unwrap())
            .unwrap();
        assert_eq!(
            metadata["native_notices_sha256"],
            confido_core::sha256(&archive)
        );
        assert!(archive.starts_with(b"PK"));
        let result: Value =
            serde_json::from_slice(&instance.invoke(CAPABILITY, "appraise", &request).unwrap())
                .unwrap();
        let expected = if name.ends_with("negative") {
            "contraindicated"
        } else {
            "affirming"
        };
        assert_eq!(tier(&result), expected);
        let association = &result["claims"]["submods"]["SEVSNP"]["ear.veraison.annotated-evidence"]
            ["confido-native-v4"];
        assert_eq!(
            association["request_sha256"],
            confido_core::sha256(&request)
        );
        assert_eq!(
            association["material_sha256"],
            config["appraisal"]["selection"]["material_sha256"]
        );
        assert_eq!(
            association["model_sha256"],
            config["appraisal"]["selection"]["model_sha256"]
        );
        // Authenticate the returned token again through the independently
        // configured result-only operation, preserving original request bytes.
        let input = json!({"request_base64":STANDARD.encode(&request),"token":result["token"]});
        let admitted: Value = serde_json::from_slice(
            &instance
                .invoke(CAPABILITY, "admit", &serde_json::to_vec(&input).unwrap())
                .unwrap(),
        )
        .unwrap();
        assert_eq!(admitted, result);
        parity.push(json!({"name":name,"status":expected,"association":association}));
    }
    if let Some(path) = std::env::var_os("GA4GH_CONFIDO_PARITY") {
        std::fs::write(path, serde_json::to_vec(&parity).unwrap()).unwrap();
    }
}

#[tokio::test]
async fn local_pins_and_signed_ear_failures_are_not_appraisal_results() {
    let (_dir, manager) = manager().await;
    let resolved = resolve(&manager);
    let request = fixture("strict", "request.json");
    let token = String::from_utf8(fixture("strict", "token.jwt")).unwrap();
    let original = configuration("strict");
    for field in ["material_sha256", "model_sha256", "context"] {
        let mut config = original.clone();
        config["appraisal"]["selection"][field] = if field == "context" {
            json!("attested-snapshot/2")
        } else {
            json!("0".repeat(64))
        };
        let error =
            unsafe { manager.create_instance(&resolved, &serde_json::to_vec(&config).unwrap()) }
                .unwrap_err();
        assert_eq!(error.status, Some(4));
    }
    for case in [
        "signature",
        "key",
        "nonce",
        "profile",
        "material",
        "model",
        "expired",
        "future",
    ] {
        let mut config = original.clone();
        config["appraisal"]
            .as_object_mut()
            .unwrap()
            .remove("native");
        let mut changed = token.clone();
        match case {
            "signature" => {
                let signature_start = changed.rfind('.').unwrap() + 1;
                let mut bytes = changed.into_bytes();
                bytes[signature_start] = if bytes[signature_start] == b'A' {
                    b'B'
                } else {
                    b'A'
                };
                changed = String::from_utf8(bytes).unwrap();
            }
            "key" => config["appraisal"]["selection"]["verifier_key"] = json!([0; 32].to_vec()),
            "nonce" => config["appraisal"]["attempt"]["nonce"] = json!([0; 32].to_vec()),
            "profile" => config["appraisal"]["selection"]["context"] = json!("attested-snapshot/2"),
            "material" => {
                config["appraisal"]["selection"]["material_sha256"] = json!("0".repeat(64))
            }
            "model" => config["appraisal"]["selection"]["model_sha256"] = json!("0".repeat(64)),
            "expired" => {
                config["appraisal"]["attempt"]["not_before"] = json!(0);
                config["appraisal"]["attempt"]["not_after"] = json!(1);
            }
            "future" => {
                config["appraisal"]["attempt"]["not_before"] = json!(i64::MAX - 1);
                config["appraisal"]["attempt"]["not_after"] = json!(i64::MAX);
            }
            _ => unreachable!(),
        }
        let instance =
            unsafe { manager.create_instance(&resolved, &serde_json::to_vec(&config).unwrap()) }
                .unwrap();
        let invoke = |request: &[u8]| {
            let bytes = serde_json::to_vec(
                &json!({"request_base64":STANDARD.encode(request),"token":changed}),
            )
            .unwrap();
            instance.invoke(CAPABILITY, "admit", &bytes).unwrap_err()
        };
        let mapped = ["nonce", "profile", "material", "model"].contains(&case);
        assert_eq!(
            invoke(&request).status,
            Some(if mapped { 1 } else { 5 }),
            "local case {case}"
        );
        if mapped {
            // A self-consistent new local request still cannot admit an EAR
            // signed for the original request/selection/nonce.
            let mut other: Value = serde_json::from_slice(&request).unwrap();
            match case {
                "nonce" => other["nonce"] = json!(STANDARD.encode([0u8; 32])),
                "profile" => {
                    other["context"] = config["appraisal"]["selection"]["context"].clone();
                    let context: confido_core::SnapshotContext =
                        serde_json::from_value(other["context"].clone()).unwrap();
                    other["evidence"]["profile"] = json!(context.profile());
                }
                "material" => other["material_sha256"] = json!("0".repeat(64)),
                "model" => other["model_sha256"] = json!("0".repeat(64)),
                _ => unreachable!(),
            }
            assert_eq!(
                invoke(&serde_json::to_vec(&other).unwrap()).status,
                Some(5),
                "signed case {case}"
            );
        }
    }
}

#[tokio::test]
async fn distinct_native_selections_are_isolated_across_threads() {
    let (_dir, manager) = manager().await;
    let resolved = resolve(&manager);
    let instances: Vec<_> = ["measured", "strict-negative"]
        .iter()
        .map(|name| {
            let instance = unsafe {
                manager.create_instance(
                    &resolved,
                    &serde_json::to_vec(&configuration(name)).unwrap(),
                )
            }
            .unwrap();
            (
                instance,
                fixture(name, "request.json"),
                name.ends_with("negative"),
            )
        })
        .collect();
    // Drop the last SDK instances on worker threads, then exit the creating
    // test thread. Native/Rust thread cleanup must still have mapped code.
    let tasks: Vec<_> = instances
        .into_iter()
        .map(|(instance, request, negative)| {
            std::thread::spawn(move || {
                for _ in 0..4 {
                    let output = instance.invoke(CAPABILITY, "appraise", &request).unwrap();
                    assert_eq!(
                        tier(&serde_json::from_slice(&output).unwrap()),
                        if negative {
                            "contraindicated"
                        } else {
                            "affirming"
                        }
                    );
                }
            })
        })
        .collect();
    for task in tasks {
        task.join().unwrap();
    }
}

/// The host bounds the envelope independently of its decoded request/token.
#[tokio::test]
async fn maximum_request_survives_admission_base64_expansion() {
    let (_dir, manager) = manager().await;
    let resolved = resolve(&manager);
    let instance = unsafe {
        manager.create_instance(
            &resolved,
            &serde_json::to_vec(&configuration("measured")).unwrap(),
        )
    }
    .unwrap();
    let mut request = fixture("measured", "request.json");
    request.resize(confido_core::MAX_TOKEN, b' ');
    let result: Value =
        serde_json::from_slice(&instance.invoke(CAPABILITY, "appraise", &request).unwrap())
            .unwrap();
    assert_eq!(tier(&result), "affirming");
    let admission = serde_json::to_vec(
        &json!({"request_base64":STANDARD.encode(&request), "token":result["token"]}),
    )
    .unwrap();
    assert!(admission.len() > confido_core::MAX_TOKEN);
    let admitted: Value =
        serde_json::from_slice(&instance.invoke(CAPABILITY, "admit", &admission).unwrap()).unwrap();
    assert_eq!(admitted, result);
    request.push(b' ');
    assert_eq!(
        instance
            .invoke(CAPABILITY, "appraise", &request)
            .unwrap_err()
            .status,
        Some(1)
    );
    let oversized = serde_json::to_vec(
        &json!({"request_base64":STANDARD.encode(&request), "token":result["token"]}),
    )
    .unwrap();
    assert_eq!(
        instance
            .invoke(CAPABILITY, "admit", &oversized)
            .unwrap_err()
            .status,
        Some(1)
    );
    let oversized_token = serde_json::to_vec(&json!({
        "request_base64":STANDARD.encode(fixture("measured", "request.json")),
        "token":"A".repeat(confido_core::MAX_TOKEN + 1)
    }))
    .unwrap();
    assert_eq!(
        instance
            .invoke(CAPABILITY, "admit", &oversized_token)
            .unwrap_err()
            .status,
        Some(1)
    );
}
