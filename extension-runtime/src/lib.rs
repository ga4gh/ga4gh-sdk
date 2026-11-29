//! Rust provider helpers over the unchanged GA4GH C ABI v1.
//!
//! The host must obey the ABI's pointer validity, serialisation and lifetime
//! contract. Providers choose their payloads, limits and nonzero error statuses.
//! This crate owns only the native boundary and has no SDK/model dependencies.
//! Panic containment applies to unwinding panics. Aborts (including double panics)
//! and process panic hooks remain process-controlled. See the README for an example.
#![doc = include_str!("../README.md")]
pub use ga4gh_extension_abi as abi;
use std::{
    ffi::c_void,
    num::NonZeroI32,
    panic::{catch_unwind, AssertUnwindSafe},
    ptr,
};

/// Provider failure. Default diagnostics omit the private output payload.
pub struct Failure {
    status: NonZeroI32,
    payload: Vec<u8>,
}
impl Failure {
    /// Creates a failure status without a payload.
    ///
    /// # Panics
    /// Panics for zero, which denotes ABI success and cannot represent failure.
    pub fn new(status: i32) -> Self {
        Self {
            status: NonZeroI32::new(status).expect("failure status must be nonzero"),
            payload: vec![],
        }
    }
    /// Adds provider-owned private bytes for explicit host inspection.
    pub fn with_payload(mut self, payload: Vec<u8>) -> Self {
        self.payload = payload;
        self
    }
    /// Provider-defined nonzero status, preserved at the native boundary.
    pub fn status(&self) -> i32 {
        self.status.get()
    }
}
impl std::fmt::Debug for Failure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Failure")
            .field("status", &self.status)
            .finish_non_exhaustive()
    }
}

impl std::fmt::Display for Failure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Native provider failure (status {})", self.status)
    }
}
impl std::error::Error for Failure {}

/// One independently configured native provider instance.
///
/// A conforming host serialises calls to one instance. Different instances may
/// run concurrently, and any call/destruction may occur on a different OS thread.
/// Implementations retain their own configuration and dispatch/domain semantics.
pub trait Provider: Send + Sized + 'static {
    /// Maximum borrowed argument size, checked before forming a slice.
    const MAX_INPUT: usize;
    /// Maximum borrowed creation configuration size; defaults to `MAX_INPUT`.
    /// A provider that ignores configuration can explicitly accept any valid slice.
    const MAX_CONFIGURATION: usize = Self::MAX_INPUT;
    /// Status for malformed native arguments (not domain validation).
    const INVALID_INPUT: i32;
    /// Status for an unwinding provider panic.
    const PANIC_STATUS: i32;
    /// Creates an owned instance from configuration borrowed for this call.
    fn create(configuration: &[u8]) -> Result<Self, Failure>;
    /// Dispatches a capability operation with call-borrowed arguments.
    fn invoke(
        &mut self,
        capability: &[u8],
        revision: u32,
        operation: &[u8],
        input: &[u8],
    ) -> Result<Vec<u8>, Failure>;
}

/// Creates a module-lifetime table for `T` and an immutable descriptor.
///
/// Store the returned table in a static or use [`export_provider!`]. Descriptor
/// validation and capability negotiation remain host responsibilities.
///
/// # Panics
/// Fails constant evaluation if a provider configures a zero failure status.
pub const fn api<T: Provider>(descriptor: &'static [u8]) -> abi::ApiV1 {
    assert!(T::INVALID_INPUT != 0 && T::PANIC_STATUS != 0);
    abi::ApiV1 {
        header: abi::Header {
            abi_version: abi::ABI_VERSION,
            struct_size: size_of::<abi::ApiV1>() as u32,
        },
        descriptor: abi::Bytes::new(descriptor),
        create_instance: Some(create::<T>),
        invoke: Some(invoke::<T>),
        destroy_instance: Some(destroy::<T>),
        free_buffer: Some(free),
    }
}

