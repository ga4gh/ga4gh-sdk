//! Generic connection admission through the existing extension registry and ABI.
//! The host owns TLS, bounds, lifetime and dispatch; enabled extensions own the
//! bootstrap protocol and permission. Evidence formats and verifier implementations
//! remain provider details.
mod transport;
use crate::utils::{
    configuration::{Configuration, ServiceExtensionsConfiguration},
    extension::{Capabilities, ExtensionError, ExtensionInstance, ResolvedExtension},
    extension_manager::ExtensionManager,
};
use ga4gh_extension_protocol::connection::{
    Complete, Decision, Plan, Prepare, COMPLETE, MAX_MESSAGE, PREPARE,
};
pub use ga4gh_extension_protocol::connection::{CAPABILITY, REVISION};
use std::{fmt, sync::Arc};

/// Host-side failure categories, independent of provider-specific policy.
#[derive(thiserror::Error)]
#[non_exhaustive]
pub enum ConnectionError {
    /// Invalid or ambiguous host/extension configuration.
    #[error("connection hook: invalid configuration")]
    Configuration,
    /// Requested connection semantics cannot be enforced by this backend.
    #[error("connection hook: unsupported transport or protocol")]
    Unsupported,
    /// TCP establishment or ordinary TLS peer authentication failed.
    #[error("connection hook: TLS connection or peer authentication failed")]
    Tls(#[source] std::io::Error),
    /// Invalid or oversized provider plan, reply or bootstrap response.
    #[error("connection hook: invalid or oversized exchange")]
    Protocol,
    /// The extension explicitly denied dispatch.
    #[error("connection hook: permission denied")]
    Denied,
    /// Host I/O, exporter or scheduling failure.
    #[error("connection hook: technical failure")]
    Technical(#[source] crate::error::BoxError),
    /// The overall request deadline expired before dispatch.
    #[error("connection hook: deadline exceeded")]
    Timeout,
    /// Native error, retaining provider-owned status and private diagnostics.
    #[error("connection hook: extension {:?}, status {:?}", .0.kind, .0.status)]
    Extension(#[from] ExtensionError),
}
impl fmt::Debug for ConnectionError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // TLS/I/O causes may include peer-controlled data. Callers can inspect
        // the retained source explicitly; ordinary diagnostics show categories.
        fmt::Display::fmt(self, f)
    }
}

// Clones retain one initialization failure without exposing storage mechanics
// as a public failure category or losing its typed source chain.
#[derive(Debug)]
pub(crate) struct StoredFailure(pub Arc<ConnectionError>);
impl fmt::Display for StoredFailure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(self.0.as_ref(), f)
    }
}
impl std::error::Error for StoredFailure {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        Some(self.0.as_ref())
    }
}

#[derive(Clone)]
pub(crate) struct Policy {
    manager: ExtensionManager,
    resolved: ResolvedExtension,
    configuration: Arc<[u8]>,
}

/// Select enabled providers by generic capability metadata, without loading code.
/// An explicit required service entry cannot disappear through disable/removal.
pub(crate) fn resolve(config: &Configuration) -> Result<Option<Policy>, ConnectionError> {
    let entries = config
        .extra_as::<ServiceExtensionsConfiguration>("extensions")
        .map_err(|_| ConnectionError::Configuration)?
        .unwrap_or_default();
    let mut seen = std::collections::HashSet::new();
    if entries
        .entries()
        .iter()
        .any(|entry| !seen.insert(&entry.extension_name))
    {
        return Err(ConnectionError::Configuration);
    }
    let Some(path) = &config.extension_registry else {
        if entries
            .entries()
            .iter()
            .any(|e| e.capabilities.contains_key(CAPABILITY))
        {
            return Err(ConnectionError::Configuration);
        }
        return Ok(None);
    };
    let manager = ExtensionManager::open(path)?;
    select(&entries, manager)
}

