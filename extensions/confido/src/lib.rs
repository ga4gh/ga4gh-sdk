//! One appraisal method over the existing C ABI; cryptography belongs to Confido.
use ga4gh_extension_abi as abi;
use serde::Deserialize;
use std::{
    ffi::c_void,
    panic::{catch_unwind, AssertUnwindSafe},
    ptr,
};

const CAPABILITY: &[u8] = b"ga4gh.attestation.verifier";
const OBSERVER: &[u8] = b"ga4gh.service-info.observer";
const INVALID_INPUT: i32 = 1;
const UNSUPPORTED_OPERATION: i32 = 2;
const VERIFIER_FAILURE: i32 = 3;
const UNSUPPORTED_PROFILE: i32 = 4;

// Only this outer configuration belongs to the GA4GH adapter. The caller
// supplies/approves its appraisal template locally, never from Service Info.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ConfigurationInput {
    #[serde(default)]
    appraisal: Option<Box<serde_json::value::RawValue>>,
}

struct Configuration {
    appraisal: Option<confido_core::VerificationRequest>,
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

// Retain only the target value. Other Service Info fields are skipped without
// building a map of keys/tree nodes/raw boxes for the entire untrusted object.
struct Evidence<'a>(Option<&'a serde_json::value::RawValue>);
impl<'de> Deserialize<'de> for Evidence<'de> {
    fn deserialize<D: serde::Deserializer<'de>>(decoder: D) -> Result<Self, D::Error> {
        struct Visitor;
        impl<'de> serde::de::Visitor<'de> for Visitor {
            type Value = Evidence<'de>;
            fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str("a Service Info object")
            }
            fn visit_map<M: serde::de::MapAccess<'de>>(
                self,
                mut map: M,
            ) -> Result<Self::Value, M::Error> {
                let mut evidence = None;
                while let Some(key) = map.next_key::<String>()? {
                    if key == "attestation" {
                        evidence = Some(map.next_value()?);
                    } else {
                        map.next_value::<serde::de::IgnoredAny>()?;
                    }
                }
                Ok(Evidence(evidence))
            }
        }
        decoder.deserialize_map(Visitor)
    }
}

fn on_response(configuration: &Configuration, response: &[u8]) -> Result<Vec<u8>, i32> {
    // RawValue preserves the exact embedded AttestationResponse JSON. The SDK
    // does not know this field name or the Evidentia data model.
    let Evidence(evidence) = serde_json::from_slice(response).map_err(|_| INVALID_INPUT)?;
    let Some(evidence) = evidence else {
        return serde_json::to_vec(&serde_json::json!({"result":{"status":"missing_evidence"}}))
            .map_err(|_| VERIFIER_FAILURE);
    };
    let result = if let Some(template) = &configuration.appraisal {
        // Evidence is the only peer-controlled input. Reuse decoded local
        // material and expectations without constructing another JSON envelope.
        let mut input = template.as_input();
        input.report_json = evidence.get().as_bytes();
        match confido_core::verify(input, &template.policy_json, &template.context) {
            Ok(result) => serde_json::to_value(result).map_err(|_| VERIFIER_FAILURE)?,
            Err(error) => {
                serde_json::json!({"status":"appraisal_error", "error_status":status(error)})
            }
        }
    } else {
        serde_json::json!({"status":"not_appraised"})
    };
    serde_json::to_vec(&serde_json::json!({"result":result, "artifacts":[{
        "name":"evidence", "media_type":"application/json", "content":evidence.get()
    }]}))
    .map_err(|_| VERIFIER_FAILURE)
}

fn appraise(bytes: &[u8]) -> Result<Vec<u8>, i32> {
    let result = confido_core::verify_request_json(bytes).map_err(status)?;
    serde_json::to_vec(&result).map_err(|_| VERIFIER_FAILURE)
}

