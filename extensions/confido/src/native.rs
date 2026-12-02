//! Thin invocation of the embedded Confido appraisal ABI 3 and binding ABI 1.
//! Installed provider integrity also authenticates these exact native bytes.
use crate::{failure, invocation, ProviderFailure, MAX_BYTES};
use libloading::Library;
use serde::Deserialize;
use std::{
    ffi::c_void,
    io::Write,
    sync::{Mutex, OnceLock},
};

include!(concat!(env!("OUT_DIR"), "/module.rs"));

type New = unsafe extern "C" fn(*const u8, usize, *mut u64) -> u32;
type Selection = unsafe extern "C" fn(u64, *mut *mut u8, *mut usize) -> u32;
type Verify =
    unsafe extern "C" fn(u64, u64, u32, *const u8, usize, *mut *mut u8, *mut usize) -> u32;
type BindingCall = unsafe extern "C" fn(u64, *const u8, usize, *mut *mut u8, *mut usize) -> u32;
type Close = unsafe extern "C" fn(u64);
type Free = unsafe extern "C" fn(*mut c_void);

struct Runtime {
    init: unsafe extern "C" fn() -> u32,
    new: New,
    selection: Selection,
    verify: Verify,
    close: Close,
    free: Free,
    binding_new: New,
    binding_prepare: BindingCall,
    binding_complete: BindingCall,
    binding_close: Close,
    binding_free: Free,
}

/// Rust's per-thread cleanup can outlive the SDK's last module handle too.
/// Retain this provider before native setup touches thread-local state. Engine
/// close/free still run normally; only executable mappings live until exit.
#[cfg(target_os = "linux")]
fn pin_provider() -> Result<(), &'static str> {
    use std::{ffi::CStr, os::unix::ffi::OsStrExt, path::Path};
    static PINNED: OnceLock<()> = OnceLock::new();
    if PINNED.get().is_some() {
        return Ok(());
    }
    let mut info = std::mem::MaybeUninit::<libc::Dl_info>::zeroed();
    // SAFETY: dladdr inspects our own function address; its filename belongs to
    // the currently loaded, SDK-approved provider, never caller/peer input.
    unsafe {
        if libc::dladdr(
            pin_provider as *const () as *const c_void,
            info.as_mut_ptr(),
        ) == 0
        {
            return Err("native_unavailable");
        }
        let info = info.assume_init();
        if info.dli_fname.is_null() {
            return Err("native_unavailable");
        }
        let path = Path::new(std::ffi::OsStr::from_bytes(
            CStr::from_ptr(info.dli_fname).to_bytes(),
        ));
        let library = Library::new(path).map_err(|_| "native_unavailable")?;
        Box::leak(Box::new(library));
    }
    let _ = PINNED.set(());
    Ok(())
}
#[cfg(not(target_os = "linux"))]
fn pin_provider() -> Result<(), &'static str> {
    Err("native_unavailable")
}

