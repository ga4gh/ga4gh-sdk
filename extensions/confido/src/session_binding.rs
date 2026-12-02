//! GA4GH transport settings/DTOs around Confido native binding C ABI 1.
use crate::native;
pub use crate::session_errors::SessionError;
use ga4gh_extension_protocol::connection::{
    self, Bootstrap, Complete, Decision, Exporter, Plan, Prepare,
};
use ring::rand::SecureRandom;
use serde::Deserialize;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Settings {
    pub bootstrap_path: String,
    pub verification_key: [u8; 32],
    pub root_certificate_pem: Option<String>,
}
pub struct SessionBinding {
    settings: Settings,
    verifier: native::Binding,
}
impl SessionBinding {
    pub fn new(settings: Settings) -> Result<Self, SessionError> {
        if settings.bootstrap_path.is_empty()
            || settings
                .root_certificate_pem
                .as_ref()
                .is_some_and(|p| p.len() > 128 * 1024)
        {
            return Err(SessionError::Configuration);
        }
        let verifier = native::Binding::new(settings.verification_key).map_err(status)?;
        Ok(Self { settings, verifier })
    }
    pub fn prepare(&self, input: Prepare) -> Result<Plan, SessionError> {
        let mut challenge = [0; 32];
        ring::rand::SystemRandom::new()
            .fill(&mut challenge)
            .map_err(|_| SessionError::Technical)?;
        let pending = self
            .verifier
            .prepare(&input.origin, challenge)
            .map_err(status)?;
        Ok(Plan {
            exporter: Exporter {
                label: pending.exporter.label,
                context: pending.exporter.context,
                length: pending.exporter.length,
            },
            bootstrap: Bootstrap {
                path: self.settings.bootstrap_path.clone(),
                body: pending.request_body,
                content_type: "application/json".into(),
            },
            state: pending.state,
            root_certificate_pem: self.settings.root_certificate_pem.clone(),
        })
    }
    pub fn complete(&self, input: Complete) -> Result<Decision, SessionError> {
        if input.status != 200 || input.body.is_empty() {
            return Err(SessionError::MissingEvidence);
        }
        // The SDK's revision-1 transport enforces a TLS 1.3 handshake before
        // calling this provider; the DTO does not carry the negotiated version.
        self.verifier
            .complete(
                &input.state,
                &input.exporter,
                &input.peer_certificate_der,
                &input.body,
            )
            .map_err(status)?;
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

// Native binding ABI 1 and SDK connection statuses are distinct namespaces.
fn status(code: u32) -> SessionError {
    match code {
        1 | 2 => SessionError::Configuration,
        3 | 4 => SessionError::Unsupported,
        6 => SessionError::MissingEvidence,
        7 => SessionError::MalformedEvidence,
        8 => SessionError::InvalidSignature,
        9 => SessionError::BindingMismatch,
        10 => SessionError::Rejected,
        _ => SessionError::Technical,
    }
}
