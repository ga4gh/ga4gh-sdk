# Standalone Service Info observer

This deliberately small provider uses only the shared JSON protocol and native
runtime (plus serde_json), in its own Cargo workspace. It echoes one valid JSON
response as an opaque result and a borrowed text artifact. It has no GA4GH SDK,
CLI, network client or Verifier dependency, and makes no trust decision.

From the repository root:

```sh
make observer-protocol
```

That target formats, lints and builds the provider, packages it with the shared
SDK packager, then installs and calls it through the SDK's native host. It checks
raw result tokens, artifacts, bounded output and structured invocation failure.
The provider accepts at most 8 MiB of input; this is its own input policy.

To build only the library:

```sh
cargo build --locked --manifest-path examples/native-observer/Cargo.toml
```

See the [wire contract and Rust API](../../extension-protocol/README.md) and
[native runtime rules](../../extension-runtime/README.md). Host storage and
Service Info integration belong to the SDK, outside this example.