impl Runtime {
    fn load() -> Result<Self, &'static str> {
        if MODULE.is_empty() {
            return Err("native_unavailable");
        }
        pin_provider()?;
        Self::load_bytes(MODULE)
    }
    fn load_bytes(module: &[u8]) -> Result<Self, &'static str> {
        if module.is_empty() {
            return Err("native_unavailable");
        }
        let mut file = tempfile::Builder::new()
            .suffix(".so")
            .tempfile()
            .map_err(|_| "native_unavailable")?;
        file.write_all(module).map_err(|_| "native_unavailable")?;
        file.flush().map_err(|_| "native_unavailable")?;
        // SAFETY: bytes belong to the approved provider artifact, never to peer
        // evidence or a caller-selected module path. The native module remains
        // loaded for process lifetime, independently of provider/engine handles.
        unsafe {
            let library = Library::new(file.path()).map_err(|_| "native_unavailable")?;
            let library = Box::leak(Box::new(library));
            let version = library
                .get::<unsafe extern "C" fn() -> u32>(b"confido_abi_version")
                .map_err(|_| "unsupported_abi")?;
            let binding_version = library
                .get::<unsafe extern "C" fn() -> u32>(b"confido_binding_abi_version")
                .map_err(|_| "unsupported_abi")?;
            if version() != 3 || binding_version() != 1 {
                return Err("unsupported_abi");
            }
            Ok(Self {
                init: *library
                    .get(b"confido_v3_runtime_init")
                    .map_err(|_| "unsupported_abi")?,
                new: *library
                    .get(b"confido_v3_engine_new")
                    .map_err(|_| "unsupported_abi")?,
                selection: *library
                    .get(b"confido_v3_engine_selection")
                    .map_err(|_| "unsupported_abi")?,
                verify: *library
                    .get(b"confido_v3_engine_verify")
                    .map_err(|_| "unsupported_abi")?,
                close: *library
                    .get(b"confido_v3_engine_close")
                    .map_err(|_| "unsupported_abi")?,
                free: *library
                    .get(b"confido_v3_buffer_free")
                    .map_err(|_| "unsupported_abi")?,
                binding_new: *library
                    .get(b"confido_binding_v1_new")
                    .map_err(|_| "unsupported_abi")?,
                binding_prepare: *library
                    .get(b"confido_binding_v1_prepare")
                    .map_err(|_| "unsupported_abi")?,
                binding_complete: *library
                    .get(b"confido_binding_v1_complete")
                    .map_err(|_| "unsupported_abi")?,
                binding_close: *library
                    .get(b"confido_binding_v1_close")
                    .map_err(|_| "unsupported_abi")?,
                binding_free: *library
                    .get(b"confido_binding_v1_buffer_free")
                    .map_err(|_| "unsupported_abi")?,
            })
        }
    }
}
/// Serialize initialization and retain successes. A transient filesystem or
/// loader failure must not poison later independently requested operations.
struct RuntimeCache {
    ready: OnceLock<Runtime>,
    loading: Mutex<()>,
}
impl RuntimeCache {
    const fn new() -> Self {
        Self {
            ready: OnceLock::new(),
            loading: Mutex::new(()),
        }
    }
    fn get_or_load(
        &self,
        load: impl FnOnce() -> Result<Runtime, &'static str>,
    ) -> Result<&Runtime, &'static str> {
        if let Some(runtime) = self.ready.get() {
            return Ok(runtime);
        }
        let _loading = self.loading.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(runtime) = self.ready.get() {
            return Ok(runtime);
        }
        let runtime = load()?;
        Ok(self.ready.get_or_init(|| runtime))
    }
}
fn runtime() -> Result<&'static Runtime, &'static str> {
    static CACHE: RuntimeCache = RuntimeCache::new();
    CACHE.get_or_load(Runtime::load)
}

// The native allocation is released even if Rust copying unwinds. Only the
// approved module supplies this span; input pointers are borrowed until return.
struct Output {
    data: *mut u8,
    len: usize,
    free: Free,
}
impl Output {
    fn copy(&self, limit: usize) -> Option<Vec<u8>> {
        if self.data.is_null() || self.len == 0 || self.len > limit {
            return None;
        }
        Some(unsafe { std::slice::from_raw_parts(self.data, self.len) }.to_vec())
    }
}
impl Drop for Output {
    fn drop(&mut self) {
        unsafe { (self.free)(self.data.cast()) };
    }
}

/// One immutable appraisal selection; the SDK serializes calls and drains Drop.
pub struct Engine {
    runtime: &'static Runtime,
    handle: u64,
    next_attempt: u64,
}
impl Engine {
    pub fn new(configuration: &[u8]) -> Result<Self, ProviderFailure> {
        let runtime = runtime().map_err(|kind| {
            failure(
                if kind == "unsupported_abi" { 4 } else { 3 },
                "invocation",
                kind,
            )
        })?;
        // Appraiser initialization is separate from binding-only calls.
        invocation(unsafe { (runtime.init)() })?;
        let mut handle = 0;
        invocation(unsafe {
            (runtime.new)(configuration.as_ptr(), configuration.len(), &mut handle)
        })?;
        if handle == 0 {
            return Err(failure(3, "invocation", "internal"));
        }
        Ok(Self {
            runtime,
            handle,
            next_attempt: 1,
        })
    }
    fn output(&self, code: u32, output: Output) -> Result<Vec<u8>, ProviderFailure> {
        invocation(code)?;
        output
            .copy(MAX_BYTES)
            .ok_or_else(|| failure(3, "invocation", "invalid_output"))
    }
    pub fn selection(&self) -> Result<Vec<u8>, ProviderFailure> {
        let (mut data, mut len) = (std::ptr::null_mut(), 0);
        let code = unsafe { (self.runtime.selection)(self.handle, &mut data, &mut len) };
        self.output(
            code,
            Output {
                data,
                len,
                free: self.runtime.free,
            },
        )
    }
    pub fn appraise(&mut self, request: &[u8], budget_ms: u32) -> Result<Vec<u8>, ProviderFailure> {
        let id = self.next_attempt;
        self.next_attempt = id
            .checked_add(1)
            .ok_or_else(|| failure(3, "invocation", "resource_limit"))?;
        let (mut data, mut len) = (std::ptr::null_mut(), 0);
        let code = unsafe {
            (self.runtime.verify)(
                self.handle,
                id,
                budget_ms,
                request.as_ptr(),
                request.len(),
                &mut data,
                &mut len,
            )
        };
        self.output(
            code,
            Output {
                data,
                len,
                free: self.runtime.free,
            },
        )
    }
}
impl Drop for Engine {
    fn drop(&mut self) {
        unsafe { (self.runtime.close)(self.handle) };
    }
}