// The remaining code adapts this function to the SDK's existing native ABI.
// Borrowed pointers are valid for the duration of each host call (ABI contract).
unsafe fn bytes<'a>(value: abi::Bytes) -> Result<&'a [u8], i32> {
    if value.len > confido_core::MAX_BUNDLE {
        return Err(INVALID_INPUT);
    }
    if value.len == 0 {
        return Ok(&[]);
    }
    if value.data.is_null() {
        return Err(INVALID_INPUT);
    }
    Ok(unsafe { std::slice::from_raw_parts(value.data, value.len) })
}
fn owned(bytes: Vec<u8>) -> abi::OwnedBytes {
    let bytes = bytes.into_boxed_slice();
    abi::OwnedBytes {
        len: bytes.len(),
        data: Box::into_raw(bytes).cast(),
    }
}
unsafe extern "C" fn create(
    config: abi::Bytes,
    instance: *mut *mut c_void,
    error: *mut abi::OwnedBytes,
) -> i32 {
    if !error.is_null() {
        unsafe {
            error.write(abi::OwnedBytes::default());
        }
    }
    if instance.is_null() {
        return INVALID_INPUT;
    }
    unsafe {
        instance.write(ptr::null_mut());
    }
    let result = catch_unwind(AssertUnwindSafe(|| -> Result<_, i32> {
        let input: ConfigurationInput =
            serde_json::from_slice(unsafe { bytes(config)? }).map_err(|_| INVALID_INPUT)?;
        let config = Configuration {
            appraisal: input
                .appraisal
                .map(|raw| confido_core::VerificationRequest::from_json(raw.get().as_bytes()))
                .transpose()
                .map_err(status)?,
        };
        Ok(Box::into_raw(Box::new(config)).cast::<c_void>())
    }));
    match result {
        Ok(Ok(value)) => {
            unsafe {
                instance.write(value);
            }
            abi::OK
        }
        Ok(Err(status)) => status,
        Err(_) => VERIFIER_FAILURE,
    }
}
unsafe extern "C" fn invoke(
    instance: *mut c_void,
    capability: abi::Bytes,
    revision: u32,
    operation: abi::Bytes,
    input: abi::Bytes,
    output: *mut abi::OwnedBytes,
) -> i32 {
    if output.is_null() {
        return INVALID_INPUT;
    }
    unsafe {
        output.write(abi::OwnedBytes::default());
    }
    if instance.is_null() {
        return INVALID_INPUT;
    }
    let result = catch_unwind(AssertUnwindSafe(|| {
        if revision != 1 {
            return Err(UNSUPPORTED_OPERATION);
        }
        match (unsafe { bytes(capability)? }, unsafe { bytes(operation)? }) {
            (CAPABILITY, b"appraise") => appraise(unsafe { bytes(input)? }),
            (OBSERVER, b"on_response") => {
                on_response(unsafe { &*instance.cast::<Configuration>() }, unsafe {
                    bytes(input)?
                })
            }
            _ => Err(UNSUPPORTED_OPERATION),
        }
    }));
    match result {
        Ok(Ok(reply)) => {
            unsafe {
                output.write(owned(reply));
            }
            abi::OK
        }
        Ok(Err(status)) => status,
        Err(_) => VERIFIER_FAILURE,
    }
}
unsafe extern "C" fn destroy(instance: *mut c_void) {
    if !instance.is_null() {
        unsafe {
            drop(Box::from_raw(instance.cast::<Configuration>()));
        }
    }
}
unsafe extern "C" fn free(_: *mut c_void, bytes: abi::OwnedBytes) {
    if !bytes.data.is_null() {
        unsafe {
            drop(Box::from_raw(ptr::slice_from_raw_parts_mut(
                bytes.data, bytes.len,
            )));
        }
    }
}
static DESCRIPTOR: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/descriptor.json"));
static API: abi::ApiV1 = abi::ApiV1 {
    header: abi::Header {
        abi_version: abi::ABI_VERSION,
        struct_size: size_of::<abi::ApiV1>() as u32,
    },
    descriptor: abi::Bytes {
        data: DESCRIPTOR.as_ptr(),
        len: DESCRIPTOR.len(),
    },
    create_instance: Some(create),
    invoke: Some(invoke),
    destroy_instance: Some(destroy),
    free_buffer: Some(free),
};
#[no_mangle]
pub extern "C" fn ga4gh_extension_get_api_v1() -> *const abi::ApiV1 {
    &API
}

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
