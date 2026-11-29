//! One appraisal method over the existing C ABI; cryptography belongs to Confido.
use ga4gh_extension_runtime::{Failure, Provider};
use serde::{Deserialize, Serialize};
use serde_json::value::RawValue;
const CAPABILITY: &[u8] = b"ga4gh.attestation.verifier";
const OBSERVER: &[u8] = b"ga4gh.service-info.observer";
const INVALID_INPUT: i32 = 1;
const UNSUPPORTED_OPERATION: i32 = 2;
const VERIFIER_FAILURE: i32 = 3;
const UNSUPPORTED_PROFILE: i32 = 4;

// Only this outer configuration belongs to the GA4GH adapter. The caller
// supplies/approves policy, material and expected context locally, never from Service Info.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ConfigurationInput {
    #[serde(default)]
    appraisal: Option<AppraisalInput>,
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

// Serde skips unrelated fields and rejects duplicate attestation keys. The
// custom field decoder retains explicit null as raw evidence rather than None.
#[derive(Deserialize)]
struct Evidence<'a> {
    #[serde(default, borrow, deserialize_with = "present_evidence")]
    attestation: Option<&'a RawValue>,
}
fn present_evidence<'de, D: serde::Deserializer<'de>>(
    decoder: D,
) -> Result<Option<&'de RawValue>, D::Error> {
    <&RawValue>::deserialize(decoder).map(Some)
}

#[derive(Serialize)]
struct Artifact<'a> {
    name: &'static str,
    media_type: &'static str,
    content: &'a str,
}
#[derive(Serialize)]
struct ObserverReply<'a, T> {
    result: T,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    artifacts: Vec<Artifact<'a>>,
}
fn reply(result: impl Serialize, evidence: Option<&str>) -> Result<Vec<u8>, i32> {
    serde_json::to_vec(&ObserverReply {
        result,
        artifacts: evidence
            .into_iter()
            .map(|content| Artifact {
                name: "evidence",
                media_type: "application/json",
                content,
            })
            .collect(),
    })
    .map_err(|_| VERIFIER_FAILURE)
}

fn on_response(configuration: &Configuration, response: &[u8]) -> Result<Vec<u8>, i32> {
    let Evidence { attestation } = serde_json::from_slice(response).map_err(|_| INVALID_INPUT)?;
    let Some(evidence) = attestation.map(RawValue::get) else {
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
        Ok(Self { appraisal })
    }

    fn invoke(
        &mut self,
        capability: &[u8],
        revision: u32,
        operation: &[u8],
        input: &[u8],
    ) -> Result<Vec<u8>, Failure> {
        if revision != 1 {
            return Err(Failure::new(UNSUPPORTED_OPERATION));
        }
        match (capability, operation) {
            (CAPABILITY, b"appraise") => appraise(input),
            (OBSERVER, b"on_response") => on_response(self, input),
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
        let config = Configuration { appraisal: None };
        let mut response = String::from("{");
        for n in 0..50_000 {
            response.push_str(&format!("\"field{n}\":0,"));
        }
        response.push_str(r#""attestation":{ "exact" : [1, 2] }}"#);
        let reply: serde_json::Value =
            serde_json::from_slice(&on_response(&config, response.as_bytes()).unwrap()).unwrap();
        assert_eq!(reply["artifacts"][0]["content"], r#"{ "exact" : [1, 2] }"#);
        let reply: serde_json::Value =
            serde_json::from_slice(&on_response(&config, br#"{"attestation":null}"#).unwrap())
                .unwrap();
        assert_eq!(reply["result"]["status"], "not_appraised");
        assert_eq!(reply["artifacts"][0]["content"], "null");
        assert_eq!(on_response(&config, b"{} trailing"), Err(INVALID_INPUT));
        for duplicate in [
            br#"{"attestation":null,"attestation":{}}"#.as_slice(),
            br#"{"attestation":{"first":1},"attestation":{"second":2}}"#.as_slice(),
        ] {
            assert_eq!(on_response(&config, duplicate), Err(INVALID_INPUT));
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
