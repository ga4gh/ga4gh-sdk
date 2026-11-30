# Extension capability protocols

`ga4gh-extension-protocol` owns JSON capability contracts shared by extension
providers and hosts. It depends only on Serde and serde_json. The native ABI and
runtime remain independent of JSON; no Rust type crosses a library boundary.

## Service Info observer revision 1

The capability is `ga4gh.service-info.observer`, revision `1`, operation
`on_response`. Its input bytes are the raw UTF-8 Service Info response body,
without an outer request envelope. A successful native invocation returns:

```json
{
  "result": {"provider_defined": true},
  "artifacts": [
    {"name": "observation", "media_type": "text/plain", "content": "UTF-8 text"}
  ]
}
```

`result` is required and can be any JSON value, including null. Its model and
meaning belong to the provider/application. The receiving host retains its raw
JSON tokens and inner formatting, including large integers and decimal/exponent
spelling. Parsing into a generic JSON number tree can lose this information.
Python observer bindings expose this result as JSON **text**, rather than
converting it to Python numbers or dictionaries.

`artifacts` may be omitted, in which case it is empty. If present, it must be an
array. Each artifact has three required string fields: `name`, `media_type`,
`content`. Content is UTF-8 text, escaped as a JSON string. The name is an opaque
label, never a path. Unknown and duplicate envelope/artifact fields, missing
required fields, invalid field types and trailing input are rejected. `result`
is opaque: these field restrictions do not apply inside it.

Non-Rust providers implement this JSON contract and C ABI v1 directly; using
this crate is optional. The native provider allocates the returned byte buffer,
and the host copies it and calls the provider's `free_buffer` on success and
failure. See the [ABI contract](../docs/extensions.md#plugin-abi-and-migration).

## Rust providers

```rust
use ga4gh_extension_protocol::service_info::{Artifact, Reply};
use serde::Serialize;

#[derive(Serialize)]
struct Observation<'a> { state: &'a str }

let text = String::from("provider-owned text");
let reply = Reply {
    result: Observation { state: "collected" },
    artifacts: vec![Artifact {
        name: "observation".into(),
        media_type: "text/plain".into(),
        content: text.as_str().into(),
    }],
};
let bytes = reply.encode().expect("serializable observation");
```

`Reply` serializes the typed result directly; `Artifact` stores borrowed or owned
text using `Cow<str>` (`&str.into()` borrows without allocating). The encoder
omits an empty artifact list. Encoding follows serde_json conversions: non-finite
Rust `f32`/`f64` values become JSON null. Providers that need rejection or another
representation must validate their model or implement its serialization. This
does not affect the decoder's preservation of already encoded JSON tokens or
results serialized from `RawValue`. Neither `Reply` nor `Artifact` implements
`Debug`; inspect potentially sensitive fields explicitly.

Use the module's `CAPABILITY`, `REVISION` and
`ON_RESPONSE` constants for descriptors, negotiation and dispatch. The
[standalone native observer](../examples/native-observer/README.md) builds with
this crate and the native runtime, without the full SDK or a Verifier.

## Host limits and ownership

`decode_reply::<16>(&bytes)` preserves the result as `Box<RawValue>` and rejects
the seventeenth artifact before decoding its fields or allocating its strings.
The host chooses the count limit; the decoder does not impose retention,
filesystem, endpoint, scheduling, or trust policy. Its input slice must already
be size-bounded. Decoder errors can contain input field names; keep those out
of ordinary diagnostics.

The Service Info host introduced in [#376](https://github.com/ga4gh/ga4gh-sdk/pull/376)
uses a 64 MiB native reply bound **before copying**, at most 16 artifacts per
reply, 16 attached matching observers, 16 in-flight reads, 16 cached endpoints,
and 64 MiB of retained encoded replies. The host owns those limits, endpoint
correlation, private temporary files and record lifetime, safe failure logging,
ordering and cancellation. Sharing this codec does not move those policies.

Service Info results are advisory observations. That protocol defines neither an evidence
schema nor attestation appraisal, TLS session binding, or request admission.

## Connection capability

[`connection`](src/connection.rs) defines `ga4gh.transport.connection` revision 1.
An enabled provider receives `prepare` with an HTTPS origin and returns a bounded
transport plan. After a credential-free bootstrap POST on the owned TLS socket,
`complete` receives opaque local state, actual exporter bytes, authenticated leaf
certificate DER, HTTP status and response bytes. It returns `{ "allow": true }`
to permit the originating request; any other result fails closed.
The types have no evidence or provider-specific policy model. See the
[host contract](../docs/session-binding.md) for limits, lifecycle and activation.