// The C ABI guarantees readable memory for non-null borrowed pointers. Null/size
// checks cover representable malformed arguments; arbitrary dangling pointers
// cannot be validated by a library running in the same address space.
unsafe fn borrowed<'a, T: Provider>(bytes: abi::Bytes, limit: usize) -> Result<&'a [u8], Failure> {
    if bytes.len > limit
        || bytes.len > isize::MAX as usize
        || (bytes.len != 0 && bytes.data.is_null())
    {
        return Err(Failure::new(T::INVALID_INPUT));
    }
    Ok(if bytes.len == 0 {
        &[]
    } else {
        unsafe { std::slice::from_raw_parts(bytes.data, bytes.len) }
    })
}
fn owned(bytes: Vec<u8>) -> abi::OwnedBytes {
    if bytes.is_empty() {
        return abi::OwnedBytes::default();
    }
    let bytes = bytes.into_boxed_slice();
    abi::OwnedBytes {
        len: bytes.len(),
        data: Box::into_raw(bytes).cast(),
    }
}
fn contain<T: Provider, R>(call: impl FnOnce() -> Result<R, Failure>) -> Result<R, Failure> {
    match catch_unwind(AssertUnwindSafe(call)) {
        Ok(result) => result,
        Err(payload) => {
            // Release ordinary payloads. A panic_any payload's destructor may
            // panic too; contain that new unwind and leak only its payload.
            if let Err(secondary) = catch_unwind(AssertUnwindSafe(|| drop(payload))) {
                std::mem::forget(secondary);
            }
            Err(Failure::new(T::PANIC_STATUS))
        }
    }
}
unsafe extern "C" fn create<T: Provider>(
    config: abi::Bytes,
    instance: *mut *mut c_void,
    error: *mut abi::OwnedBytes,
) -> i32 {
    if !error.is_null() {
        unsafe { error.write(abi::OwnedBytes::default()) };
    }
    if instance.is_null() {
        return T::INVALID_INPUT;
    }
    unsafe { instance.write(ptr::null_mut()) };
    match contain::<T, _>(|| T::create(unsafe { borrowed::<T>(config, T::MAX_CONFIGURATION)? })) {
        Ok(state) => {
            unsafe { instance.write(Box::into_raw(Box::new(state)).cast()) };
            abi::OK
        }
        Err(failure) => {
            let status = failure.status();
            if !error.is_null() {
                unsafe { error.write(owned(failure.payload)) };
            }
            status
        }
    }
}
unsafe extern "C" fn invoke<T: Provider>(
    instance: *mut c_void,
    capability: abi::Bytes,
    revision: u32,
    operation: abi::Bytes,
    input: abi::Bytes,
    output: *mut abi::OwnedBytes,
) -> i32 {
    if output.is_null() {
        return T::INVALID_INPUT;
    }
    unsafe { output.write(abi::OwnedBytes::default()) };
    if instance.is_null() {
        return T::INVALID_INPUT;
    }
    let result = contain::<T, _>(|| {
        let capability = unsafe { borrowed::<T>(capability, T::MAX_INPUT)? };
        let operation = unsafe { borrowed::<T>(operation, T::MAX_INPUT)? };
        let input = unsafe { borrowed::<T>(input, T::MAX_INPUT)? };
        // SAFETY: a conforming host owns a live T handle and serialises its calls.
        unsafe { &mut *instance.cast::<T>() }.invoke(capability, revision, operation, input)
    });
    let (status, bytes) = match result {
        Ok(bytes) => (abi::OK, bytes),
        Err(failure) => (failure.status(), failure.payload),
    };
    unsafe { output.write(owned(bytes)) };
    status
}
unsafe extern "C" fn destroy<T: Provider>(instance: *mut c_void) {
    if !instance.is_null() {
        let _ = contain::<T, _>(|| {
            unsafe { drop(Box::from_raw(instance.cast::<T>())) };
            Ok(())
        });
    }
}
unsafe extern "C" fn free(_: *mut c_void, bytes: abi::OwnedBytes) {
    if !bytes.data.is_null() {
        // SAFETY: callers return this provider's exact allocation once, after use.
        unsafe {
            drop(Box::from_raw(ptr::slice_from_raw_parts_mut(
                bytes.data, bytes.len,
            )))
        };
    }
}

/// Exports the ABI v1 entry point backed by a [`Provider`] and static descriptor.
/// Use once per native library. Rust types remain within the provider library.
#[macro_export]
macro_rules! export_provider {
    ($provider:ty, $descriptor:expr) => {
        #[unsafe(no_mangle)]
        pub extern "C" fn ga4gh_extension_get_api_v1() -> *const $crate::abi::ApiV1 {
            static API: $crate::abi::ApiV1 = $crate::api::<$provider>($descriptor);
            &API
        }
    };
}

#[cfg(test)]
mod tests;
