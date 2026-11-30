use ga4gh_extension_protocol::service_info::{CAPABILITY, REVISION};
use serde_json::json;
use std::{env, fs, path::PathBuf};

fn main() {
    let support = confido_core::supported_profiles();
    let profiles: Vec<_> = support
        .profiles
        .iter()
        .map(|profile| {
            json!({
                "profile": profile.profile, "wire_versions": profile.wire_versions,
                // This adapter exposes appraisal only; bound operations are unsupported.
                "binding_profiles": []
            })
        })
        .collect();
    let descriptor = json!({
        "name": "confido", "version": env!("CARGO_PKG_VERSION"),
        "abi_version": 1, "target": env::var("TARGET").unwrap(),
        "capabilities": {"ga4gh.attestation.verifier": [1], (CAPABILITY): [REVISION], (ga4gh_extension_protocol::connection::CAPABILITY): [1]},
        "capability_metadata": {"ga4gh.attestation.verifier": {"1": {
            "operations": ["appraise"],
            "input_schema": format!("confido.verification-input/{}", confido_core::INPUT_SCHEMA_VERSION),
            "input_schema_versions": support.input_schema_versions,
            "configuration_schema_versions": support.configuration_schema_versions(),
            "policy_schema_versions": support.policy_schema_versions,
            "profiles": profiles, "scope": support.scope
        }}}
    });
    fs::write(
        PathBuf::from(env::var_os("OUT_DIR").unwrap()).join("descriptor.json"),
        descriptor.to_string(),
    )
    .unwrap();
}
