//! Appraise Evidence through the Verifier; Relying Party decisions stay with callers.
mod session_binding;
use ga4gh_extension_protocol::connection;
use ga4gh_extension_protocol::service_info::{self as observer, Artifact, Reply};
use ga4gh_extension_runtime::{Failure, Provider};
use serde::{Deserialize, Serialize};
use serde_json::value::RawValue;
// Remote-attestation procedure namespace; the appraise input is Evidence.
const CAPABILITY: &[u8] = b"ga4gh.attestation.verifier";
const INVALID_INPUT: i32 = 1;
const UNSUPPORTED_OPERATION: i32 = 2;
const VERIFIER_FAILURE: i32 = 3;
const UNSUPPORTED_PROFILE: i32 = 4;

// Only this outer configuration belongs to the GA4GH adapter. The caller
// supplies/approves policy, material and expected context locally, never from Service Info.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ConfigurationInput {
    #[serde(default, deserialize_with = "session_binding::configured")]
    session_binding: Option<session_binding::Settings>,
    #[serde(default, deserialize_with = "configured_appraisal")]
    appraisal: Option<AppraisalInput>,
}

fn configured_appraisal<'de, D: serde::Deserializer<'de>>(
    decoder: D,
) -> Result<Option<AppraisalInput>, D::Error> {
    AppraisalInput::deserialize(decoder).map(Some)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AppraisalInput {
    verifier: Box<serde_json::value::RawValue>,
    context: Box<serde_json::value::RawValue>,
}
struct Appraisal {
    verifier: confido_core::PreparedVerifier,
    context: confido_core::VerificationContext,
}
struct Configuration {
    session_binding: Option<session_binding::SessionBinding>,
    appraisal: Option<Appraisal>,
}

// Domain categories are owned by Confido; the SDK owns these ABI statuses.
fn status(error: confido_core::VerificationError) -> i32 {
    use confido_core::VerificationErrorKind::*;
    match error.kind() {
        InvalidInput | InvalidPolicy | InvalidContext | ResourceLimit => INVALID_INPUT,
        UnsupportedProfile | UnsupportedVersion => UNSUPPORTED_PROFILE,
        // Includes Internal and future categories that this adapter cannot map.
        _ => VERIFIER_FAILURE,
    }
}

// Serde skips unrelated fields and rejects duplicate evidence keys. The
// custom field decoder retains explicit null as raw evidence rather than None.
#[derive(Deserialize)]
struct ServiceInfoEvidence<'a> {
    #[serde(default, borrow, deserialize_with = "present_evidence")]
    evidence: Option<&'a RawValue>,
}
fn present_evidence<'de, D: serde::Deserializer<'de>>(
    decoder: D,
) -> Result<Option<&'de RawValue>, D::Error> {
    <&RawValue>::deserialize(decoder).map(Some)
}

fn reply(result: impl Serialize, evidence: Option<&str>) -> Result<Vec<u8>, i32> {
    Reply {
        result,
        artifacts: evidence
            .into_iter()
            .map(|content| Artifact {
                name: "evidence".into(),
                media_type: "application/json".into(),
                content: content.into(),
            })
            .collect(),
    }
    .encode()
    .map_err(|_| VERIFIER_FAILURE)
}

fn on_response(configuration: &Configuration, response: &[u8]) -> Result<Vec<u8>, i32> {
    let ServiceInfoEvidence { evidence } =
        serde_json::from_slice(response).map_err(|_| INVALID_INPUT)?;
    let Some(evidence) = evidence.map(RawValue::get) else {
        return reply(serde_json::json!({"status":"missing_evidence"}), None);
    };
    match &configuration.appraisal {
        Some(appraisal) => match appraisal
            .verifier
            .verify(evidence.as_bytes(), &appraisal.context)
        {
            Ok(result) => reply(result, Some(evidence)),
            Err(error) => reply(
                serde_json::json!({"status":"appraisal_error", "error_status":status(error)}),
                Some(evidence),
            ),
        },
        None => reply(
            serde_json::json!({"status":"not_appraised"}),
            Some(evidence),
        ),
    }
}

fn appraise(bytes: &[u8]) -> Result<Vec<u8>, i32> {
    let result = confido_core::verify_request_json(bytes).map_err(status)?;
    serde_json::to_vec(&result).map_err(|_| VERIFIER_FAILURE)
}

impl Provider for Configuration {
    const MAX_INPUT: usize = confido_core::MAX_BUNDLE;
    const INVALID_INPUT: i32 = INVALID_INPUT;
    const PANIC_STATUS: i32 = VERIFIER_FAILURE;

