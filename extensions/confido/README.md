# Confido extension

`confido` exposes `appraise` in `ga4gh.attestation.verifier` revision 1 and
`on_response` in `ga4gh.service-info.observer` revision 1. It calls the actual
[Confido Verifier](https://github.com/genxnetwork/confido/tree/dc5b3633385a92ebcff447a849c7b7cdd6c0047a/verifier),
pinned to upstream integration commit `dc5b3633385a92ebcff447a849c7b7cdd6c0047a`.
Prepared verification is merged through [JAN PR #16](https://github.com/jandigitrust/confido/pull/16)
and synchronized to GENXT. Invocation API ownership is tracked in
[JAN #14](https://github.com/jandigitrust/confido/issues/14), following merged
[PR #15](https://github.com/jandigitrust/confido/pull/15). The adapter uses the shared
native runtime merged in [SDK PR #378](https://github.com/ga4gh/ga4gh-sdk/pull/378).
The existing SDK loader supplies installation, capability negotiation, instances
and calls in Rust and Python. There is no separate binding package.

## Background

Confido originated as a GENXT initiative exploring confidential computing and
attested TLS (aTLS), developed through engagement with the GA4GH Data Security and
Cloud Work Streams. The approach was presented at GA4GH Connect 2024 in the
[aTLS presentation](https://docs.google.com/presentation/d/11pN19yrnDjoF6G7PMaSKodXGVTsbhfu-keyzrrLFcU0),
during the session
[“Towards GA4GH-Powered SPEs/TREs”](https://docs.google.com/document/d/1RgFCWumOtk-Ik8UftEqKUR53kuKCm5Y1/).

An early proof of concept was demonstrated at ELIXIR BioHackathon Europe 2024
through [Project 30: The BioHackathon Cloud](https://github.com/elixir-europe/biohackathon-projects-2024/blob/main/30.md),
exploring private LLM inference and confidential task execution.
[Participant feedback](https://github.com/elixir-cloud-aai/generic-issues/issues/17#issuecomment-2457595058)
highlighted the importance of understandable verification results, clearer
explanations of attestation artifacts, and the ability to inspect the Confido
implementation. The demonstrations and broader collaboration were subsequently
covered in [Nebius’s BioHackathon retrospective](https://nebius.com/blog/posts/elixir-biohackathon).

The prototype surfaced questions about evidence appraisal, binding evidence to
the communicating peer, and assurance of system state after attestation.
Subsequent applied R&D, including work by JAN DIGITRUST, informed the project’s
direction. Confido is now being developed openly with a focus on the Verifier
role: appraising Evidence against configured policy, trust anchors
and reference values. The project history and rationale for an inspectable,
open verifier are documented in [Confido #8](https://github.com/genxnetwork/confido/issues/8).

This development follows and informs [TRE Open Suite](https://www.ga4gh.org/gif_project/tre-open-suite/),
a GA4GH Implementation Forum initiative developing an open framework for
federated Trusted Research Environments, including modular security components
and programmatic trust management. The Confido extension brings evidence
appraisal into GA4GH SDK applications through the existing extension mechanism,
while keeping the Verifier’s implementation independent of the base SDK.

## Install

```sh
python3 extensions/confido/package.py target/confido-package
ga4gh-cli extension add target/confido-package/manifest.json
ga4gh-cli extension enable confido
```

The adapter is a root Cargo workspace member: dependencies and the Verifier Git
revision are owned by root `Cargo.toml` and resolved in root `Cargo.lock`.
`make confido-extension` builds and tests it separately using the common target
directory. The base SDK does not link the Verifier. See the
[dependency guide](../../docs/dependency-management.md).

Run the authoring Make targets sequentially within a checkout. Packaging requires
stable build inputs and exclusive ownership of its target/output trees for the
whole operation. Concurrent runs need separate checkouts/target and output trees
or external serialization; isolated CI jobs have their own checkouts.

The build wrapper delegates to the SDK's [shared packaging helper](../../docs/extensions.md#package-a-native-provider), supplying Confido's Cargo package and library target.

Build prerequisites are the repository's Rust toolchain and Python 3. This creates
a target-specific C ABI v1 library and a manifest with its SHA-512 digest.
Loading it executes trusted native code with the host application's privileges.
The old `confido.ga4gh-sdk-extension.json` and its Rust ABI binary are incompatible;
rebuild and reinstall explicitly.

## Method contract

Pass the exact bytes of upstream's
[verification-input-v2 envelope](https://github.com/genxnetwork/confido/blob/dc5b3633385a92ebcff447a849c7b7cdd6c0047a/schemas/verification-input-v2.json).
It has `schema_version: 2`, base64-encoded report, AMD chain, VCEK, reference and
policy bytes, plus the caller's expected nonce and evaluation time. The evidence
profile is `azure-snp-vtpm-ima/1`, wire version 1. The caller selects policy, trust
anchors and reference values independently of the untrusted service response.
The verification profile is selected in the decoded policy's `profile` field;
the pinned Verifier validates it against its advertised supported profile.
Confido owns bounded request decoding, policy/context validation, typed failures
and support metadata; the extension maps these to the SDK ABI. The build script
uses the same pinned backend as the runtime to generate its descriptor.
Standalone calls use instance configuration `{}` and supply verification inputs
per call. Service Info observers use the report-free local configuration below.

The result is upstream's JSON `VerificationResult` unchanged: status, reason,
checks, profile/version, evidence/policy/reference hashes, expected nonce,
evaluation time and limitations. A negative appraisal returns a result, including
`invalid_evidence`, `policy_mismatch`, `unsupported_profile` or `incomplete_input`.
It is separate from an extension invocation failure:

| Native status | Meaning |
| --- | --- |
| 1 | Invalid input envelope, policy, context or size |
| 2 | Unsupported operation/capability revision |
| 3 | Technical provider failure |
| 4 | Unsupported policy profile or input/policy/verifier-configuration schema version |

The SDK exposes these as `ExtensionError.status`; default errors contain no input
or backend error strings. Raw result JSON can contain evidence-derived details:
inspect or log it explicitly. Requests are limited to 16 MiB; Confido also limits
report/reference bytes to 4 MiB each and policy/endorsements to 64 KiB each.

## Call from Rust or Python

The [Rust example](../../examples/downstream-sdk/examples/confido-appraise.rs)
uses only the public SDK API:

```sh
cargo run --manifest-path examples/downstream-sdk/Cargo.toml --example confido-appraise -- \
  /path/to/extensions.json /path/to/verification-input.json
```

Python uses the same loader, without importing Confido models or another package:

```python
import json
from pathlib import Path
from ga4gh_sdk import ExtensionManager

manager = ExtensionManager("/path/to/extensions.json", "/path/to/extensions")
resolved = manager.resolve("confido", capabilities={"ga4gh.attestation.verifier": [1]})
instance = manager.create_instance(resolved, b"{}")
reply = instance.invoke("ga4gh.attestation.verifier", "appraise",
    Path("verification-input.json").read_bytes(), max_output_bytes=1 << 20)
result = json.loads(reply)
print(result["status"])
```

## Architecture and RATS terminology

See [Confido evidence verifier architecture](architecture.md) for
roles, messages, policy ownership, data flow, storage and the current guarantees.
Evidence is the Verifier input; Attestation Results are its appraisal output.
The application acts as the Relying Party and decides what action to take.

## Observe Service Info

Attach at most 16 explicitly initialised observer instances with `ServiceInfo::with_observers`
in Rust or `ServiceInfo.with_observers` in Python. Instances can be selected using
`ExtensionManager::from_configuration` in Rust. `required: true` enforces instance
initialisation; interpreting appraisal results remains the application's job.

The SDK passes the entire raw response to `on_response`. The Confido **adapter**
extracts the top-level `evidence` additional property; its value is the existing
Evidentia `AttestationResponse` JSON, including TEE report, vTPM quote and
certificate. This is our extension field, not a field defined by GA4GH. The
Verifier core receives only the extracted evidence. The SDK knows neither this
field name nor a TEE/vTPM model. `AttestationResponse` is the upstream type name;
its input role here is Evidence, not Attestation Results. Exact JSON bytes inside
`evidence` are preserved; duplicate top-level
`evidence` fields are rejected as ambiguous.

Migration before release: the former experimental top-level `attestation`
property is replaced by `evidence`; update producers accordingly. The adapter
reads only `evidence`, without a legacy-field fallback. This is an SDK adapter
convention, not a GA4GH- or RATS-standardized JSON property.

Configure the observer with two independently selected local inputs:

```json
{
  "appraisal": {
    "verifier": {
      "schema_version": 1,
      "inputs": {"amd_chain": "BASE64", "vcek": "BASE64", "reference": "BASE64"},
      "policy": "BASE64"
    },
    "context": {"expected_nonce_base64": "BASE64_32_BYTES", "evaluation_unix_seconds": 1750000000}
  }
}
```

`appraisal.verifier` is Confido's
[`verifier-configuration-v1`](https://github.com/genxnetwork/confido/blob/dc5b3633385a92ebcff447a849c7b7cdd6c0047a/schemas/verifier-configuration-v1.json):
policy and material without a report or expected context. `appraisal.context`
uses Confido's explicit nonce/time wire decoder. The adapter owns only this outer
composition; Confido decodes and validates the two inputs at instance creation.
`PreparedVerifier` retains policy/material, and each observation supplies the
exact extracted evidence plus the locally selected context to its `verify` call.
Malformed configuration, invalid policy or context, and unsupported versions
fail instance creation with the corresponding native status. Creation does not
approve the provenance of policy/material or appraise any service evidence.

To change policy or expected context, create a new instance/reader. The generic
observer hook has no per-request challenge channel: this configuration does not
issue challenges, update evaluation time or establish freshness. Do not adopt
policy/material or expected context from the peer response.

Migration: the previous experimental `{"appraisal": <verification-input-v2>}`
template is no longer accepted. Split its local material/policy into
`appraisal.verifier`, move its context to `appraisal.context`, and remove its
report. Standalone `appraise` continues accepting invocation-v2 unchanged.
[`examples/observer-configuration.json`](examples/observer-configuration.json)
shows the local configuration shape with empty endorsement/reference inputs and
all-zero placeholder policy pins. It cannot establish trust in a service; supply
locally approved real policy/material for actual appraisal.

Explicit `"appraisal": null` is rejected as invalid local configuration.
With configuration `{}`, evidence is collected with `status: not_appraised`.
An absent field yields `status: missing_evidence`. With local appraisal configuration, `result`
contains the upstream appraisal unchanged, or `status: appraisal_error` with the
native `error_status` when appraisal cannot run. It never substitutes the
service's identity, policy or context for local expectations.

The [Rust discovery example](../../examples/downstream-sdk/examples/confido-service-info.rs)
loads a trusted configured observer. Python uses the same native instance:

```python
from ga4gh_sdk import Configuration, ServiceInfo

resolved = manager.resolve("confido", capabilities={"ga4gh.service-info.observer": [1]})
configuration = Path("observer-configuration.json").read_bytes()
observer = manager.create_instance(resolved, configuration)
reader = ServiceInfo(Configuration("https://service.example/tes/v1/")).with_observers([observer])
reader.get_service_info()
record, = reader.extension_records()
result = json.loads(record["result"]) if record["result"] is not None else None
status = result["status"] if result is not None else record["error"]
```

`extension_records()` retains opaque results and UTF-8 artifacts in memory,
associated with the actual requested endpoint, exact response digest and local
observation time. Rust's `record.result` holds an owned `RawValue`; Python's
`record["result"]` holds the original JSON text. Parsing is explicit, so large
integer, decimal and exponent tokens survive the generic host and binding.
Decode it explicitly when a parsed Python view is needed. Artifact paths remain strings,
using Python filesystem decoding to preserve non-UTF-8 Unix path bytes.
Evidence also lives in private temporary files; artifact labels
never become paths. Rust records retain those files until their last owner is
dropped. Python paths live until the reader replaces or releases the record.
Returned endpoint URLs may include sensitive query/userinfo data, alongside
sensitive evidence/results; accessing records is explicit. Default record Debug
omits these values. Python dictionaries own their content snapshots but do not
pin files: concurrent replacement can invalidate a returned temporary path.
Use the returned content when a stable snapshot is required.

Records for different endpoints are retained independently. Missing evidence or
observer failure replaces an older appraisal for the same endpoint; an older
overlapping request cannot overwrite a newer observation. HTTP failures retain
previous records and their original timestamps, while still preventing an older
in-flight request from publishing afterwards. Records are advisory observations,
not cached permission to send traffic. Observers are opt-in on the `ServiceInfo`
reader; TES/WES discovery and the CLI do not implicitly load extensions.
The cache keeps at most 16 completed endpoints and 64 MiB of encoded observer
replies (including retained native error payloads) in total, evicting older records
only when a new observation is committed. Cache recency follows commit order;
per-endpoint request-start order separately prevents stale publication.
A provider exceeding the remaining per-endpoint budget produces an observer
failure instead of retained output. This encoded-size budget does not bound
allocator overhead, native-internal allocations, or records retained by callers.
Native reply production and parsing are serialized across a reader's clones,
reserving the full 64 MiB reply allowance before calling a provider. At most one
reply pipeline can therefore use that allowance at a time. Waiting reads retain
only their original HTTP body (at most 8 MiB each), without cloning it.
Evicted files are removed unless a caller still owns the record. Failed or cancelled
HTTP fetches do not evict records or leave empty entries. At most 16 reads
may have observations in flight, including reads to the same endpoint; further reads fail with
`WouldBlock` before HTTP I/O. Overlapping requests to the same endpoint share one
pending marker, retained until all finish to prevent stale publication.
The discovery timeout covers HTTP I/O;
trusted in-process native observers are synchronous and awaited afterwards.
This interface does not claim to time out or terminate native execution.

The generic hook contract is raw UTF-8 response bytes in and JSON
`{"result": <opaque JSON>, "artifacts": [{"name": "label", "media_type": "application/json", "content": "UTF-8 text"}]}`
out. `artifacts` defaults to empty. The host bounds replies to 64 MiB and 16
artifacts (counted during decoding), performs native work and file I/O off the async executor, and stores
invocation/protocol/storage failures separately from opaque appraisal results.
Observer failures also emit a fixed warning through the caller-configured Rust
logger, without endpoint, evidence, provider payload or backend error details.

## Scope and checks

This is the standalone part of [#72](https://github.com/ga4gh/ga4gh-sdk/issues/72).
The selected Verifier advertises `scope: evidence_only` as backend API metadata,
not a RATS-standardized classification. The adapter exposes standalone
`appraise`, advertises no binding profiles, and rejects `verify_bound` as
unsupported. Its nonce/certificate/log checks do not establish binding to the
current TLS connection or relay resistance. An appraisal does not itself
authorise protected traffic; the application remains the Relying Party.

[TLS transport/session binding (#73)](https://github.com/ga4gh/ga4gh-sdk/issues/73)
and [the integration/demonstrator (#377)](https://github.com/ga4gh/ga4gh-sdk/issues/377)
can add a separate TLS-bound path with compatible Attester/Verifier support.
The existing standalone path can retain `evidence_only`. Exporter access alone
is insufficient, and a profile with no binding support cannot satisfy that
integration. See [standalone versus TLS-bound guarantees](architecture.md#standalone-and-tls-bound-paths).
These work streams belong to [attested TLS (#71)](https://github.com/ga4gh/ga4gh-sdk/issues/71).
The Service Info observer supplies the Evidence source, not connection binding.

The Verifier evaluates enrolled SNP platform policy and vTPM/IMA Evidence; its
result lists coverage and limitations. Neither the current path nor completing
#377 automatically establishes application/model/GPU coverage, continuous
assurance or automatic revocation/advisory checks. Freshness and the placement
of TLS keys/workloads require explicit profile/deployment guarantees; a synthetic
demonstrator does not prove real TEE placement. The local result is not a signed
transferable token.

Run `make confido-extension`, then `make confido-python PYTHON=python` with a
matching base SDK wheel installed. The native smoke test makes one completed
invocation of the real backend with empty evidence/material, then checks complete
result passthrough against a direct backend call. It does not assert an expected
appraisal outcome. Python replays the same invocation and classified API failures.
The adapter tests cover dispatch, metadata projection, status mapping, local-input
routing and byte preservation. Service Info tests use opaque marker JSON and
exercise collection/missing states and transport-size expansion.

The SDK contains no signed evidence fixtures, AMD certificate chains, vTPM quotes
or enrolled reference materials. The only sample configuration has empty material
and the all-zero example policy from Confido's published configuration fixture;
it exists to exercise initialization and argument forwarding, not appraisal rules.
Generic loader concurrency/lifetime and host file-permission/cache tests use the
shared C fixture outside this provider's tests.

Correct positive/negative appraisals, signatures, measurements, expected-context
semantics, decoder limits and other Verifier behavior belong to Confido's
[request regressions](https://github.com/genxnetwork/confido/blob/dc5b3633385a92ebcff447a849c7b7cdd6c0047a/verifier/src/request/tests.rs),
[appraisal tests](https://github.com/genxnetwork/confido/blob/dc5b3633385a92ebcff447a849c7b7cdd6c0047a/verifier/src/verify/tests.rs)
and [prepared API tests](https://github.com/genxnetwork/confido/blob/dc5b3633385a92ebcff447a849c7b7cdd6c0047a/verifier/src/prepared/tests.rs).
Their signed synthetic fixtures stay in that repository. The following run
evidence demonstrates those domain scenarios at the selected Verifier revision.

### Verifier execution evidence

Recorded on 2026-11-29 for selected upstream commit
[`dc5b3633385a92ebcff447a849c7b7cdd6c0047a`](https://github.com/genxnetwork/confido/tree/dc5b3633385a92ebcff447a849c7b7cdd6c0047a),
merged through [JAN PR #16](https://github.com/jandigitrust/confido/pull/16).
Local locked verifier tests on that merged revision passed all 29 tests, and
Clippy with `--all-targets -- -D warnings` passed.

The exact merged commit's upstream
[Test CI run 46297784203](https://github.com/genxnetwork/confido/actions/runs/46297784203)
passed, including the [portable job](https://github.com/genxnetwork/confido/actions/runs/46297784203/job/141455580619):
locked verifier/client tests, CLI build and dependency guard, installed Python
tests, and browser/WASM checks. This records execution of the owning Verifier
tests rather than copying their evidence-appraisal scenarios into the SDK.

These are automated fixture/contract checks; they do not establish production-TEE
appraisal or live TLS session binding.

Generic host cache, budget, cancellation and artifact-lifecycle tests live in
`lib/tests/serviceinfo_observers.rs` and use the shared opaque C fixture without
linking Confido. Rust/Python loader tests use that fixture's technical-failure
status to assert `InvocationFailed`, status 3, explicit private payload access and
safe default diagnostics. Confido owns its operational backend-error regression;
the deterministic production Verifier has no fault switch.
