#![allow(dead_code)]
//! Public SDK setup and private fixtures exported from Confido's owning tests.
use ga4gh_sdk::utils::extension_manager::ExtensionManager;
use serde_json::Value;
use std::{env, fs, path::PathBuf};

pub const CAPABILITY: &str = "ga4gh.attestation.verifier";
pub fn fixture(name: &str, file: &str) -> Vec<u8> {
    fs::read(
        PathBuf::from(env::var_os("GA4GH_CONFIDO_FIXTURES").expect("run make confido-extension"))
            .join(name)
            .join(file),
    )
    .unwrap()
}
pub fn configuration(name: &str) -> Value {
    serde_json::from_slice(&fixture(name, "configuration.json")).unwrap()
}
pub async fn manager() -> (tempfile::TempDir, ExtensionManager) {
    let dir = tempfile::tempdir().unwrap();
    let mut manager = ExtensionManager::with_paths(
        dir.path().join("registry.json"),
        dir.path().join("installed"),
    )
    .unwrap();
    manager
        .add_extension(env::var_os("GA4GH_CONFIDO_MANIFEST").expect("run make confido-extension"))
        .await
        .unwrap();
    manager.enable_extension("confido").unwrap();
    (dir, manager)
}
pub fn resolve(manager: &ExtensionManager) -> ga4gh_sdk::utils::extension::ResolvedExtension {
    manager
        .resolve(
            "confido",
            None,
            None,
            &[(CAPABILITY.into(), vec![2])].into(),
        )
        .unwrap()
}
pub fn tier(result: &Value) -> &str {
    result["claims"]["submods"]["SEVSNP"]["ear.status"]
        .as_str()
        .unwrap()
}
