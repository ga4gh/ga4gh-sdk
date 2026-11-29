//! One appraisal method over the existing C ABI; cryptography belongs to Confido.
use base64::{engine::general_purpose::STANDARD, Engine};
use ga4gh_extension_abi as abi;
use serde::Deserialize;
use std::{
    ffi::c_void,
    panic::{catch_unwind, AssertUnwindSafe},
    ptr,
};

const CAPABILITY: &[u8] = b"ga4gh.attestation.verifier";
const INVALID_INPUT: i32 = 1;
const UNSUPPORTED_OPERATION: i32 = 2;
const VERIFIER_FAILURE: i32 = 3;

// This is Confido's existing verification-input-v2 envelope, not a second model
// of Evidence. Its crate exposes the verification function but not this decoder.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Input {
    schema_version: u32,
    inputs: Inputs,
    policy: String,
    context: Context,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Inputs {
    report: String,
    amd_chain: String,
    vcek: String,
    reference: String,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Context {
    expected_nonce_base64: String,
    evaluation_unix_seconds: i64,
}

fn appraise(bytes: &[u8]) -> Result<Vec<u8>, i32> {
    let input: Input = serde_json::from_slice(bytes).map_err(|_| INVALID_INPUT)?;
    if input.schema_version != 2 {
        return Err(INVALID_INPUT);
    }
    let decode = |value: &str| STANDARD.decode(value).map_err(|_| INVALID_INPUT);
    let (report, chain, vcek, reference, policy) = (
        decode(&input.inputs.report)?,
        decode(&input.inputs.amd_chain)?,
        decode(&input.inputs.vcek)?,
        decode(&input.inputs.reference)?,
        decode(&input.policy)?,
    );
    let expected_nonce = decode(&input.context.expected_nonce_base64)?
        .try_into()
        .map_err(|_| INVALID_INPUT)?;
    // Classify the pinned Verifier's documented input failures before invoking
    // it. Unexpected errors remain technical failures without matching strings.
    if report.len() > confido_core::MAX_BODY
        || reference.len() > confido_core::MAX_BODY
        || [chain.len(), vcek.len(), policy.len()]
            .into_iter()
            .any(|n| n > confido_core::MAX_METADATA)
        || !(0..=253402300799).contains(&input.context.evaluation_unix_seconds)
    {
        return Err(INVALID_INPUT);
    }
    let selected_policy: confido_core::VerifierPolicy =
        serde_json::from_slice(&policy).map_err(|_| INVALID_INPUT)?;
    selected_policy.validate().map_err(|_| INVALID_INPUT)?;
    let result = confido_core::verify(
        confido_core::VerificationInput {
            report_json: &report,
            amd_chain_pem: &chain,
            vcek_der: &vcek,
            reference_json: &reference,
        },
        &policy,
        &confido_core::VerificationContext {
            expected_nonce,
            evaluation_unix_seconds: input.context.evaluation_unix_seconds,
        },
    )
    .map_err(|_| VERIFIER_FAILURE)?;
    // Return the actual upstream result, including negative appraisals and all
    // input/policy hashes. No invented trusted flag or success wrapper is added.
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
        let config: serde_json::Value =
            serde_json::from_slice(unsafe { bytes(config)? }).map_err(|_| INVALID_INPUT)?;
        if config.as_object().is_none_or(|value| !value.is_empty()) {
            return Err(INVALID_INPUT);
        }
        Ok(Box::into_raw(Box::new(0u8)).cast::<c_void>())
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
        if revision != 1
            || unsafe { bytes(capability)? } != CAPABILITY
            || unsafe { bytes(operation)? } != b"appraise"
        {
            return Err(UNSUPPORTED_OPERATION);
        }
        appraise(unsafe { bytes(input)? })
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
            drop(Box::from_raw(instance.cast::<u8>()));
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