/// The binding handle calls native protocol verification, never an SDK copy.
pub struct Binding {
    runtime: &'static Runtime,
    handle: u64,
}
#[derive(Deserialize)]
pub struct Prepared {
    pub exporter: Exporter,
    pub request_body: Vec<u8>,
    pub state: Vec<u8>,
}
#[derive(Deserialize)]
pub struct Exporter {
    pub label: String,
    pub context: Vec<u8>,
    pub length: usize,
}
impl Binding {
    pub fn new(key: [u8; 32]) -> Result<Self, u32> {
        let runtime = runtime().map_err(|_| 13u32)?;
        let cfg =
            serde_json::to_vec(&serde_json::json!({"schema_version":1,"verification_key":key}))
                .map_err(|_| 13u32)?;
        let mut handle = 0;
        let code = unsafe { (runtime.binding_new)(cfg.as_ptr(), cfg.len(), &mut handle) };
        if code != 0 {
            return Err(code);
        }
        if handle == 0 {
            return Err(13);
        }
        Ok(Self { runtime, handle })
    }
    fn call(&self, call: BindingCall, request: serde_json::Value) -> Result<Vec<u8>, u32> {
        let raw = serde_json::to_vec(&request).map_err(|_| 13u32)?;
        if raw.len() > 1048576 {
            return Err(11);
        }
        let (mut data, mut len) = (std::ptr::null_mut(), 0);
        let code = unsafe { call(self.handle, raw.as_ptr(), raw.len(), &mut data, &mut len) };
        let output = Output {
            data,
            len,
            free: self.runtime.binding_free,
        };
        if code != 0 {
            return Err(code);
        }
        output.copy(1048576).ok_or(13)
    }
    pub fn prepare(&self, origin: &str, challenge: [u8; 32]) -> Result<Prepared, u32> {
        if origin.len() > 4096 {
            return Err(11);
        }
        let output = self.call(
            self.runtime.binding_prepare,
            serde_json::json!({"origin":origin,"challenge":challenge}),
        )?;
        serde_json::from_slice(&output).map_err(|_| 13)
    }
    pub fn complete(
        &self,
        state: &[u8],
        exporter: &[u8],
        certificate: &[u8],
        response: &[u8],
    ) -> Result<(), u32> {
        if [state.len(), certificate.len(), response.len()]
            .iter()
            .any(|n| *n > 65536)
        {
            return Err(11);
        }
        if exporter.len() != 32 {
            return Err(5);
        }
        self.call(
            self.runtime.binding_complete,
            serde_json::json!({
                "state": state,
                "tls": {"negotiated_version": 772, "exporter": exporter,
                        "peer_certificate_der": certificate},
                "response": response,
            }),
        )?;
        Ok(())
    }
}
impl Drop for Binding {
    fn drop(&mut self) {
        unsafe { (self.runtime.binding_close)(self.handle) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};
    static FREED: AtomicUsize = AtomicUsize::new(0);
    unsafe extern "C" fn free(data: *mut c_void) {
        if !data.is_null() {
            drop(Box::from_raw(data.cast::<u8>()));
            FREED.fetch_add(1, Ordering::SeqCst);
        }
    }
    static ATTEMPT: AtomicUsize = AtomicUsize::new(0);
    static CLOSED: AtomicUsize = AtomicUsize::new(0);
    unsafe extern "C" fn init() -> u32 {
        0
    }
    unsafe extern "C" fn new(_: *const u8, _: usize, _: *mut u64) -> u32 {
        17
    }
    unsafe extern "C" fn selection(_: u64, _: *mut *mut u8, _: *mut usize) -> u32 {
        17
    }
    unsafe extern "C" fn binding(
        _: u64,
        _: *const u8,
        _: usize,
        _: *mut *mut u8,
        _: *mut usize,
    ) -> u32 {
        13
    }
    unsafe extern "C" fn close(handle: u64) {
        if handle == 1 {
            CLOSED.fetch_add(1, Ordering::SeqCst);
        }
    }
    unsafe extern "C" fn deadline(
        _: u64,
        attempt: u64,
        budget: u32,
        _: *const u8,
        _: usize,
        data: *mut *mut u8,
        len: *mut usize,
    ) -> u32 {
        if budget != 7 || attempt != ATTEMPT.fetch_add(1, Ordering::SeqCst) as u64 + 1 {
            return 17;
        }
        *data = Box::into_raw(Box::new(0u8));
        *len = 1;
        12 // Native deadline; even an error-owned output must be freed.
    }
    fn fake_runtime() -> Runtime {
        Runtime {
            init,
            new,
            selection,
            verify: deadline,
            close,
            free,
            binding_new: new,
            binding_prepare: binding,
            binding_complete: binding,
            binding_close: close,
            binding_free: free,
        }
    }
    #[test]
    fn transient_load_failure_can_recover_and_success_is_reused() {
        let cache = RuntimeCache::new();
        assert_eq!(
            cache.get_or_load(|| Err("native_unavailable")).err(),
            Some("native_unavailable")
        );
        let first = cache.get_or_load(|| Ok(fake_runtime())).unwrap();
        let second = cache
            .get_or_load(|| panic!("successful module must be reused"))
            .unwrap();
        assert!(std::ptr::eq(first, second));
    }
    #[test]
    fn owned_outputs_are_freed_on_copy_rejection_and_unwind() {
        let before = FREED.load(Ordering::SeqCst);
        for len in [1, MAX_BYTES + 1] {
            let output = Output {
                data: Box::into_raw(Box::new(42u8)),
                len,
                free,
            };
            assert_eq!(output.copy(MAX_BYTES).is_some(), len == 1);
        }
        let _ = std::panic::catch_unwind(|| {
            let _output = Output {
                data: Box::into_raw(Box::new(42u8)),
                len: 1,
                free,
            };
            panic!("controlled output-copy unwind");
        });
        let runtime = Box::leak(Box::new(fake_runtime()));
        {
            let mut engine = Engine {
                runtime,
                handle: 1,
                next_attempt: 1,
            };
            for _ in 0..2 {
                let error = engine.appraise(b"request", 7).unwrap_err();
                assert_eq!(
                    (error.error_status, error.stage, error.kind),
                    (3, "invocation", "deadline")
                );
            }
        }
        assert_eq!(CLOSED.load(Ordering::SeqCst), 1);
        assert_eq!(ATTEMPT.load(Ordering::SeqCst), 2);
        assert_eq!(FREED.load(Ordering::SeqCst) - before, 5);
    }
    #[test]
    fn missing_or_invalid_module_fails_without_fallback() {
        for bytes in [b"".as_slice(), b"invalid native module"] {
            assert_eq!(Runtime::load_bytes(bytes).err(), Some("native_unavailable"));
        }
    }
    #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
    #[test]
    fn wrong_native_abi_and_missing_symbols_are_rejected() {
        let directory = tempfile::tempdir().unwrap();
        let source = directory.path().join("abi.c");
        let library = directory.path().join("abi.so");
        // Deliberately incomplete local ABI probes; never used by installed
        // providers and never selected from caller configuration.
        for version in [2, 3] {
            std::fs::write(&source, format!("unsigned confido_abi_version(void){{return {version};}} unsigned confido_binding_abi_version(void){{return 1;}}" )).unwrap();
            let compiler = cc::Build::new()
                .opt_level(0)
                .host("x86_64-unknown-linux-gnu")
                .target("x86_64-unknown-linux-gnu")
                .get_compiler();
            let status = compiler
                .to_command()
                .args(["-shared", "-fPIC"])
                .arg(&source)
                .arg("-o")
                .arg(&library)
                .status()
                .unwrap();
            assert!(status.success());
            assert_eq!(
                Runtime::load_bytes(&std::fs::read(&library).unwrap()).err(),
                Some("unsupported_abi")
            );
        }
    }
}
