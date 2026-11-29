use anyhow::{Context, Result};
use ga4gh_sdk::{
    clients::serviceinfo::{ServiceInfo, OBSERVER_CAPABILITY},
    utils::{configuration::Configuration, extension_manager::ExtensionManager},
};
use std::{env, fs};

#[tokio::main]
async fn main() -> Result<()> {
    let mut args = env::args_os().skip(1);
    let registry = args.next().context("expected extension registry path")?;
    let root = args.next().context("expected service API root")?;
    let local = args
        .next()
        .context("expected local observer configuration JSON")?;
    let manager = ExtensionManager::open(registry)?;
    let resolved = manager.resolve(
        "confido",
        None,
        None,
        &[(OBSERVER_CAPABILITY.into(), vec![1])].into(),
    )?;
    let configuration = fs::read(local)?;
    let observer = unsafe { manager.create_instance(&resolved, &configuration)? };
    let config = Configuration::new(root.to_str().context("API root must be UTF-8")?.parse()?);
    let reader = ServiceInfo::new(&config)?.with_observers(vec![observer])?;
    reader.get().await?;
    for record in reader.extension_records() {
        // Default Debug contains only safe metadata. Results/artifacts are
        // explicitly accessible for the Relying Party's Appraisal Policy for Attestation Results.
        println!("{record:?}");
    }
    Ok(())
}
