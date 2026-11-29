use serde_json::json;
use std::{env, fs, path::PathBuf};

fn main() {
    let descriptor = json!({
        "name": "confido", "version": env!("CARGO_PKG_VERSION"),
        "abi_version": 1, "target": env::var("TARGET").unwrap(),
        "capabilities": {"ga4gh.attestation.verifier": [1], "ga4gh.service-info.observer": [1]},
        "capability_metadata": {"ga4gh.attestation.verifier": {"1": {
            "operations": ["appraise"], "input_schema": "confido.verification-input/2",
            "profiles": [{"profile": "azure-snp-vtpm-ima/1", "wire_versions": [1], "binding_profiles": []}],
            "scope": "evidence_only"
        }}}
    });
    fs::write(
        PathBuf::from(env::var_os("OUT_DIR").unwrap()).join("descriptor.json"),
        descriptor.to_string(),
    )
    .unwrap();
}
