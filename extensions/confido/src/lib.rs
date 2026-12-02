//! GA4GH provider over Confido C ABI 3; applications own final admission.
mod native;
mod session_binding;
mod session_errors;
use base64::{engine::general_purpose::STANDARD, Engine as _};
use confido_core::{AdmissionError, AdmittedEar, Expectation, SnapshotContext};
use ga4gh_extension_protocol::{
    connection,
    service_info::{self as observer, Artifact, Reply},
};
use ga4gh_extension_runtime::{Failure, Provider};
use serde::{Deserialize, Serialize};
use serde_json::{json, value::RawValue};

const CAPABILITY: &[u8] = b"ga4gh.attestation.verifier";
const MAX_BYTES: usize = confido_core::MAX_TOKEN;
const MAX_ENVELOPE: usize = 64 * 1024 * 1024;

/// Only safe, bounded classifications cross provider failures/observer records.
#[derive(Debug, Serialize)]
struct ProviderFailure {
    error_status: i32,
    stage: &'static str,
    kind: &'static str,
}
impl From<ProviderFailure> for Failure {
    fn from(error: ProviderFailure) -> Self {
        Failure::new(error.error_status)
            .with_payload(serde_json::to_vec(&error).expect("fixed error fields"))
    }
}
fn failure(status: i32, stage: &'static str, kind: &'static str) -> ProviderFailure {
    ProviderFailure {
        error_status: status,
        stage,
        kind,
    }
}
fn invocation(code: u32) -> Result<(), ProviderFailure> {
    const KINDS: &[&str] = &[
        "invalid_input",
        "invalid_context",
        "invalid_policy",
        "invalid_configuration",
        "invalid_material",
        "unsupported_profile",
        "unsupported_version",
        "unsupported_provider",
        "not_initialized",
        "closed",
        "capacity",
        "deadline",
        "cancelled",
        "resource_limit",
        "unauthorized",
        "transport",
        "internal",
    ];
    if code == 0 {
        return Ok(());
    }
    let kind = KINDS
        .get((code - 1) as usize)
        .copied()
        .unwrap_or("internal");
    let status = match code {
        1..=5 => 1,
        6..=8 => 4,
        _ => 3,
    };
    Err(failure(status, "invocation", kind))
}
fn admission(error: AdmissionError, stage: &'static str) -> ProviderFailure {
    let kind = match error {
        AdmissionError::Limit => "resource_limit",
        AdmissionError::Signature => "signature",
        AdmissionError::Unsupported => "unsupported",
        AdmissionError::Unrelated => "unrelated",
        AdmissionError::Time => "time",
        AdmissionError::Malformed => "malformed",
    };
    failure(if stage == "ear_admission" { 5 } else { 1 }, stage, kind)
}
fn encode(value: impl Serialize) -> Result<Vec<u8>, ProviderFailure> {
    let bytes = serde_json::to_vec(&value).map_err(|_| failure(3, "adapter", "internal"))?;
    if bytes.len() > 64 * 1024 * 1024 {
        return Err(failure(1, "adapter", "resource_limit"));
    }
    Ok(bytes)
}
fn present<'de, D: serde::Deserializer<'de>, T: Deserialize<'de>>(
    d: D,
) -> Result<Option<T>, D::Error> {
    T::deserialize(d).map(Some)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ConfigurationInput {
    #[serde(default = "configuration_version")]
    schema_version: u32,
    #[serde(default, deserialize_with = "present")]
    appraisal: Option<AppraisalInput>,
    #[serde(default, deserialize_with = "present")]
    session_binding: Option<session_binding::Settings>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Selection {
    context: SnapshotContext,
    material_sha256: String,
    model_sha256: String,
    verifier_key: [u8; 32],
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Attempt {
    nonce: [u8; 32],
    not_before: i64,
    not_after: i64,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AppraisalInput {
    selection: Selection,
    attempt: Attempt,
    #[serde(default, deserialize_with = "present")]
    native: Option<Box<RawValue>>,
    #[serde(default)]
    certificate_table: Vec<u8>,
    #[serde(default = "default_budget")]
    budget_ms: u32,
}
fn default_budget() -> u32 {
    30000
}
struct Appraisal {
    input: AppraisalInput,
    engine: Option<native::Engine>,
}
struct Configuration {
    appraisal: Option<Appraisal>,
    session_binding: Option<session_binding::SessionBinding>,
}
fn configuration_version() -> u32 {
    2
}

impl Appraisal {
    fn new(mut input: AppraisalInput) -> Result<Self, ProviderFailure> {
        for digest in [
            &input.selection.material_sha256,
            &input.selection.model_sha256,
        ] {
            if digest.len() != 64
                || !digest
                    .bytes()
                    .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
            {
                return Err(failure(1, "configuration", "invalid_selection"));
            }
        }
        if input.attempt.not_before > input.attempt.not_after
            || input.budget_ms == 0
            || input.budget_ms > 120000
        {
            return Err(failure(1, "configuration", "invalid_context"));
        }
        let engine = input
            .native
            .take()
            .map(|configuration| {
                let engine = native::Engine::new(configuration.get().as_bytes())?;
                let selected: serde_json::Value = serde_json::from_slice(&engine.selection()?)
                    .map_err(|_| failure(3, "invocation", "invalid_output"))?;
                // Discovery supplies information, never authority. Pins originate in
                // the application configuration, independently of the engine/peer.
                if selected["context"] != json!(input.selection.context)
                    || selected["material_sha256"] != input.selection.material_sha256
                    || selected["model_sha256"] != input.selection.model_sha256
                    || selected["request_version"] != 4
                {
                    return Err(failure(4, "configuration", "selection_mismatch"));
                }
                Ok(engine)
            })
            .transpose()?;
        Ok(Self { input, engine })
    }
    fn expectation(&self, request: &[u8]) -> Result<Expectation, ProviderFailure> {
        let s = &self.input.selection;
        let a = &self.input.attempt;
        Expectation::for_request(
            s.context,
            request,
            &a.nonce,
            &s.material_sha256,
            &s.model_sha256,
            a.not_before,
            a.not_after,
        )
        .map_err(|e| admission(e, "request_mapping"))
    }
    fn admit(&self, request: &[u8], token: &[u8]) -> Result<AdmittedEar, ProviderFailure> {
        let expected = self.expectation(request)?;
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_err(|_| failure(3, "adapter", "clock"))?
            .as_secs();
        let now = i64::try_from(now).map_err(|_| failure(3, "adapter", "clock"))?;
        confido_core::admit_result(token, &self.input.selection.verifier_key, &expected, now)
            .map_err(|e| admission(e, "ear_admission"))
    }
    fn appraise(&mut self, request: &[u8]) -> Result<AdmittedEar, ProviderFailure> {
        self.expectation(request)?;
        let token = self
            .engine
            .as_mut()
            .ok_or_else(|| failure(4, "configuration", "native_not_configured"))?
            .appraise(request, self.input.budget_ms)?;
        self.admit(request, &token)
    }
    fn request_from_wire(&self, wire: &[u8]) -> Result<Vec<u8>, ProviderFailure> {
        let s = &self.input.selection;
        confido_core::snapshot_request_from_wire(
            s.context,
            wire,
            &self.input.certificate_table,
            &self.input.attempt.nonce,
            &s.material_sha256,
            &s.model_sha256,
        )
        .map_err(|e| admission(e, "request_mapping"))
    }
}

// Preserve the exact property value; duplicate evidence keys are ambiguous.
#[derive(Deserialize)]
struct ServiceInfoEvidence<'a> {
    #[serde(default, borrow, deserialize_with = "present")]
    evidence: Option<&'a RawValue>,
}
fn reply(result: impl Serialize, evidence: Option<&str>) -> Result<Vec<u8>, ProviderFailure> {
    encode(Reply {
        result,
        artifacts: evidence
            .into_iter()
            .map(|content| Artifact {
                name: "evidence".into(),
                media_type: "application/json".into(),
                content: content.into(),
            })
            .collect(),
    })
}
impl Configuration {
    fn on_response(&mut self, response: &[u8]) -> Result<Vec<u8>, ProviderFailure> {
        let input: ServiceInfoEvidence<'_> = serde_json::from_slice(response)
            .map_err(|_| failure(1, "extraction", "invalid_input"))?;
        let Some(evidence) = input.evidence.map(RawValue::get) else {
            return reply(json!({"status":"missing_evidence"}), None);
        };
        let Some(appraisal) = self.appraisal.as_mut() else {
            return reply(json!({"status":"not_appraised"}), Some(evidence));
        };
        let outcome = appraisal
            .request_from_wire(evidence.as_bytes())
            .and_then(|request| {
                let result = appraisal.appraise(&request)?;
                Ok(json!({"ear":result,"request_sha256":confido_core::sha256(&request)}))
            });
        let mut result = match outcome {
            Ok(result) => result,
            Err(error) => json!({"status":"appraisal_error","error":error}),
        };
        result["source_sha256"] = json!(confido_core::sha256(evidence.as_bytes()));
        reply(result, Some(evidence))
    }
}
impl Configuration {
    fn create_owned(bytes: &[u8]) -> Result<Self, ProviderFailure> {
        let input: ConfigurationInput = serde_json::from_slice(bytes)
            .map_err(|_| failure(1, "configuration", "invalid_input"))?;
        if input.schema_version != 2 {
            return Err(failure(4, "configuration", "unsupported_version"));
        }
        let session_binding = input
            .session_binding
            .map(session_binding::SessionBinding::new)
            .transpose()
            .map_err(|e| failure(e as i32, "binding", e.kind()))?;
        Ok(Self {
            appraisal: input.appraisal.map(Appraisal::new).transpose()?,
            session_binding,
        })
    }
    fn invoke_owned(
        &mut self,
        capability: &[u8],
        revision: u32,
        operation: &[u8],
        input: &[u8],
    ) -> Result<Vec<u8>, ProviderFailure> {
        // Only EAR admission carries both an encoded request and a token.
        // Keep the original input bound on every other operation.
        if input.len() > MAX_BYTES
            && !(capability == CAPABILITY && revision == 2 && operation == b"admit")
        {
            return Err(failure(1, "adapter", "resource_limit"));
        }
        if capability == connection::CAPABILITY.as_bytes() && revision == connection::REVISION {
            let binding = self
                .session_binding
                .as_ref()
                .ok_or_else(|| failure(4, "binding", "not_configured"))?;
            return binding
                .invoke(operation, input)
                .map_err(|e| failure(e as i32, "binding", e.kind()));
        }
        if capability == observer::CAPABILITY.as_bytes()
            && revision == observer::REVISION
            && operation == observer::ON_RESPONSE.as_bytes()
        {
            return self.on_response(input);
        }
        if capability == CAPABILITY
            && revision == 2
            && operation == b"notices"
            && !native::NOTICES.is_empty()
        {
            return encode(
                json!({"media_type":"application/zip","archive_base64":STANDARD.encode(native::NOTICES)}),
            );
        }
        if capability != CAPABILITY
            || revision != 2
            || ![b"appraise".as_slice(), b"admit"].contains(&operation)
        {
            return Err(failure(2, "adapter", "unsupported_operation"));
        }
        let appraisal = self
            .appraisal
            .as_mut()
            .ok_or_else(|| failure(4, "configuration", "appraisal_not_configured"))?;
        let result = if operation == b"appraise" {
            appraisal.appraise(input)?
        } else {
            #[derive(Deserialize)]
            #[serde(deny_unknown_fields)]
            struct Admission {
                request_base64: String,
                token: String,
            }
            let input: Admission = serde_json::from_slice(input)
                .map_err(|_| failure(1, "adapter", "invalid_input"))?;
            if input.request_base64.len() > MAX_BYTES.div_ceil(3) * 4
                || input.token.len() > MAX_BYTES
            {
                return Err(failure(1, "adapter", "resource_limit"));
            }
            let request = STANDARD
                .decode(input.request_base64)
                .map_err(|_| failure(1, "adapter", "invalid_input"))?;
            appraisal.admit(&request, input.token.as_bytes())?
        };
        encode(result)
    }
}

impl Provider for Configuration {
    const MAX_INPUT: usize = MAX_ENVELOPE;
    const MAX_CONFIGURATION: usize = MAX_BYTES;
    const INVALID_INPUT: i32 = 1;
    const PANIC_STATUS: i32 = 3;
    fn create(bytes: &[u8]) -> Result<Self, Failure> {
        Self::create_owned(bytes).map_err(Into::into)
    }
    fn invoke(
        &mut self,
        capability: &[u8],
        revision: u32,
        operation: &[u8],
        input: &[u8],
    ) -> Result<Vec<u8>, Failure> {
        self.invoke_owned(capability, revision, operation, input)
            .map_err(Into::into)
    }
}

ga4gh_extension_runtime::export_provider!(
    Configuration,
    include_bytes!(concat!(env!("OUT_DIR"), "/descriptor.json"))
);

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn collection_preserves_exact_evidence_and_rejects_ambiguous_keys() {
        let mut config = Configuration::create(br#"{"schema_version":2}"#).unwrap();
        for evidence in ["null", r#"{ "exact" : [1, 2] }"#] {
            let raw = format!(r#"{{"unrelated":42,"evidence":{evidence}}}"#);
            let reply: serde_json::Value =
                serde_json::from_slice(&config.on_response(raw.as_bytes()).unwrap()).unwrap();
            assert_eq!(reply["result"]["status"], "not_appraised");
            assert_eq!(reply["artifacts"][0]["content"], evidence);
        }
        assert!(config
            .on_response(br#"{"evidence":null,"evidence":{}}"#)
            .is_err());
        assert!(config.on_response(b"{} trailing").is_err());
        let reply: serde_json::Value =
            serde_json::from_slice(&config.on_response(b"{}").unwrap()).unwrap();
        assert_eq!(reply["result"]["status"], "missing_evidence");
    }
    #[test]
    fn old_contracts_and_bound_calls_do_not_select_a_fallback() {
        for input in [
            br#"{"schema_version":1}"#.as_slice(),
            br#"{"schema_version":2,"appraisal":null}"#,
            br#"{"schema_version":2,"appraisal":{}}"#,
        ] {
            assert!(Configuration::create(input).is_err());
        }
        let mut config = Configuration::create(br#"{"schema_version":2}"#).unwrap();
        assert_eq!(
            config
                .invoke(CAPABILITY, 1, b"appraise", b"{}")
                .unwrap_err()
                .status(),
            2
        );
        assert_eq!(
            config
                .invoke(connection::CAPABILITY.as_bytes(), 1, b"prepare", b"{}")
                .unwrap_err()
                .status(),
            4
        );
        assert_eq!(
            Configuration::create(br#"{"schema_version":2,"session_binding":{}}"#)
                .err()
                .unwrap()
                .status(),
            1
        );
    }
    #[test]
    fn c_and_sdk_status_numbers_are_translated() {
        assert_eq!(invocation(2).unwrap_err().error_status, 1);
        assert_eq!(invocation(7).unwrap_err().error_status, 4);
        for code in [9, 10, 11, 12, 13, 14, 17, u32::MAX] {
            assert_eq!(invocation(code).unwrap_err().error_status, 3);
        }
    }
}
