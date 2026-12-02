use anyhow::{Context, Result};
use ga4gh_sdk::utils::extension_manager::ExtensionManager;
use std::{env, fs};

fn main() -> Result<()> {
    let mut args = env::args_os().skip(1);
    let registry = args.next().context("expected extension registry path")?;
    let configuration = args
        .next()
        .context("expected local provider configuration file")?;
    let input = args.next().context("expected Confido request-v4 file")?;
    let manager = ExtensionManager::open(registry)?;
    let resolved = manager.resolve(
        "confido",
        None,
        None,
        &[("ga4gh.attestation.verifier".into(), vec![2])].into(),
    )?;
    // The application explicitly trusts the installed, enabled native artifact.
    let instance = unsafe { manager.create_instance(&resolved, &fs::read(configuration)?)? };
    let bytes = instance.invoke_bounded(
        "ga4gh.attestation.verifier",
        "appraise",
        &fs::read(input)?,
        1 << 20,
    )?;
    let result: serde_json::Value = serde_json::from_slice(&bytes)?;
    // Evidence-only: the host must not use this as a TLS admission decision.
    println!("{}", result["claims"]["submods"]["SEVSNP"]["ear.status"]);
    Ok(())
}
