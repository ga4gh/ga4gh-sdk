//! Opt-in observers of raw Service Info responses; no evidence models live here.
use crate::utils::extension::ExtensionInstance;
use serde::Deserialize;
use serde_json::value::RawValue;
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
const MAX_OBSERVERS: usize = 16;
const MAX_ARTIFACTS: usize = 16;
const MAX_IN_FLIGHT: usize = 16;
const MAX_RETAINED_BYTES: usize = 64 << 20;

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
    /// Explicitly accessed data: may include sensitive query parameters or userinfo.
    pub endpoint: String,
    /// SHA-256 of the exact response passed to the observer.
    pub response_sha256: String,
    /// Local time at which the observer completed.
    pub observed_at: SystemTime,
    /// Original opaque JSON value, preserving number tokens and inner formatting.
    /// Parsing and interpreting its trust semantics belongs to the adapter/application.
    pub result: Option<Box<RawValue>>,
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
    result: Box<RawValue>,
    #[serde(default, deserialize_with = "deserialize_artifacts")]
    artifacts: Vec<Artifact>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Artifact {
    name: String,
    media_type: String,
    content: String,
}

// Reject a seventeenth element before deserializing it or allocating its strings.
fn deserialize_artifacts<'de, D: serde::Deserializer<'de>>(
    decoder: D,
) -> Result<Vec<Artifact>, D::Error> {
    use serde::de::{DeserializeSeed, Error, SeqAccess, Visitor};
    struct Artifacts;
    struct RejectExtra;
    impl<'de> DeserializeSeed<'de> for RejectExtra {
        type Value = ();
        fn deserialize<D: serde::Deserializer<'de>>(self, _: D) -> Result<(), D::Error> {
            Err(D::Error::custom("Too many Service Info observer artifacts"))
        }
    }
    impl<'de> Visitor<'de> for Artifacts {
        type Value = Vec<Artifact>;
        fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.write_str("at most 16 Service Info observer artifacts")
        }
        fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
            let mut artifacts = Vec::new();
            while artifacts.len() < MAX_ARTIFACTS {
                match seq.next_element()? {
                    Some(artifact) => artifacts.push(artifact),
                    None => return Ok(artifacts),
                }
            }
            seq.next_element_seed(RejectExtra)?;
            Ok(artifacts)
        }
    }
    decoder.deserialize_seq(Artifacts)
}

fn observe(
    instance: &ExtensionInstance,
    response: &[u8],
    budget: usize,
) -> crate::Result<(Box<RawValue>, Vec<ExtensionArtifact>, usize)> {
    let output = instance
        .invoke_bounded(
            OBSERVER_CAPABILITY,
            "on_response",
            response,
            MAX_REPLY.min(budget),
        )
        .map_err(crate::Error::other)?;
    let reply: Reply = serde_json::from_slice(&output).map_err(|_| {
        std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "Invalid Service Info observer reply",
        )
    })?;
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
    Ok((reply.result, artifacts, output.len()))
}

