use super::*;
use std::sync::{
    atomic::{AtomicUsize, Ordering},
    Arc,
};

struct Echo {
    config: Vec<u8>,
    dropped: Option<Arc<AtomicUsize>>,
    panic_drop: bool,
}
impl Drop for Echo {
    fn drop(&mut self) {
        if let Some(count) = &self.dropped {
            count.fetch_add(1, Ordering::SeqCst);
        }
        assert!(!self.panic_drop, "provider drop panic");
    }
}
struct PanicsOnDrop;
impl Drop for PanicsOnDrop {
    fn drop(&mut self) {
        panic!("panic payload destructor");
    }
}
impl Provider for Echo {
    const MAX_INPUT: usize = 64;
    const INVALID_INPUT: i32 = 11;
    const PANIC_STATUS: i32 = 19;
    fn create(config: &[u8]) -> Result<Self, Failure> {
        match config {
            b"fail" => Err(Failure::new(7).with_payload(b"PRIVATE_CREATE".to_vec())),
            b"panic" => std::panic::panic_any(PanicsOnDrop),
            _ => Ok(Self {
                config: config.to_vec(),
                dropped: None,
                panic_drop: false,
            }),
        }
    }
    fn invoke(
        &mut self,
        capability: &[u8],
        revision: u32,
        operation: &[u8],
        input: &[u8],
    ) -> Result<Vec<u8>, Failure> {
        if capability != b"echo" || revision != 1 {
            return Err(Failure::new(23));
        }
        match operation {
            b"echo" => Ok([self.config.as_slice(), input].concat()),
            b"empty" => Ok(vec![]),
            b"fail" => Err(Failure::new(8).with_payload(input.to_vec())),
            b"panic" => std::panic::panic_any(PanicsOnDrop),
            _ => Err(Failure::new(29)),
        }
    }
}
static API: abi::ApiV1 = api::<Echo>(b"{}");
unsafe fn copy(bytes: abi::OwnedBytes) -> Vec<u8> {
    let result = if bytes.len == 0 {
        vec![]
    } else {
        unsafe { std::slice::from_raw_parts(bytes.data, bytes.len) }.to_vec()
    };
    unsafe { API.free_buffer.unwrap()(ptr::null_mut(), bytes) };
    result
}
unsafe fn new(config: &[u8]) -> *mut c_void {
    let mut instance = ptr::null_mut();
    let mut error = abi::OwnedBytes::default();
    assert_eq!(
        unsafe { API.create_instance.unwrap()(abi::Bytes::new(config), &mut instance, &mut error) },
        0
    );
    assert!(error.data.is_null());
    instance
}
unsafe fn call(instance: *mut c_void, operation: &[u8], input: abi::Bytes) -> (i32, Vec<u8>) {
    let mut output = abi::OwnedBytes::default();
    let status = unsafe {
        API.invoke.unwrap()(
            instance,
            abi::Bytes::new(b"echo"),
            1,
            abi::Bytes::new(operation),
            input,
            &mut output,
        )
    };
    (status, unsafe { copy(output) })
}

#[test]
fn module_table_preserves_instance_state_and_success_error_buffer_ownership() {
    assert_eq!(API.header.abi_version, abi::ABI_VERSION);
    assert_eq!(API.header.struct_size as usize, size_of::<abi::ApiV1>());
    unsafe {
        let first = new(b"first:");
        let second = new(b"second:");
        assert_eq!(
            call(first, b"echo", abi::Bytes::new(b"one")),
            (0, b"first:one".to_vec())
        );
        assert_eq!(
            call(second, b"echo", abi::Bytes::new(b"two")),
            (0, b"second:two".to_vec())
        );
        assert_eq!(
            call(first, b"fail", abi::Bytes::new(b"PRIVATE_INVOKE")),
            (8, b"PRIVATE_INVOKE".to_vec())
        );
        assert_eq!(call(first, b"empty", abi::Bytes::new(b"")), (0, vec![]));
        assert_eq!(call(first, b"unknown", abi::Bytes::new(b"")), (29, vec![]));
        API.destroy_instance.unwrap()(first);
        API.destroy_instance.unwrap()(second);
    }
    let failure = Failure::new(8).with_payload(b"PRIVATE_INVOKE".to_vec());
    assert!(!format!("{failure} {failure:?}").contains("PRIVATE_INVOKE"));
}

#[test]
fn creation_errors_and_unwinding_panics_never_publish_an_instance() {
    for (config, expected, payload) in [
        (b"fail".as_slice(), 7, b"PRIVATE_CREATE".as_slice()),
        (b"panic".as_slice(), 19, b"".as_slice()),
    ] {
        let mut instance = ptr::dangling_mut::<c_void>();
        let mut error = abi::OwnedBytes::default();
        assert_eq!(
            unsafe {
                API.create_instance.unwrap()(abi::Bytes::new(config), &mut instance, &mut error)
            },
            expected
        );
        assert!(instance.is_null());
        assert_eq!(unsafe { copy(error) }, payload);
    }
    unsafe {
        let instance = new(b"ok");
        assert_eq!(call(instance, b"panic", abi::Bytes::new(b"")), (19, vec![]));
        // A caught invocation panic does not consume the instance.
        assert_eq!(
            call(instance, b"echo", abi::Bytes::new(b"next")),
            (0, b"oknext".to_vec())
        );
        API.destroy_instance.unwrap()(instance);
    }
}

#[test]
fn malformed_native_arguments_clear_outputs_and_return_provider_policy_status() {
    let invalid = [
        abi::Bytes {
            data: ptr::null(),
            len: 1,
        },
        abi::Bytes::new(&[0; 65]),
    ];
    for config in invalid {
        let mut instance = ptr::dangling_mut::<c_void>();
        let mut error = abi::OwnedBytes {
            data: ptr::dangling_mut::<u8>(),
            len: 99,
        };
        assert_eq!(
            unsafe { API.create_instance.unwrap()(config, &mut instance, &mut error) },
            11
        );
        assert!(instance.is_null() && error.data.is_null() && error.len == 0);
    }
    unsafe {
        let instance = new(b"ok");
        for input in invalid {
            assert_eq!(call(instance, b"echo", input), (11, vec![]));
        }
        assert_eq!(
            call(ptr::null_mut(), b"echo", abi::Bytes::new(b"")),
            (11, vec![])
        );
        assert_eq!(
            API.invoke.unwrap()(
                instance,
                abi::Bytes::new(b"echo"),
                1,
                abi::Bytes::new(b"echo"),
                abi::Bytes::new(b""),
                ptr::null_mut()
            ),
            11
        );
        API.destroy_instance.unwrap()(instance);
        API.destroy_instance.unwrap()(ptr::null_mut());
        API.free_buffer.unwrap()(ptr::null_mut(), abi::OwnedBytes::default());
    }
}

#[test]
fn destruction_runs_once_and_contains_a_provider_destructor_panic() {
    let dropped = Arc::new(AtomicUsize::new(0));
    let instance = Box::into_raw(Box::new(Echo {
        config: vec![],
        dropped: Some(dropped.clone()),
        panic_drop: true,
    }))
    .cast();
    unsafe { API.destroy_instance.unwrap()(instance) };
    assert_eq!(dropped.load(Ordering::SeqCst), 1);
}
