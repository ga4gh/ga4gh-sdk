# Rust native provider helpers

`ga4gh-extension-runtime` implements the instance and buffer boundary of C ABI v1
for Rust providers. It depends only on the declaration-only `ga4gh-extension-abi`
crate and `std`. C/C++ providers can continue using the unchanged header directly.
The SDK loader, SDK models, CLI, JSON and verification libraries are not dependencies.

Implement `Provider` with owned state and use `export_provider!` once per native
library. Providers retain their operation dispatch, configuration, payload formats,
input limits and failure statuses. `MAX_CONFIGURATION` defaults to `MAX_INPUT`;
providers that ignore configuration may explicitly accept any valid slice. The
workflow provider is a complete independently built example in `../extensions/workflow/src/lib.rs`.

```rust
use ga4gh_extension_runtime::{Failure, Provider};

struct Echo;
impl Provider for Echo {
    const MAX_INPUT: usize = 1024;
    const INVALID_INPUT: i32 = 1;
    const PANIC_STATUS: i32 = 3;
    fn create(_: &[u8]) -> Result<Self, Failure> { Ok(Self) }
    fn invoke(&mut self, capability: &[u8], revision: u32,
              operation: &[u8], input: &[u8]) -> Result<Vec<u8>, Failure> {
        if capability != b"echo" || revision != 1 || operation != b"echo" {
            return Err(Failure::new(2));
        }
        Ok(input.to_vec())
    }
}
// In the cdylib, supply a valid static descriptor matching its manifest:
// ga4gh_extension_runtime::export_provider!(Echo, include_bytes!("descriptor.json"));
```

The helper validates native null/length arguments, clears output slots, owns the
instance allocation, and returns provider-allocated success/error bytes. Hosts
must return every output to `free_buffer` exactly once, including empty `{NULL, 0}`
outputs and creation errors with a null instance. The helper preserves provider-defined nonzero statuses;
it does not choose capability semantics or classify domain errors.

The ABI requires valid borrowed memory and a live instance, serialised invocation
per instance and destruction after outstanding calls/results. All operations may
run on arbitrary OS threads. `Provider: Send` permits transfer between threads;
`&mut self` expresses the host's per-instance serialisation rule. Different instances
may run concurrently. The helper does not make invalid/dangling foreign pointers safe.

Unwinding panics in create/invoke/destruction are contained. Aborting panics
(including a destructor panicking while provider locals are already unwinding), OOM and process panic-hook behaviour remain process-controlled.
Provider cleanup must not panic during an existing unwind. Ordinary caught panic
payloads are dropped inside another containment boundary. If that destructor
itself panics, only the secondary panic payload is deliberately leaked so it
cannot cause another unwind through the C ABI. The helpers do not change the
global panic hook or log request/error payloads. `Failure` default diagnostics
expose the status only; payload bytes are explicitly supplied by the provider.

Panic containment does not roll back provider state. Providers must remain safe
to destroy after an unwind and define any recovery/reinitialisation policy for
their own operations. Ordinary invalid requests should return `Failure`.

The ABI v1 `destroy_instance` callback returns `void`: a contained destruction
panic has no status channel back to the host. It does not certify that provider
cleanup completed. The existing process panic hook runs before containment;
providers/applications own safe cleanup telemetry. The helper adds no global hook
or default logging of panic payloads.
