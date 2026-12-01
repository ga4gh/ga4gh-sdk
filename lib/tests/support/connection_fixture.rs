//! Real native admission callback with file barriers for deterministic lifetime tests.
#[path = "native_fixture.rs"]
mod native_fixture;
use ga4gh_extension_protocol::connection::{Plan, CAPABILITY};
use ga4gh_sdk::utils::{
    configuration::Configuration, extension::HOST_TARGET, extension_manager::ExtensionManager,
};
use sha2::{Digest, Sha512};
use std::{path::Path, time::Duration};

pub async fn install(config: &mut Configuration, directory: &Path, plan: &Plan) {
    // Each library embeds a different barrier path. The host correctly forbids
    // replacing already loaded bytes under the same provider name in-process.
    static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let name = format!(
        "connection-fixture-{}",
        NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    );
    let prefix = directory.join("connection");
    std::fs::write(
        prefix.with_extension("plan"),
        serde_json::to_vec(plan).unwrap(),
    )
    .unwrap();
    let prefix = serde_json::to_string(prefix.to_str().unwrap()).unwrap();
    let library = native_fixture::compile(
        directory,
        &name,
        "1.0.0",
        &[("CONNECTION_FIXTURE", "1"), ("CONNECTION_PREFIX", &prefix)],
        HOST_TARGET,
    );
    let manifest = serde_json::json!({
        "manifest_version":1, "name":name, "version":"1.0.0",
        "target":HOST_TARGET, "abi_version":1, "path":library,
        "digest":Sha512::digest(std::fs::read(&library).unwrap())
            .iter().map(|byte| format!("{byte:02x}")).collect::<String>(),
        "capabilities":{"test":[1,2], (CAPABILITY):[1]},
    });
    let path = directory.join("manifest.json");
    std::fs::write(&path, manifest.to_string()).unwrap();
    let registry = directory.join("extensions.json");
    let mut manager = ExtensionManager::open(&registry).unwrap();
    manager.add_extension(path).await.unwrap();
    manager.enable_extension(&name).unwrap();
    config.extension_registry = Some(registry);
    config.extra.remove("extensions");
}

#[allow(dead_code)] // Used by the live TLS integration suite.
pub async fn wait(directory: &Path, event: &str) {
    tokio::time::timeout(Duration::from_secs(30), async {
        while !directory.join(format!("connection.{event}")).exists() {
            tokio::time::sleep(Duration::from_millis(2)).await;
        }
    })
    .await
    .expect("native fixture event timed out");
}

#[allow(dead_code)] // Used by the live TLS integration suite.
pub fn release(directory: &Path, allow: bool) {
    std::fs::write(
        directory.join("connection.decision"),
        serde_json::json!({"allow":allow}).to_string(),
    )
    .unwrap();
    std::fs::write(directory.join("connection.release"), b"release").unwrap();
}
