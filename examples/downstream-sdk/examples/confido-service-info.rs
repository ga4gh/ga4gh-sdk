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
        .context("expected local verification-input-v2 template")?;
    let manager = ExtensionManager::open(registry)?;
    let resolved = manager.resolve(
        "confido",
        None,
        None,
        &[(OBSERVER_CAPABILITY.into(), vec![1])].into(),
    )?;
    let template: serde_json::Value = serde_json::from_slice(&fs::read(local)?)?;
    let configuration = serde_json::to_vec(&serde_json::json!({"appraisal":template}))?;
    let observer = unsafe { manager.create_instance(&resolved, &configuration)? };
    let config = Configuration::new(root.to_str().context("API root must be UTF-8")?.parse()?);
    let reader = ServiceInfo::new(&config)?.with_observers(vec![observer])?;
    reader.get().await?;
    for record in reader.extension_records() {
        // Default Debug contains only safe metadata. Results/artifacts are
        // explicitly accessible for the application's appraisal policy.
        println!("{record:?}");
    }
    Ok(())
}
