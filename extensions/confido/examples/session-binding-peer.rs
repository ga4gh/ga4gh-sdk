//! Local transport fixture for the downstream example; no TEE evidence is used.
#[path = "../tests/support/session_binding.rs"]
mod support;

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let path = std::env::args()
        .nth(1)
        .ok_or("usage: session-binding-peer CONFIG_OUTPUT_PATH")?;
    let peer = support::Peer::start(support::Mode::Good).await;
    // Only the public certificate and verification key leave the in-memory peer.
    // The bearer token is a fixed test marker, never a real application credential.
    let config = serde_json::json!({"TES": {
        "base_path": peer.config.base_path.as_str(),
        "bearer_access_token": "SECRET-SERVICE-TOKEN",
        "extensions": peer.config.extra["extensions"],
    }});
    // Refuse to overwrite an existing caller configuration.
    let mut output = std::fs::OpenOptions::new()
        .create_new(true)
        .write(true)
        .open(&path)?;
    use std::io::Write;
    output.write_all(serde_json::to_string_pretty(&config)?.as_bytes())?;
    let path = std::path::Path::new(&path);
    let registry = path.with_file_name("extensions.json");
    let mut manager = ga4gh_sdk::utils::extension_manager::ExtensionManager::open(registry)?;
    let manifest = std::env::var_os("GA4GH_CONFIDO_MANIFEST")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| {
            std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../target/confido-package/manifest.json")
        });
    manager.add_extension(manifest).await?;
    manager.enable_extension("confido")?;
    println!(
        "Fixture listening at {}; stop with Ctrl-C",
        peer.config.base_path
    );
    tokio::signal::ctrl_c().await?;
    Ok(())
}
