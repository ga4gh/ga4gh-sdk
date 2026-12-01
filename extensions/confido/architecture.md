# Confido evidence verifier: architecture

The SDK can retrieve a GA4GH service's metadata, pass its response to an explicitly
configured native observer, and retain that observer's output. The Confido
extension uses this mechanism to extract Evidence and invoke a Verifier. This
page describes the roles, data flow and boundaries of that integration.

The implementation supports Evidence appraisal and a separate
[session-binding fixture path](session-binding.md) through the generic SDK
connection capability. The upstream Confido crate owns its binding transcript
and cryptographic verification. The extension selects the fixture parameters,
generates challenges and maps typed verification outcomes to permission and ABI
statuses. The SDK owns transport effects and opaque extension calls. Actual hardware Attester/Verifier composition remains in
[#377](https://github.com/ga4gh/ga4gh-sdk/issues/377).

## RATS vocabulary

[RFC 9334](https://www.rfc-editor.org/rfc/rfc9334.html#section-4) distinguishes
participants, messages and policies. Remote attestation is the procedure;
Evidence is its appraisal input, rather than the Verifier's result.

| Term | Meaning in this integration |
| --- | --- |
| Attester | Produces Evidence about a target environment. The metadata endpoint can relay it; serving JSON does not establish Attester identity. |
| Evidence | Claims and associated protection supplied for appraisal, such as the selected profile's TEE report and vTPM quote. |
| Verifier | Appraises Evidence; Confido implements this role here. |
| Appraisal Policy for Evidence | Locally selected rules used by the Verifier, with the profile's required trust anchors, Endorsements and Reference Values. |
| Attestation Results | The Verifier's appraisal output, including negative outcomes and relevant limitations. |
| Relying Party | The application consuming Attestation Results. |
| Appraisal Policy for Attestation Results | Application rules for interpreting those results and deciding what action to take. |

Endorsements support appraisal of an environment or its keys. Reference Values
supply expected measurements or other comparison inputs. They are not synonyms
for Evidence or for a successful appraisal.

## Components and flow

```mermaid
flowchart TD
    A[Attester] -->|Evidence| S[Service Info endpoint]
    S -->|Raw response| H[SDK ServiceInfo reader]
    H -->|on_response bytes| X[Native GA4GH adapter]
    X -->|Extracted Evidence| V[Confido Verifier]
    C[Locally selected policy, material and expected context] --> V
    V -->|Backend appraisal output| X
    X -->|Generic observer envelope| R[SDK records and private artifact files]
    R -->|Explicit access| P[Application / Relying Party]
    P --> D[Apply policy and decide action]
```

The diagram shows appraisal enabled. With collection-only configuration (`{}`),
the adapter retains Evidence without invoking the Verifier.

This is a data-flow diagram, not a claim that every arrow authenticates its
sender. An endpoint returning Evidence is not proof that the endpoint generated
it or is the environment described by it.

RATS roles are logical, not necessarily separate services. Here the Verifier
library executes inside a trusted native extension in the SDK application's
process; the Relying Party is application logic in that process. No remote
Verifier service or process isolation is implied by the diagram.

| Implementation layer | Responsibility |
| --- | --- |
| [Extension Manager](../../docs/extensions.md) | Installations, module loading, capability negotiation and instance admission. |
| [Native runtime](../../extension-runtime/README.md) | C ABI buffers, handles and panic containment. |
| [Observer protocol](../../extension-protocol/README.md) | Shared identifiers, envelope encoding and bounded format decoding. |
| [Service Info host](../../lib/src/clients/serviceinfo/observer.rs) | Raw-response dispatch, limits, records, files and lifetime. |
| [GA4GH adapter](src/lib.rs) | Extract Evidence, route local inputs, delegate and translate API failures. |
| Confido library | Evidence models, cryptography, Appraisal Policy for Evidence and appraisal output. |
| Application | Appraisal Policy for Attestation Results and decisions about actions. |

1. The application installs and enables a trusted native provider, resolves its
   capabilities and explicitly creates an instance. The Extension Manager owns
   installation and instance admission; it does not appraise Evidence.
2. The application attaches an observer to a `ServiceInfo` reader. The reader
   fetches a response through its configured transport and passes the raw body
   to `ga4gh.service-info.observer` revision 1, operation `on_response`.
3. The Confido adapter extracts the top-level `evidence` property without
   interpreting the evidence model. The Verifier owns profile-specific parsing,
   signature checks and appraisal. The selected profile consumes Evidence
   encoded as Evidentia's `AttestationResponse` JSON.
4. A prepared Verifier holds locally selected policy/material. The adapter
   supplies the extracted bytes and locally configured expected context for the
   call. Peer-provided fields do not replace that configuration.
5. The adapter serializes the backend output into the shared observer envelope.
   The generic SDK retains opaque JSON and artifacts. The application explicitly
   reads them and applies its own policy.

The base SDK and CLI production dependency graphs do not link Confido. The
extension is a root workspace member and shares dependency requirements and the
Cargo lock; selecting it builds the Verifier. Workspace resolution can fetch its
pinned Git source even when another package is selected. See
[dependency management](../../docs/dependency-management.md).

## Three different data shapes

The service response contains an adapter-specific Evidence source:

```json
{
  "id": "example-service",
  "evidence": {"profile_specific_evidence": "..."}
}
```

This is a partial response illustrating the property, not a complete valid
Service Info document. `evidence` is an adapter-specific convention; neither
GA4GH nor RATS standardizes that JSON property or the example payload. Its value
is passed to the Verifier as the Evidence input, preserving exact JSON bytes,
including explicit null. An absent property means that the response supplies no
Evidence. Duplicate `evidence` keys fail.

The adapter's local instance configuration is separate:

```json
{
  "appraisal": {
    "verifier": {"backend_specific_policy_and_material": "..."},
    "context": {"locally_selected_expectations": "..."}
  }
}
```

This illustrates configuration ownership, not a valid backend configuration.
The [runnable configuration example](examples/observer-configuration.json)
and [provider guide](README.md#observe-service-info) specify
the actual contract. `{}` enables collection without appraisal;
`{"appraisal": null}` is invalid. Standalone `appraise` uses the backend's
invocation-v2 contract, with Evidence bytes base64-encoded in `inputs.report`.

The host receives a capability envelope:

```json
{
  "result": {"provider_defined_output": "..."},
  "artifacts": [
    {"name": "evidence", "media_type": "application/json", "content": "exact extracted JSON text"}
  ]
}
```

The [shared protocol](../../extension-protocol/README.md) defines this envelope.
Its `result` can carry the backend's Attestation Results or an adapter state;
the generic SDK does not interpret it. Backend output is preserved, rather than
converted into an SDK-wide `trusted` flag. Its encoding is backend-defined,
not a universal RATS result format or a signed transferable result token.

| Output | Meaning |
| --- | --- |
| Backend appraisal output | Verifier-provided evaluation output, potentially negative or incomplete; the Relying Party interprets its coverage and limitations. |
| `missing_evidence` | The response has no `evidence` property. |
| `not_appraised` | Evidence was collected without a configured appraisal. |
| `appraisal_error` | The appraisal invocation failed; `error_status` classifies the failure. |
| Host record error | Native invocation, envelope decoding or artifact storage failed. |

Collection and invocation states are not Attestation Results. A negative appraisal
is different from a technical failure, and neither grants permission to act.

## Storage and lifetime

Rust records retain the backend result as raw JSON; Python exposes JSON text.
Neither conversion normalizes opaque number tokens. Artifacts retain extracted
text in memory and private temporary files. Artifact labels are not file paths.
Records correlate observations with the requested endpoint, response digest and
observation time; that correlation is not cryptographic session binding.

The host bounds native replies before copying (64 MiB), artifacts per reply (16),
attached matching observers (16), in-flight reads (16), cached endpoints (16),
and aggregate retained encoded replies (64 MiB). It owns scheduling, cancellation,
ordering and eviction; the protocol codec owns format decoding.

Responses already superseded before callback dispatch are skipped; running
callbacks are not interrupted. New observations replace older results for the same endpoint; late completions
cannot overwrite newer observations. HTTP failures retain prior records with
their original timestamps. Rust-held records can keep files alive after cache
eviction. Python snapshots copy content but do not retain file ownership; their
paths can become invalid after replacement/eviction. Use copied content when a
stable Python snapshot is needed.

## What an appraisal establishes

### Current standalone scope

The selected Verifier advertises `scope: evidence_only` in its API metadata.
This is an implementation scope label, not a RATS-standardized classification.
The adapter currently exposes standalone `appraise` and advertises an empty
`binding_profiles` set. The scope describes what the result establishes; it does
not mean that cryptographic or policy checks are omitted. Their coverage and
outcome are reported by the Verifier.

This path does not establish that the current TLS peer is the Attester or provide
connection-binding or relay-resistance guarantees. Configured expected nonce/time
values do not themselves implement a fresh challenge exchange. An appraisal,
including a positive one, does not itself authorize a protected request: that
remains a Relying Party decision.

### Standalone and TLS-bound paths

[#73](https://github.com/ga4gh/ga4gh-sdk/issues/73) supplies the connection-local
transport context, ownership of the checked connection and protected-traffic
barrier. [#377](https://github.com/ga4gh/ga4gh-sdk/issues/377) composes that transport
with an actual Verifier and compatible Attester/Verifier binding profile.
Authenticated Evidence must commit to locally derived connection expectations;
obtaining an exporter or separately hashing Evidence beside it is insufficient.

Completing that integration requires actual binding-profile support, including
upstream Verifier changes where necessary, and truthful capability metadata.
The current empty binding-profile set cannot satisfy it. The integration can
then add a TLS-bound verification path while preserving `evidence_only` for
standalone `appraise`. Its documented guarantees must name the implemented
profile, supported transport modes, tested deployment and trusted boundary.

| Property | What the TLS-bound integration can change |
| --- | --- |
| Binding to the checked TLS connection | #73/#377 can establish it for the selected compatible profile; the protected request must use that same checked connection. |
| Challenge exchange and freshness | #377 must specify the mechanism and its limits. A fresh response does not by itself prove all underlying measurements were recently generated; see [RFC 9334 section 10](https://www.rfc-editor.org/rfc/rfc9334.html#section-10). |
| Permission to send protected traffic | The integration enforces the configured Relying Party decision using appraisal and binding outcomes. Appraisal output itself never becomes an authorization decision. |
| TLS keys and workload inside the attested environment | This needs profile/deployment evidence about the trusted boundary. A synthetic Attester demonstrator does not prove real TEE placement. |
| Application/model/GPU measurements, continuous assurance and automatic revocation checks | These require their own coverage and implementation; completing #377 does not automatically add them. |

Successful binding may support profile-specific relay-resistance claims within
the declared trusted boundary. It does not establish where TLS keys were generated
or where the workload executes merely by associating bytes with a connection.

The [provider guide](README.md#verifier-execution-evidence)
links the exact backend revision, domain tests and execution evidence. SDK tests
exercise extraction, routing, result preservation and host ownership; cryptographic
appraisal correctness stays with the Verifier's suite.