pub(super) struct Observers {
    instances: Vec<ExtensionInstance>,
    next: AtomicU64,
    state: Mutex<State>,
    work: Arc<tokio::sync::Semaphore>,
}
#[derive(Default)]
struct State {
    records: BTreeMap<String, EndpointRecords>,
    active: BTreeMap<String, Pending>,
}
#[derive(Default)]
struct Pending {
    latest_started: u64,
    in_flight: usize,
}
struct EndpointRecords {
    committed_order: u64,
    records: Vec<Arc<ExtensionRecord>>,
    retained_bytes: usize,
}
impl Observers {
    pub(super) fn new(instances: Vec<ExtensionInstance>) -> crate::Result<Self> {
        let mut observers = Vec::new();
        for instance in instances {
            let Some(revision) = instance.capabilities().get(OBSERVER_CAPABILITY) else {
                continue;
            };
            if *revision != 1 {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::InvalidInput,
                    "Unsupported Service Info observer revision",
                )
                .into());
            }
            if observers.len() == MAX_OBSERVERS {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::InvalidInput,
                    "Too many Service Info observers (maximum 16)",
                )
                .into());
            }
            observers.push(instance);
        }
        Ok(Self {
            instances: observers,
            next: AtomicU64::new(1),
            state: Mutex::new(State::default()),
            work: Arc::new(tokio::sync::Semaphore::new(1)),
        })
    }
    pub(super) fn is_empty(&self) -> bool {
        self.instances.is_empty()
    }
    pub(super) fn begin(self: &Arc<Self>, endpoint: String) -> crate::Result<Observation> {
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if state.active.values().map(|p| p.in_flight).sum::<usize>() >= MAX_IN_FLIGHT {
            return Err(std::io::Error::new(
                std::io::ErrorKind::WouldBlock,
                "Too many Service Info observations in flight",
            )
            .into());
        }
        let sequence = self.next.fetch_add(1, Ordering::Relaxed);
        let pending = state.active.entry(endpoint.clone()).or_default();
        pending.latest_started = sequence;
        pending.in_flight += 1;
        Ok(Observation {
            observers: self.clone(),
            endpoint,
            sequence,
        })
    }
    pub(super) fn records(&self) -> Vec<Arc<ExtensionRecord>> {
        self.state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .records
            .values()
            .flat_map(|entry| entry.records.iter().cloned())
            .collect()
    }
    fn observe(&self, sequence: u64, endpoint: String, response: &[u8]) {
        let digest: String = Sha256::digest(response)
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();
        let mut retained_bytes = 0;
        let records = self
            .instances
            .iter()
            .map(|instance| {
                let (result, artifacts, error) =
                    match observe(instance, response, MAX_RETAINED_BYTES - retained_bytes) {
                        Ok((result, artifacts, bytes)) => {
                            retained_bytes += bytes;
                            (Some(result), artifacts, None)
                        }
                        Err(error) => {
                            log::warn!(
                            "Service Info observer failed; inspect extension_records() for details"
                        );
                            // Native error payloads also retain provider-owned data.
                            retained_bytes += error
                                .downcast_ref::<crate::utils::extension::ExtensionError>()
                                .map_or(0, |e| e.private_payload().len());
                            (None, vec![], Some(Arc::new(error)))
                        }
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
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        // Keep the newest start marker until ALL overlapping requests finish,
        // including a newer failed/cancelled fetch, so older work cannot publish.
        if state
            .active
            .get(&endpoint)
            .is_some_and(|p| p.latest_started == sequence)
        {
            let committed_order = self.next.fetch_add(1, Ordering::Relaxed);
            state.records.insert(
                endpoint,
                EndpointRecords {
                    committed_order,
                    records,
                    retained_bytes,
                },
            );
            while state.records.len() > MAX_ENDPOINTS
                || state
                    .records
                    .values()
                    .map(|e| e.retained_bytes)
                    .sum::<usize>()
                    > MAX_RETAINED_BYTES
            {
                let oldest = state
                    .records
                    .iter()
                    .min_by_key(|(_, entry)| entry.committed_order)
                    .map(|(endpoint, _)| endpoint.clone());
                if let Some(oldest) = oldest {
                    state.records.remove(&oldest);
                }
            }
        }
    }
}

// Owns in-flight bookkeeping across HTTP cancellation and blocking native work.
// Moving it into spawn_blocking keeps its marker alive even if the waiter drops.
pub(super) struct Observation {
    observers: Arc<Observers>,
    endpoint: String,
    sequence: u64,
}
impl Observation {
    pub(super) async fn observe(self, response: String) -> crate::Result<String> {
        // Reserve the full per-reply allowance before invoking ANY provider.
        // Only one native reply is produced/parsed at a time across this reader's
        // clones. Queued work owns the original bounded HTTP body, never a clone.
        run_observer_work(self.observers.work.clone(), move || {
            self.observers
                .observe(self.sequence, self.endpoint.clone(), response.as_bytes());
            response
        })
        .await
    }
}

async fn run_observer_work<T: Send + 'static>(
    semaphore: Arc<tokio::sync::Semaphore>,
    work: impl FnOnce() -> T + Send + 'static,
) -> crate::Result<T> {
    let permit = semaphore
        .acquire_owned()
        .await
        .expect("the private observer semaphore is never closed");
    tokio::task::spawn_blocking(move || {
        let _permit = permit;
        work()
    })
    .await
    .map_err(crate::Error::other)
}

impl Drop for Observation {
    fn drop(&mut self) {
        let mut state = self
            .observers
            .state
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        if let Some(pending) = state.active.get_mut(&self.endpoint) {
            pending.in_flight -= 1;
            if pending.in_flight == 0 {
                state.active.remove(&self.endpoint);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn artifact_count_is_checked_before_decoding_an_excess_element() {
        let artifact =
            serde_json::json!({"name":"opaque", "media_type":"text/plain", "content":"x"});
        let decode = |artifacts: Vec<serde_json::Value>| {
            serde_json::from_slice::<Reply>(
                &serde_json::to_vec(&serde_json::json!({
                    "result":null, "artifacts":artifacts
                }))
                .unwrap(),
            )
        };
        for count in [0, MAX_ARTIFACTS] {
            assert_eq!(
                decode(vec![artifact.clone(); count])
                    .unwrap()
                    .artifacts
                    .len(),
                count
            );
        }
        // A null artifact would otherwise fail its own model decoder. The count
        // error proves that the host never asks it to decode an excess item.
        let mut artifacts = vec![artifact; MAX_ARTIFACTS];
        artifacts.push(serde_json::Value::Null);
        let error = decode(artifacts).err().unwrap();
        assert!(error
            .to_string()
            .contains("Too many Service Info observer artifacts"));
        assert!(serde_json::from_str::<Reply>(r#"{"result":null}"#)
            .unwrap()
            .artifacts
            .is_empty());
    }

    #[tokio::test]
    async fn cancelled_newer_fetch_still_prevents_older_publication() {
        let observers = Arc::new(Observers::new(vec![]).unwrap());
        observers
            .begin("endpoint".into())
            .unwrap()
            .observe("baseline".into())
            .await
            .unwrap();
        let original_sequence = observers.state.lock().unwrap().records["endpoint"].committed_order;
        let older = observers.begin("endpoint".into()).unwrap();
        let newer = observers.begin("endpoint".into()).unwrap();
        drop(newer);
        older.observe("stale".into()).await.unwrap();
        let state = observers.state.lock().unwrap();
        assert_eq!(state.records["endpoint"].committed_order, original_sequence);
        assert!(state.active.is_empty());
    }

    #[tokio::test]
    async fn late_completion_is_retained_by_commit_recency() {
        let observers = Arc::new(Observers::new(vec![]).unwrap());
        let older = observers.begin("slow".into()).unwrap();
        for n in 0..MAX_ENDPOINTS {
            observers
                .begin(format!("other{n}"))
                .unwrap()
                .observe("body".into())
                .await
                .unwrap();
        }
        older.observe("late body".into()).await.unwrap();
        let state = observers.state.lock().unwrap();
        assert_eq!(state.records.len(), MAX_ENDPOINTS);
        assert!(state.records.contains_key("slow"));
        assert!(!state.records.contains_key("other0"));
    }

    #[tokio::test]
    async fn reply_processing_waits_for_the_shared_budget() {
        let observers = Arc::new(Observers::new(vec![]).unwrap());
        let permit = observers.work.clone().try_acquire_owned().unwrap();
        let observation = observers.begin("endpoint".into()).unwrap();
        let pending = observation.observe("body".into());
        tokio::pin!(pending);
        assert!(futures_util::poll!(&mut pending).is_pending());
        assert!(observers.state.lock().unwrap().records.is_empty());
        drop(permit);
        assert_eq!(pending.await.unwrap(), "body");
        assert!(observers.state.lock().unwrap().active.is_empty());
    }

    #[tokio::test]
    async fn cancellation_while_waiting_for_budget_never_dispatches_blocking_work() {
        use std::sync::atomic::AtomicBool;
        struct Dropped(Arc<AtomicBool>);
        impl Drop for Dropped {
            fn drop(&mut self) {
                self.0.store(true, Ordering::SeqCst);
            }
        }
        let semaphore = Arc::new(tokio::sync::Semaphore::new(1));
        let (started, entered) = tokio::sync::oneshot::channel();
        let (finish, resume_first) = std::sync::mpsc::channel();
        let first = tokio::spawn(run_observer_work(semaphore.clone(), move || {
            started.send(()).unwrap();
            let _ = resume_first.recv();
        }));
        entered.await.unwrap(); // A real blocking callback now owns the budget.
        let dropped = Arc::new(AtomicBool::new(false));
        let marker = Dropped(dropped.clone());
        let (release, resume) = std::sync::mpsc::channel();
        let mut pending = Box::pin(run_observer_work(semaphore, move || {
            let _ = resume.recv();
            drop(marker);
        }));
        assert!(futures_util::poll!(&mut pending).is_pending());
        drop(pending);
        // Cancellation must drop the unsubmitted closure synchronously. If the
        // permit is bypassed, a queued/running blocking job retains the marker
        // until release, independently of OS scheduling or executor speed.
        let cancelled_before_dispatch = dropped.load(Ordering::SeqCst);
        let _ = release.send(()); // Always unblock a regressed implementation.
        let _ = finish.send(());
        first.await.unwrap().unwrap();
        assert!(cancelled_before_dispatch);
    }

    #[test]
    fn pending_reads_are_bounded_even_for_one_endpoint_and_drop_releases_capacity() {
        for same_endpoint in [true, false] {
            let observers = Arc::new(Observers::new(vec![]).unwrap());
            let mut pending: Vec<_> = (0..MAX_IN_FLIGHT)
                .map(|n| {
                    observers
                        .begin(if same_endpoint {
                            "same".into()
                        } else {
                            n.to_string()
                        })
                        .unwrap()
                })
                .collect();
            assert!(observers.begin("overflow".into()).is_err());
            assert!(observers
                .begin(if same_endpoint {
                    "same".into()
                } else {
                    "0".into()
                })
                .is_err());
            pending.pop();
            let admitted = observers.begin("overflow".into()).unwrap();
            drop(pending);
            drop(admitted);
            assert!(observers.state.lock().unwrap().active.is_empty());
        }
    }
}
