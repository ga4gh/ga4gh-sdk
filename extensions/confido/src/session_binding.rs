//! Confido's connection-binding protocol and fixture appraisal. The SDK receives
//! only a generic transport plan and a per-operation permission decision.
#[path = "session_binding/fixture.rs"]
pub mod fixture;
use ga4gh_extension_protocol::connection::{
    self, Bootstrap, Complete, Decision, Exporter, Plan, Prepare,
};
use ring::rand::SecureRandom;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

/// Adapter-owned statuses; these semantics never enter the generic SDK.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(i32)]
pub enum SessionError {
    MissingEvidence = 11,
    MalformedEvidence = 12,
    BindingMismatch = 13,
    InvalidSignature = 14,
    Rejected = 15,
    Unsupported = 16,
    Configuration = 17,
    Technical = 18,
}
pub struct BindingContext {
    pub challenge: [u8; 32],
    pub exporter: [u8; 32],
    pub peer_certificate_sha256: [u8; 32],
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Settings {
    pub profile: String,
    pub bootstrap_path: String,
    pub verification_key: [u8; 32],
    pub root_certificate_pem: Option<String>,
}
pub fn configured<'de, D: serde::Deserializer<'de>>(
    decoder: D,
) -> Result<Option<Settings>, D::Error> {
    Settings::deserialize(decoder).map(Some)
}
pub struct SessionBinding {
    settings: Settings,
    verifier: fixture::FixtureVerifier,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct State {
    challenge: [u8; 32],
}
impl SessionBinding {
    pub fn new(settings: Settings) -> Result<Self, SessionError> {
        if settings.profile != fixture::PROFILE {
            return Err(SessionError::Unsupported);
        }
        if settings.bootstrap_path.is_empty()
            || settings
                .root_certificate_pem
                .as_ref()
                .is_some_and(|p| p.len() > 128 * 1024)
        {
            return Err(SessionError::Configuration);
        }
        let verifier = fixture::FixtureVerifier::new(settings.verification_key);
        Ok(Self { settings, verifier })
    }
    pub fn prepare(&self, input: Prepare) -> Result<Plan, SessionError> {
        let mut challenge = [0; 32];
        ring::rand::SystemRandom::new()
            .fill(&mut challenge)
            .map_err(|_| SessionError::Technical)?;
        Ok(Plan {
            exporter: Exporter {
                label: fixture::EXPORTER_LABEL.to_owned(),
                context: serde_json::to_vec(&(fixture::PROFILE, "server", input.origin, challenge))
                    .map_err(|_| SessionError::Technical)?,
                length: 32,
            },
            bootstrap: Bootstrap {
                path: self.settings.bootstrap_path.clone(),
                body: serde_json::to_vec(
                    &serde_json::json!({"profile":fixture::PROFILE,"challenge":challenge}),
                )
                .map_err(|_| SessionError::Technical)?,
                content_type: "application/json".into(),
            },
            state: serde_json::to_vec(&State { challenge }).map_err(|_| SessionError::Technical)?,
            root_certificate_pem: self.settings.root_certificate_pem.clone(),
        })
    }
    pub fn complete(&self, input: Complete) -> Result<Decision, SessionError> {
        if input.status != 200 || input.body.is_empty() {
            return Err(SessionError::MissingEvidence);
        }
        let state: State =
            serde_json::from_slice(&input.state).map_err(|_| SessionError::Technical)?;
        let exporter: [u8; 32] = input
            .exporter
            .try_into()
            .map_err(|_| SessionError::Technical)?;
        let expected = BindingContext {
            challenge: state.challenge,
            exporter,
            peer_certificate_sha256: Sha256::digest(&input.peer_certificate_der).into(),
        };
        self.verifier.verify(&expected, &input.body)?;
        Ok(Decision { allow: true })
    }
    pub fn invoke(&self, operation: &[u8], input: &[u8]) -> Result<Vec<u8>, SessionError> {
        match operation {
            op if op == connection::PREPARE.as_bytes() => serde_json::to_vec(&self.prepare(
                serde_json::from_slice(input).map_err(|_| SessionError::Configuration)?,
            )?)
            .map_err(|_| SessionError::Technical),
            op if op == connection::COMPLETE.as_bytes() => {
                serde_json::to_vec(&self.complete(
                    serde_json::from_slice(input).map_err(|_| SessionError::Technical)?,
                )?)
                .map_err(|_| SessionError::Technical)
            }
            _ => Err(SessionError::Unsupported),
        }
    }
}
