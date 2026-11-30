//! Read required-mode settings from a caller-selected file and service section.
use ga4gh_sdk::utils::{configuration::Configuration, transport::Transport};

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let mut args = std::env::args().skip(1);
    let path = args
        .next()
        .ok_or_else(|| anyhow::anyhow!("usage: session-bound-request CONFIG SECTION"))?;
    let section = args
        .next()
        .ok_or_else(|| anyhow::anyhow!("missing service section"))?;
    let config = Configuration::from_path(path, &section)?;
    let selected = config
        .extra_as::<ga4gh_sdk::utils::configuration::ServiceExtensionsConfiguration>("extensions")?
        .unwrap_or_default();
    anyhow::ensure!(
        selected.entries().iter().any(|entry| entry.required
            && entry
                .capabilities
                .contains_key(ga4gh_sdk::utils::connection::CAPABILITY)),
        "a required connection extension must be configured"
    );
    let body = Transport::new(&config).get("service-info", None).await?;
    println!("{body}");
    Ok(())
}