fn select(
    entries: &ServiceExtensionsConfiguration,
    manager: ExtensionManager,
) -> Result<Option<Policy>, ConnectionError> {
    let required = Capabilities::from([(CAPABILITY.to_owned(), vec![REVISION])]);
    for entry in entries.entries().iter().filter(|e| e.required) {
        manager.resolve_from_snapshot(
            &entry.extension_name,
            entry.version.as_deref(),
            None,
            &entry.capabilities,
        )?;
    }
    let mut policy = None;
    for installed in manager.get_extensions().iter().filter(|e| e.enabled) {
        let entry = entries
            .entries()
            .iter()
            .find(|e| e.extension_name == installed.name);
        // Honor the same per-service version/capability selection as instance
        // loading. Inspecting only the registry default could drop a required
        // hook supplied by a different explicitly selected release.
        let candidate = entry
            .map(|entry| {
                manager.resolve_from_snapshot(
                    &installed.name,
                    entry.version.as_deref(),
                    None,
                    &entry.capabilities,
                )
            })
            .transpose()?;
        let manifest = if let Some(candidate) = &candidate {
            &candidate.installation.manifest
        } else {
            &installed
                .artifacts
                .iter()
                .find(|artifact| artifact.manifest.artifact.digest == installed.selected)
                .ok_or(ConnectionError::Configuration)?
                .manifest
        };
        if !manifest.capabilities.contains_key(CAPABILITY) {
            continue;
        }
        if policy.is_some() {
            return Err(ConnectionError::Configuration);
        }
        let resolved = manager.resolve_from_snapshot(
            &installed.name,
            None,
            Some(&manifest.artifact.digest),
            &required,
        )?;
        let configuration =
            entry.map_or_else(|| serde_json::json!({}), |e| e.configuration.clone());
        policy = Some(Policy {
            manager: manager.clone(),
            resolved,
            configuration: serde_json::to_vec(&configuration)
                .map_err(|_| ConnectionError::Configuration)?
                .into(),
        });
    }
    Ok(policy)
}

// Keep admission decisions local, while bounded native work may finish after its
// caller drops the future. The permit stays with that work until it actually ends.
async fn blocking<T: Send + 'static>(
    call: impl FnOnce() -> Result<T, ConnectionError> + Send + 'static,
) -> Result<T, ConnectionError> {
    static CALLS: std::sync::OnceLock<Arc<tokio::sync::Semaphore>> = std::sync::OnceLock::new();
    let permit = CALLS
        .get_or_init(|| Arc::new(tokio::sync::Semaphore::new(16)))
        .clone()
        .acquire_owned()
        .await
        .map_err(|error| ConnectionError::Technical(error.into()))?;
    tokio::task::spawn_blocking(move || {
        let _permit = permit;
        call()
    })
    .await
    .map_err(|error| ConnectionError::Technical(error.into()))?
}
impl Policy {
    async fn activate(&self) -> Result<NativeHook, ConnectionError> {
        let (manager, resolved, configuration) = (
            self.manager.clone(),
            self.resolved.clone(),
            self.configuration.clone(),
        );
        let instance = blocking(move || {
            // SAFETY: enabling an installed provider authorizes its trusted
            // native code. Admission/digest/ABI checks remain in the manager.
            Ok(unsafe { manager.create_instance(&resolved, &configuration) }?)
        })
        .await?;
        Ok(NativeHook(instance))
    }
}
struct NativeHook(ExtensionInstance);
impl NativeHook {
    async fn call<I: serde::Serialize, O: serde::de::DeserializeOwned>(
        &self,
        operation: &'static str,
        input: &I,
    ) -> Result<O, ConnectionError> {
        let input = serde_json::to_vec(input).map_err(|_| ConnectionError::Protocol)?;
        if input.len() > MAX_MESSAGE {
            return Err(ConnectionError::Protocol);
        }
        let instance = self.0.clone();
        let reply = blocking(move || {
            Ok(instance.invoke_bounded(CAPABILITY, operation, &input, MAX_MESSAGE)?)
        })
        .await?;
        serde_json::from_slice(&reply).map_err(|_| ConnectionError::Protocol)
    }
    async fn prepare(&self, input: Prepare) -> Result<Plan, ConnectionError> {
        self.call(PREPARE, &input).await
    }
    async fn complete(&self, input: Complete) -> Result<Decision, ConnectionError> {
        self.call(COMPLETE, &input).await
    }
}

