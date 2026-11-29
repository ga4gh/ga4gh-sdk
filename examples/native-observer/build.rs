use ga4gh_extension_protocol::service_info::{CAPABILITY, REVISION};
use std::{env, fs, path::PathBuf};

fn main() {
    let descriptor = serde_json::json!({
        "name": "example-service-info-observer",
        "version": env!("CARGO_PKG_VERSION"),
        "abi_version": 1,
        "target": env::var("TARGET").unwrap(),
        "capabilities": {(CAPABILITY): [REVISION]}
    });
    fs::write(
        PathBuf::from(env::var_os("OUT_DIR").unwrap()).join("descriptor.json"),
        descriptor.to_string(),
    )
    .unwrap();
}
