# Confido provider architecture

The SDK's `confido` extension composes Confido's native Veraison engine with the
existing generic extension host. The provider is a Rust C ABI module containing
an embedded Confido C ABI library. The implementation language of the engine is
not part of the SDK interface. No verifier subprocess or service is required.

Standalone `appraise` accepts a caller-supplied Confido request v4. When attached
to a `ServiceInfo` reader, the provider extracts producer Evidence from the
response and uses Confido to adapt it into request v4 for appraisal. The SDK host
retains observer output for the application. A separate connection capability
supplies the signed session-binding fixture.

The [provider guide](README.md) documents configuration and invocation. The
[session-binding guide](session-binding.md) describes the fixture protocol and
transport integration. The [qualification record](qualification.md) identifies
the tested artifacts, platforms and remaining deployment limits.

## RATS vocabulary

This integration uses the roles and artifacts of RFC 9334. Remote attestation
includes Evidence production, appraisal and a Relying Party decision.
[RATS terminology](https://www.rfc-editor.org/rfc/rfc9334.html#section-4).

| Term | Meaning in this integration |
| --- | --- |
| Attester | Produces Evidence about a target environment. |
| Evidence | Claims about that environment supplied to a Verifier for appraisal. |
| Verifier | Appraises Evidence using policy and supporting material. Confido implements this role. |
| Endorsements | Statements that support appraisal of the target environment or its keys. |
| Reference Values | Expected values used to appraise measurements or other claims. |
| Appraisal Policy for Evidence | Rules used by the Verifier. The selected Confido context determines the supported fixed policy. |
| Attestation Results | Verifier output describing appraisal findings. Here the native engine produces a signed EAR. |
| EAR | EAT Attestation Results, returned as a signed token in Confido's native `go-ear-dotted/1` format. |
| Relying Party | Application logic that consumes Attestation Results and decides whether to act. |
| Appraisal Policy for Attestation Results | Application rules for evaluating those results before permitting an action. |

The Verifier library and the application's Relying Party logic execute in the
same SDK process. The native provider is trusted executable code. The metadata
endpoint can relay Evidence produced elsewhere, so its URL alone does not
identify the Attester or the environment described by that Evidence.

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
those expectations. EAR admission checks the signature, validity and association
with the request, selection and attempt. Native success may carry a signed
negative result. The application evaluates the authenticated claims under its
Appraisal Policy for Attestation Results before permitting an action.

## Data path

The diagram follows a Service Info observation with successful appraisal
invocation and EAR admission. The authenticated result can describe a negative
appraisal. Native Veraison appraisal uses Confido's C ABI 3. EAR authentication
runs in Confido's thin Rust client, linked into the SDK provider.

```mermaid
flowchart TD
    T[Attester] -->|Evidence| S[Service Info endpoint]
    S -->|Raw response| I[SDK ServiceInfo reader]
    I -->|on_response bytes| A[SDK Confido adapter]
    C[Local approval and attempt] --> A
    V[Confido native Veraison / C ABI 3] -->|Original signed EAR| E[Confido thin Rust client / EAR authentication]
    A -->|Request v4| V
    A -->|Original request and local expectations| E
    E -->|Original EAR and authenticated claims| A
    A -->|Observer result and source artifact| H[SDK records and private artifact files]
    H -->|Explicit access| P[Application / Relying Party]
    P --> D[Apply result policy and decide action]
```

For an observer call, the application creates a configured provider instance
and explicitly attaches it to a `ServiceInfo` reader. The reader fetches the
response through its configured transport and passes its raw body to
`ga4gh.service-info.observer` revision 1, operation `on_response`.

The adapter extracts the top-level `evidence` value. Confido constructs the
appraisal request from that producer input and locally selected context,
material/model identities, nonce and certificate collateral. Peer-provided
policy or context fields cannot replace the local selection. Confido owns
Evidence parsing, appraisal and EAR authentication. The adapter routes these
operations and translates failures into the SDK capability contract.

With collection-only configuration (`{}`), the observer retains Evidence without
invoking appraisal. Standalone `appraise` accepts a caller-supplied request v4
directly. Result-only `admit` authenticates an existing EAR against the original
request and local expectations through Confido's EAR authentication. These
standalone operations return their result to the caller through the generic
invocation API.

Standalone `appraise` preserves every request-body byte, including trailing
whitespace. For observer calls the adapter retains exact extracted source JSON,
then Confido adapts producer wire into a different request representation.
Source, request, request evidence, CoRIM CBOR and fixed rendered Rego each retain
their specified identities; reserialization never claims unchanged source identity.
See [configuration and migration](README.md#interfaces-and-migration).

### Service Info source and observer output

The `evidence` property is an adapter-specific convention. GA4GH Service Info
and RATS do not define this property's Evidence format. This partial response
illustrates the source location, with the actual payload determined by Confido's
supported producer format.

```json
{
  "id": "example-service",
  "evidence": {"profile_specific_evidence": "..."}
}
```

The extracted JSON value retains its exact text, including internal whitespace
and explicit `null`. An absent property yields `missing_evidence`. Confido owns
validation of a present value for appraisal. Duplicate `evidence` keys fail
extraction. Local instance configuration supplies appraisal settings independently
of this response.

The adapter returns the shared observer envelope with required `result` and
optional `artifacts`. An empty artifact list is omitted, including for
`missing_evidence`.
After appraisal completes and EAR admission succeeds, `result` contains the original
EAR and authenticated claims plus the source and request digests. Collection
without appraisal yields `not_appraised`. Appraisal or EAR admission failure
yields `appraisal_error` with safe error classifications. The extracted source
is retained as an artifact even when appraisal fails. Observer invocation,
envelope decoding and host storage failures become host record errors.
Extraction failures also fail the observer call.

The generic host retains opaque result JSON, artifact content and private
temporary files. It correlates observations with the requested endpoint,
response digest and observation time. The application reads these records
explicitly and applies its own policy. Collection states and technical failures
remain distinguishable from signed negative Attestation Results.

Endpoint URLs can contain sensitive query parameters or userinfo. Treat
explicitly accessed correlation data as private when logging or sharing records.

The [observer reference](README.md#observe-service-info) specifies output fields
and the [shared protocol guide](../../extension-protocol/README.md) defines the
envelope. Source correlation identifies the response behind a retained
observation.
Protected dispatch uses the separate connection-admission path below.

## Appraisal and connection guarantees

The verifier capability's metadata advertises `scope: evidence_only` and an
empty `binding_profiles` list. These are implementation metadata for
`ga4gh.attestation.verifier` revision 2. The packaged provider also exposes
`ga4gh.transport.connection` revision 1 through the independent binding C ABI.
A signed EAR from the appraisal path therefore needs separate connection-binding
and application-policy checks before it can support protected dispatch.

| Path | Outcome or target | Remaining requirement |
| --- | --- | --- |
| Standalone appraisal or Service Info observation | Authenticated EAR associated with the request and locally approved selection and attempt. Collection-only mode retains the source. | The Relying Party evaluates the claims. Observation has no per-request challenge channel and cannot establish fresh exchange with the producer or bind the result to the current TLS peer. |
| Signed connection-binding fixture | A fresh challenge and signed commitment to the live TLS connection. The host sends protected traffic only on that admitted socket. | The fixture uses synthetic evidence. Production hardware and workload composition remain in [#377](https://github.com/ga4gh/ga4gh-sdk/issues/377). |
| Production Attester/Verifier composition planned in #377 | The selected profile must connect authenticated Evidence and its appraisal to locally derived connection expectations. | Establish the attested boundary, key/workload placement, freshness mechanism and claim coverage with deployment evidence. |

The fixture's connection challenge and an appraisal attempt nonce serve different
paths. Configuring a nonce and validity bounds for an observer supplies local
expectations, while a fresh exchange requires a protocol with the producer.
Freshness also depends on when the underlying claims were generated.
[RATS freshness considerations](https://www.rfc-editor.org/rfc/rfc9334.html#section-10).

Binding and appraisal coverage depend on the selected profile and deployment.
Workload placement, revocation/currentness and application or GPU measurement
coverage require their own evidence. The
[qualification limits](qualification.md#reused-evidence-and-unperformed-work)
identify the current verification boundary.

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
composition remains SDK #377. Appraisal executes locally through the embedded
module using Confido's supported fixed policy contexts.

The unchanged observer host bounds replies at 64 MiB, artifacts at 16, matching
observers at 16, in-flight reads at 16, endpoint cache at 16, and retained encoded
replies at 64 MiB. Superseded callbacks are skipped before dispatch; active ones
are drained, and late completion cannot replace newer observations. HTTP failure
retains earlier records with original timestamps. Rust-held records retain files;
Python snapshots copy content and may outlive their temporary paths.

The reply limit applies to the serialized JSON envelope, which can carry an
EAR, authenticated claims and the source encoded as an artifact string.
The retained-reply budget counts encoded reply bytes. Response bodies, decoded
values, native engine state and caller-held records consume additional memory.