pub use transport::ProtectedRequestError;
pub(crate) use transport::{send, RejectConnections, RequestOwner};

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn enabling_after_the_snapshot_cannot_erase_a_required_gate() {
        use crate::utils::extension::ExtensionErrorKind;
        let directory = tempfile::tempdir().unwrap();
        let library = directory.path().join("provider.bin");
        std::fs::write(&library, b"opaque metadata fixture").unwrap();
        let manifest = serde_json::json!({
            "manifest_version":1, "name":"sample", "version":"1.0.0",
            "target":crate::utils::extension::HOST_TARGET, "abi_version":1,
            "digest":crate::utils::extension::hash_artifact(&library).unwrap(),
            "path":library, "capabilities":{(CAPABILITY):[1]},
        });
        let path = directory.path().join("manifest.json");
        std::fs::write(&path, manifest.to_string()).unwrap();
        let registry = directory.path().join("extensions.json");
        let mut manager = ExtensionManager::open(&registry).unwrap();
        manager.add_extension(path).await.unwrap();
        let stale = ExtensionManager::open(&registry).unwrap();
        manager.enable_extension("sample").unwrap();
        let entries = serde_json::from_value(serde_json::json!([{
            "name":"sample", "required":true, "capabilities":{(CAPABILITY):[1]},
        }]))
        .unwrap();
        assert!(matches!(select(&entries, stale),
            Err(ConnectionError::Extension(error)) if error.kind == ExtensionErrorKind::Disabled));
        assert!(select(&entries, manager).unwrap().is_some());
    }

    #[test]
    fn host_causes_remain_inspectable_without_appearing_in_diagnostics() {
        let causes = [
            crate::Error::other(ConnectionError::Tls(std::io::Error::other(
                "SECRET TLS detail",
            ))),
            crate::Error::other(ConnectionError::Technical(
                std::io::Error::other("SECRET I/O detail").into(),
            )),
            crate::Error::other(ProtectedRequestError(
                std::io::Error::other("SECRET dispatch detail").into(),
            )),
        ];
        for error in causes {
            assert!(error.downcast_ref::<std::io::Error>().is_some());
            assert!(!format!("{error} {error:?}").contains("SECRET"));
        }
    }

    #[tokio::test]
    async fn per_service_version_selects_its_hook_even_when_default_release_has_none() {
        let directory = tempfile::tempdir().unwrap();
        let registry = directory.path().join("extensions.json");
        let mut manager = ExtensionManager::open(&registry).unwrap();
        for (version, bytes, capabilities) in [
            ("1.0.0", b"old".as_slice(), serde_json::json!({})),
            (
                "2.0.0",
                b"new".as_slice(),
                serde_json::json!({(CAPABILITY):[1]}),
            ),
        ] {
            // Installation and resolution handle opaque bytes without executing
            // them. This test never loads these deliberately non-native files.
            let library = directory.path().join(format!("provider-{version}.bin"));
            std::fs::write(&library, bytes).unwrap();
            let digest = crate::utils::extension::hash_artifact(&library).unwrap();
            let manifest = serde_json::json!({
                "manifest_version":1, "name":"sample", "version":version,
                "target":crate::utils::extension::HOST_TARGET, "abi_version":1,
                "digest":digest, "capabilities":capabilities, "path":library,
            });
            let path = directory.path().join(format!("{version}.json"));
            std::fs::write(&path, manifest.to_string()).unwrap();
            manager.add_extension(path).await.unwrap();
        }
        manager.enable_extension("sample").unwrap();
        let old = manager.get_extensions()[0]
            .artifacts
            .iter()
            .find(|a| a.manifest.artifact.version.major == 1)
            .unwrap()
            .manifest
            .artifact
            .digest
            .clone();
        manager.select_extension("sample", &old).unwrap();
        let mut config = Configuration::new("https://service.invalid".parse().unwrap());
        config.extension_registry = Some(registry);
        config.extra.insert(
            "extensions".into(),
            serde_json::json!([{
                "name":"sample", "version":"=2.0.0", "required":true,
                "capabilities":{(CAPABILITY):[1]},
            }]),
        );
        let Some(Policy { resolved, .. }) = resolve(&config).unwrap() else {
            panic!("explicit required hook was dropped");
        };
        assert_eq!(resolved.artifact().version.major, 2);
    }
}
