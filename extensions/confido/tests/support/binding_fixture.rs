//! Independent server-side fixture transcript; production verification is in Confido.
use sha2::{Digest, Sha256};

pub(super) const PROFILE: &str = "confido-binding-fixture-v1";
pub(super) const EXPORTER_LABEL: &str = "EXPORTER-confido-binding-fixture-v1";

pub(super) struct BindingContext {
    pub challenge: [u8; 32],
    pub exporter: [u8; 32],
    pub peer_certificate_sha256: [u8; 32],
}

pub(super) fn commitment(context: &BindingContext) -> [u8; 32] {
    let mut hash = Sha256::new();
    hash.update(PROFILE.as_bytes());
    hash.update(context.challenge);
    hash.update(context.exporter);
    hash.update(context.peer_certificate_sha256);
    hash.finalize().into()
}

pub(super) fn signing_input(binding: &[u8; 32], approved: bool) -> Vec<u8> {
    serde_json::to_vec(&(PROFILE, binding, approved)).expect("fixed tuple is serializable")
}