    fn create(bytes: &[u8]) -> Result<Self, Failure> {
        let input: ConfigurationInput =
            serde_json::from_slice(bytes).map_err(|_| Failure::new(INVALID_INPUT))?;
        let appraisal = input
            .appraisal
            .map(|input| {
                Ok(Appraisal {
                    verifier: confido_core::PreparedVerifier::from_json(
                        input.verifier.get().as_bytes(),
                    )
                    .map_err(status)?,
                    context: confido_core::decode_context_json(input.context.get().as_bytes())
                        .map_err(status)?,
                })
            })
            .transpose()
            .map_err(Failure::new)?;
        let session_binding = input
            .session_binding
            .map(session_binding::SessionBinding::new)
            .transpose()
            .map_err(|error| Failure::new(error as i32))?;
        Ok(Self {
            appraisal,
            session_binding,
        })
    }

    fn invoke(
        &mut self,
        capability: &[u8],
        revision: u32,
        operation: &[u8],
        input: &[u8],
    ) -> Result<Vec<u8>, Failure> {
        if capability == connection::CAPABILITY.as_bytes() && revision == connection::REVISION {
            let binding = self
                .session_binding
                .as_ref()
                .ok_or_else(|| Failure::new(UNSUPPORTED_PROFILE))?;
            return binding
                .invoke(operation, input)
                .map_err(|error| Failure::new(error as i32));
        }
        match (capability, revision, operation) {
            (CAPABILITY, 1, b"appraise") => appraise(input),
            (capability, observer::REVISION, operation)
                if capability == observer::CAPABILITY.as_bytes()
                    && operation == observer::ON_RESPONSE.as_bytes() =>
            {
                on_response(self, input)
            }
            _ => Err(UNSUPPORTED_OPERATION),
        }
        .map_err(Failure::new)
    }
}

ga4gh_extension_runtime::export_provider!(
    Configuration,
    include_bytes!(concat!(env!("OUT_DIR"), "/descriptor.json"))
);

#[cfg(test)]
mod tests {
    use super::*;
    use confido_core::{VerificationError, VerificationErrorKind::*};

    #[test]
    fn selective_extraction_preserves_null_and_raw_bytes_among_many_fields() {
        let config = Configuration {
            appraisal: None,
            session_binding: None,
        };
        let mut response = String::from("{");
        for n in 0..50_000 {
            response.push_str(&format!("\"field{n}\":0,"));
        }
        response.push_str(r#""evidence":{ "exact" : [1, 2] }}"#);
        let reply: serde_json::Value =
            serde_json::from_slice(&on_response(&config, response.as_bytes()).unwrap()).unwrap();
        assert_eq!(reply["artifacts"][0]["content"], r#"{ "exact" : [1, 2] }"#);
        let reply: serde_json::Value =
            serde_json::from_slice(&on_response(&config, br#"{"evidence":null}"#).unwrap())
                .unwrap();
        assert_eq!(reply["result"]["status"], "not_appraised");
        assert_eq!(reply["artifacts"][0]["content"], "null");
        // The old experimental property does not supply Evidence under this contract.
        let legacy: serde_json::Value = serde_json::from_slice(
            &on_response(&config, br#"{"attestation":{"legacy":true}}"#).unwrap(),
        )
        .unwrap();
        assert_eq!(legacy["result"]["status"], "missing_evidence");
        assert_eq!(on_response(&config, b"{} trailing"), Err(INVALID_INPUT));
        for duplicate in [
            br#"{"evidence":null,"evidence":{}}"#.as_slice(),
            br#"{"evidence":{"first":1},"evidence":{"second":2}}"#.as_slice(),
        ] {
            assert_eq!(on_response(&config, duplicate), Err(INVALID_INPUT));
        }
    }

    #[test]
    fn only_omitted_appraisal_selects_collection_mode() {
        assert!(Configuration::create(b"{}").unwrap().appraisal.is_none());
        for invalid in [br#"{"appraisal":null}"#.as_slice(), br#"{"appraisal":{}}"#] {
            let failure = Configuration::create(invalid).err().unwrap();
            assert_eq!(failure.status(), INVALID_INPUT);
        }
    }

    #[test]
    fn backend_error_categories_map_to_sdk_abi_statuses() {
        for (kind, expected) in [
            (InvalidInput, 1),
            (InvalidPolicy, 1),
            (InvalidContext, 1),
            (ResourceLimit, 1),
            (UnsupportedProfile, 4),
            (UnsupportedVersion, 4),
            (Internal, 3),
        ] {
            assert_eq!(
                status(
                    VerificationError::new(kind).with_private_details("PRIVATE_BACKEND_FAILURE")
                ),
                expected
            );
        }
    }
}
