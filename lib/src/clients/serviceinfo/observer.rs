//! Opt-in observers of raw Service Info responses; no evidence models live here.
use crate::utils::extension::ExtensionInstance;
use serde::Deserialize;
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    fmt,
    io::Write,
    path::Path,
    sync::{
        atomic::{AtomicU64, Ordering},
        Arc, Mutex,
    },
    time::SystemTime,
};

/// Raw Service Info observer interface supported by this host.
pub const OBSERVER_CAPABILITY: &str = "ga4gh.service-info.observer";
// An 8 MiB response may grow when embedded as a JSON string, with additional
// opaque appraisal output. Keep that transport overhead bounded separately.
const MAX_REPLY: usize = 64 << 20;
const MAX_ENDPOINTS: usize = 16;

/// An opaque UTF-8 artifact retained in memory and in a private temporary file.
pub struct ExtensionArtifact {
    /// Extension-defined artifact label; never used as a filesystem path.
    pub name: String,
    /// Extension-defined content type.
    pub media_type: String,
    content: String,
    file: tempfile::NamedTempFile,
}
impl ExtensionArtifact {
    /// Explicit access to potentially sensitive artifact text.
    pub fn content(&self) -> &str {
        &self.content
    }
    /// Private temporary file, removed when the last owning record is dropped.
    pub fn path(&self) -> &Path {
        self.file.path()
    }
}

/// Latest observation by one extension for an actual configured endpoint.
/// Results are advisory and opaque; this record does not authorise traffic.
pub struct ExtensionRecord {
    /// The loaded native provider's name.
    pub provider: String,
    /// Actual requested URL, independent of any identity claimed in the body.
    pub endpoint: String,
    /// SHA-256 of the exact response passed to the observer.
    pub response_sha256: String,
    /// Local time at which the observer completed.
    pub observed_at: SystemTime,
    /// Opaque result; interpreting its trust semantics belongs to the adapter/application.
    pub result: Option<Value>,
    /// Input or appraisal artifacts, including their temporary-file ownership.
    pub artifacts: Vec<ExtensionArtifact>,
    /// Structured invocation, protocol or storage failure; supersedes any older result.
    pub error: Option<Arc<crate::Error>>,
}
impl fmt::Debug for ExtensionRecord {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ExtensionRecord")
            .field("provider", &self.provider)
            .field("response_sha256", &self.response_sha256)
            .field("failed", &self.error.is_some())
            .finish_non_exhaustive()
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Reply {
    result: Value,
    #[serde(default)]
    artifacts: Vec<Artifact>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Artifact {
    name: String,
    media_type: String,
    content: String,
}

fn observe(
    instance: &ExtensionInstance,
    response: &[u8],
) -> crate::Result<(Value, Vec<ExtensionArtifact>)> {
    let output = instance
        .invoke_bounded(OBSERVER_CAPABILITY, "on_response", response, MAX_REPLY)
        .map_err(crate::Error::other)?;
    let reply: Reply = serde_json::from_slice(&output).map_err(|_| {
        std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "Invalid Service Info observer reply",
        )
    })?;
    if reply.artifacts.len() > 16 {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "Too many Service Info observer artifacts",
        )
        .into());
    }
    let mut artifacts = Vec::new();
    for artifact in reply.artifacts {
        let mut file = tempfile::Builder::new()
            .prefix("ga4gh-observation-")
            .tempfile()?;
        file.write_all(artifact.content.as_bytes())?;
        artifacts.push(ExtensionArtifact {
            name: artifact.name,
            media_type: artifact.media_type,
            content: artifact.content,
            file,
        });
    }
    Ok((reply.result, artifacts))
}

pub(super) struct Observers {
    instances: Vec<ExtensionInstance>,
    next: AtomicU64,
    records: Mutex<BTreeMap<String, EndpointRecords>>,
}
#[derive(Default)]
struct EndpointRecords {
    latest_started: u64,
    records: Vec<Arc<ExtensionRecord>>,
}
impl Observers {
    pub(super) fn new(instances: Vec<ExtensionInstance>) -> crate::Result<Self> {
        for instance in &instances {
            if instance
                .capabilities()
                .get(OBSERVER_CAPABILITY)
                .is_some_and(|revision| *revision != 1)
            {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::InvalidInput,
                    "Unsupported Service Info observer revision",
                )
                .into());
            }
        }
        Ok(Self {
            instances: instances
                .into_iter()
                .filter(|i| i.capabilities().contains_key(OBSERVER_CAPABILITY))
                .collect(),
            next: AtomicU64::new(1),
            records: Mutex::new(BTreeMap::new()),
        })
    }
    pub(super) fn begin(&self, endpoint: &str) -> u64 {
        let sequence = self.next.fetch_add(1, Ordering::Relaxed);
        let mut records = self.records.lock().unwrap_or_else(|e| e.into_inner());
        if !records.contains_key(endpoint) && records.len() >= MAX_ENDPOINTS {
            let oldest = records
                .iter()
                .min_by_key(|(_, entry)| entry.latest_started)
                .map(|(endpoint, _)| endpoint.clone());
            if let Some(oldest) = oldest {
                records.remove(&oldest);
            }
        }
        let entry = records.entry(endpoint.to_owned()).or_default();
        // Advance before fetching: an HTTP failure retains records, but must
        // still prevent an older in-flight response from publishing afterwards.
        entry.latest_started = entry.latest_started.max(sequence);
        sequence
    }
    pub(super) fn fetch_failed(&self, sequence: u64, endpoint: &str) {
        let mut records = self.records.lock().unwrap_or_else(|e| e.into_inner());
        if records
            .get(endpoint)
            .is_some_and(|entry| entry.latest_started == sequence && entry.records.is_empty())
        {
            records.remove(endpoint);
        }
    }
    pub(super) fn records(&self) -> Vec<Arc<ExtensionRecord>> {
        self.records
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .values()
            .flat_map(|entry| entry.records.iter().cloned())
            .collect()
    }
    pub(super) fn observe(&self, sequence: u64, endpoint: String, response: &[u8]) {
        let digest: String = Sha256::digest(response)
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();
        let records = self
            .instances
            .iter()
            .map(|instance| {
                let (result, artifacts, error) = match observe(instance, response) {
                    Ok((result, artifacts)) => (Some(result), artifacts, None),
                    Err(error) => (None, vec![], Some(Arc::new(error))),
                };
                Arc::new(ExtensionRecord {
                    provider: instance.descriptor().name.clone(),
                    endpoint: endpoint.clone(),
                    response_sha256: digest.clone(),
                    observed_at: SystemTime::now(),
                    result,
                    artifacts,
                    error,
                })
            })
            .collect();
        let mut latest = self.records.lock().unwrap_or_else(|e| e.into_inner());
        // Start order wins: an older request completing late cannot overwrite a
        // newer result (including missing evidence or a technical failure).
        if let Some(entry) = latest.get_mut(&endpoint) {
            if sequence == entry.latest_started {
                entry.records = records;
            }
        }
    }
}
