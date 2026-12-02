# Confido provider architecture

The SDK's `confido` extension composes Confido's native Veraison engine with the
existing generic extension host. The provider is a Rust C ABI module containing
an embedded Confido C ABI library. The implementation language of the engine is
not part of the SDK interface. No verifier subprocess or service is required.

## Ownership and trust

| Layer | Owner and responsibility |
| --- | --- |
| Generic SDK extension ABI 1 | Installation, artifact integrity, capability negotiation, serialization, buffer ownership, close/drain |
| Adapter verifier capability 2 | Local configuration, exact request forwarding, safe failure translation and EAR admission |
| Confido C ABI 3 | Immutable CoRIM/model admission, Veraison appraisal, native signed EAR |
| Confido thin Rust client | Exact producer-wire adaptation and Ed25519 EAR authentication/association |
| Generic observer capability 1 | Raw response delivery, correlation, bounded result/artifact storage |
| Confido binding C ABI 1 | TLS exporter transcript and signed binding verification |
| Generic connection capability 1 | TLS 1.3 connection ownership and gate before protected dispatch |
| Application | Provenance approval, local pins/fresh attempt, result policy and admission |

The native operator admits one unsigned CoRIM/model selection and signing key.
Caller expectations are independent of discovery and peer messages. A syntactically
admitted material is not authenticated publisher provenance. The adapter checks
engine selection against caller pins and authenticates original EAR bytes against
those expectations. Native success may carry a signed negative result. Application
permission is a separate decision.

## Data path

```mermaid
flowchart TD
    C[Local approval and attempt] --> A[SDK Confido adapter]
    S[Service Info raw evidence] --> A
    A -->|Exact request v4| N[Confido C ABI 3 / Veraison]
    N -->|Original signed EAR| A
    A -->|Authenticate and bind local expectations| R[Token and canonical claims]
    A -->|Original source artifact and separate digests| H[SDK observer records]
    R --> P[Application admission policy]
```

Standalone `appraise` preserves every request-body byte, including trailing
whitespace. For observer calls the adapter retains exact extracted source JSON,
then Confido adapts producer wire into a different request representation.
Source, request, request evidence, CoRIM CBOR and fixed rendered Rego each retain
their specified identities; reserialization never claims unchanged source identity.
See [configuration and migration](README.md#interfaces-and-migration).

## Decision: embed the native module

Status: accepted for SDK #390. A separate provider name would fragment existing
configuration; removing binding would break the required transport gate. A
runtime library path would add an independently replaceable executable outside
the installed artifact hash. The existing provider therefore embeds the module
built at the root Confido source pin, keeping appraisal C ABI 3 and binding C ABI 1
separate inside the same artifact. Build tools and language versions remain
Confido-owned. Native notices are embedded and available explicitly.

The native module is extracted into a private temporary file and loaded once
per loaded adapter. Both its Go runtime and the containing Rust provider remain mapped for process
lifetime. The adapter retains its own loader reference: Rust thread cleanup
callbacks can run after the SDK releases its last module handle, and must retain
their executable code too. Engine handles and all returned native buffers
retain normal close/free ownership. Repeated module loads can retain native
runtime memory; they do not imply process isolation. Input/output caps and SDK
serialization apply at the adapter boundary. Native relative appraisal deadlines
bound calls; host cancellation does not terminate a synchronous native call.

## Decision: cancellation under SDK ABI 1

The host serializes invocation and destruction on an instance. Its ABI carries
no per-call cancellation callback or out-of-band attempt handle. A `cancel`
operation invoked on that same instance would wait behind synchronous appraisal
and could not interrupt it. This migration therefore maps the supported mechanism:
the configured native relative deadline bounds appraisal, SDK host cancellation
abandons its waiting operation, and instance destruction drains the native call.
It does not advertise interruptible native appraisal. Wiring Confido's cancel
entry point requires a future host interface that can reach it during invocation;
loading the symbol alone would not implement cancellation. This is the explicit
limit required by SDK #390, rather than a claim of host-triggered native cancel.

## Transport and observer limits

Service Info observation supplies no fresh challenge exchange and cannot alone
prove that the TLS peer owns the attested workload key. The separate binding
path preserves the connection gate and delegates cryptography to Confido. Its
historical `confido-binding-fixture-v1` name describes the supported synthetic
binding protocol; it is not hardware evidence appraisal. Production workload
composition remains SDK #377. No HTTPS route or arbitrary policy injection is
advertised by this adapter.

The unchanged observer host bounds replies at 64 MiB, artifacts at 16, matching
observers at 16, in-flight reads at 16, endpoint cache at 16, and retained encoded
replies at 64 MiB. Superseded callbacks are skipped before dispatch; active ones
are drained, and late completion cannot replace newer observations. HTTP failure
retains earlier records with original timestamps. Rust-held records retain files;
Python snapshots copy content and may outlive their temporary paths.
