# Confido extension

The existing `confido` provider uses the Veraison engine through Confido's C ABI.
The packaged SDK provider embeds `libconfido.so`; runtime callers need neither
Go nor a separately configured verifier service. Go is an authoring dependency
only. The SDK's generic loader and outer extension ABI remain revision 1.

## Interfaces and migration

Provider version 0.2 uses `ga4gh.attestation.verifier` **revision 2**, Confido
appraisal C ABI **3**, native request version **4**, and signed native EARs
(`go-ear-dotted/1`). Revision 1 appraisal, `verification-input-v2`, and the old
`appraisal.verifier` / `appraisal.context` configuration are rejected. There is
no retired verifier fallback. TLS connection capability revision 1 and its
`session_binding` configuration remain supported through Confido binding C ABI
**1**, restored by [Confido #26](https://github.com/jandigitrust/confido/issues/26).
See [session binding](session-binding.md) for that independent contract.

| Previous appraisal interface | Current interface |
| --- | --- |
| Resolve verifier revision 1 | Resolve verifier revision 2 |
| Instance `{}`; per-call policy/material/context envelope | Instance schema 2 with independently approved selection and attempt |
| `appraisal.verifier` and `appraisal.context` for observers | `appraisal.native`, `selection`, `attempt`, optional `certificate_table` |
| Verification input v2 | Exact Confido request-v4 bytes for `appraise` |
| Historical Rust result object | `{ "token": "original signed EAR", "claims": { ... } }` |
| Historical provider failures | Safe `{error_status, stage, kind}` payload; table below |

`{}` (or `{"schema_version":2}`) still enables collection without appraisal.
Binding-only configurations remain valid. Explicit `null` for `appraisal` or
`session_binding` is invalid. Unsupported fields/versions fail during creation.
The sample [observer configuration](examples/observer-configuration.json) enables
collection; an appraising configuration needs real, operator-admitted material.

Schema 2 appraisal fields:

| Field | Contract |
| --- | --- |
| `selection.context` | `attested-snapshot/1`, `/2`, or `/3` |
| `selection.material_sha256` | Lowercase hex SHA-256 of exact admitted unsigned CoRIM CBOR |
| `selection.model_sha256` | Lowercase hex SHA-256 of exact rendered fixed Rego module |
| `selection.verifier_key` | Independently approved Ed25519 public key, 32 integer octets |
| `attempt.nonce` | Locally generated 32 integer octets, matching the original request |
| `attempt.not_before`, `attempt.not_after` | Locally retained Unix validity bounds, inclusive |
| `native` | Optional Confido engine configuration `{key: <private Ed25519 JWK>, admission: <Confido admission configuration>}` |
| `certificate_table` | Integer octets of SNP certificate collateral for producer-wire adaptation; default `[]` |
| `budget_ms` | Native relative appraisal deadline, 1–120000; default 30000 |

`native` admits one immutable CoRIM/model selection and an operator-owned EAR
signing key. The adapter compares the admitted selection to independent local
pins. Format admission and discovery do not authenticate a material publisher;
the application approves provenance before configuration. Distinct selections
require distinct instances. Do not obtain expectations from a peer response.
The native configuration is unnecessary for `admit`, which authenticates an EAR
using only the local public key, original request, and retained expectations.
Private signing keys belong to trusted local operators, never peer responses.

Confido owns admission, fixed policies and appraisal. Its
[contracts](https://github.com/jandigitrust/confido/tree/bdf5f87e5b275fbe9352fb8d2b66406f969af6cc/contracts)
and [snapshot guide](https://github.com/jandigitrust/confido/blob/bdf5f87e5b275fbe9352fb8d2b66406f969af6cc/docs/protocols/snapshot-sdk.md)
define request and material formats. `/2` retains its measured-state proposition;
`/3` retains strict replay and enforcement. This adapter introduces no new policy.

## Build and install

Authoring currently qualifies Linux x86_64 with glibc. Use Python 3.11+, the
repository Rust toolchain, C tooling and the Go version declared by the pinned
Confido `go.mod`. The root `Cargo.toml` is the single Confido source pin.

```sh
python extensions/confido/package.py --debug target/confido-package
cargo run --locked -p ga4gh-cli -- extension add target/confido-package/manifest.json
cargo run --locked -p ga4gh-cli -- extension enable confido
```

The wrapper prepares a clean pinned source checkout under `target`, invokes its
native builder, and embeds the resulting module and dependency notices in the
single SDK artifact. `--confido-source PATH` accepts only a clean checkout at the
same pin. The shared SDK packager hashes the complete artifact; install/resolve
uses the existing integrity path. Metadata exposes the actual Confido revision,
native module/notices digests, ABI versions and supported contexts. The `notices`
operation returns a ZIP as `{"media_type":"application/zip","archive_base64":"..."}`.

At runtime, extraction uses a private temporary file and requires a filesystem
that permits executable mappings. If the system temp directory is `noexec`, set
`TMPDIR` to a private directory on an executable filesystem **before starting the
SDK process**, for example `TMPDIR=/path/to/private-exec-tmp python client.py`.
Only embedded bytes are loaded; this setting does not select a verifier library.
Filesystem/loader failures return `native_unavailable`, and later independent
calls may retry after the condition is corrected. Successful loads are reused.

Ordinary SDK/CLI builds do not link Confido. Ordinary workspace builds compile
the thin Rust adapter without embedding Go; use the packaging wrapper to obtain
an appraising/binding artifact. Unpackaged adapters fail explicitly when a
native operation is requested. HTTPS invocation is not advertised by this adapter.

## Invoke from Rust and Python

The [Rust example](../../examples/downstream-sdk/examples/confido-appraise.rs)
accepts registry, schema-2 configuration and request-v4 paths:

```sh
cargo run --manifest-path examples/downstream-sdk/Cargo.toml --example confido-appraise -- \
  /path/to/registry.json /path/to/configuration.json /path/to/request.json
```

The installed Python SDK uses the same opaque interface:

```python
import json
from pathlib import Path
from ga4gh_sdk import ExtensionManager

manager = ExtensionManager('/path/to/registry.json')
resolved = manager.resolve('confido', capabilities={'ga4gh.attestation.verifier': [2]})
instance = manager.create_instance(resolved, Path('/path/to/configuration.json').read_bytes())
request = Path('/path/to/request.json').read_bytes()
result = json.loads(instance.invoke('ga4gh.attestation.verifier', 'appraise', request))
# Apply application policy to authenticated claims; keep result['token'] intact.
print(result['claims']['submods']['SEVSNP']['ear.status'])
```

For result-only admission, omit `appraisal.native` at creation and invoke `admit`
with UTF-8 JSON `{ "request_base64": "<standard base64 of original body>",
"token": "<original EAR>" }`. Output has the same token/claims shape. Neither
operation turns an authenticated signed negative EAR into an invocation error
or automatically authorizes application traffic.

## Observe Service Info

Resolve `ga4gh.service-info.observer` revision 1, create an instance with the
same local configuration, and attach it with `ServiceInfo.with_observers`.
The SDK passes the raw response to `on_response`. The adapter extracts the exact
top-level JSON `evidence` value, including whitespace; duplicate keys fail.
Confido's producer-wire adapter constructs request v4 using only local selection,
nonce and certificate collateral. Peer policy/context fields are ignored.

The observer result is `{ear:{token,claims},source_sha256,request_sha256}`.
`source_sha256` identifies the exact extracted JSON; `request_sha256` identifies
the adapted native request, including every original byte submitted to appraisal.
The signed association also binds `evidence_sha256` to the exact JSON value in
that request, and the independently approved material/model identities. These
are different representations with different digests.

Missing evidence yields `missing_evidence`; collection yields `not_appraised`;
appraisal/admission failures yield `appraisal_error` with safe `error` fields.
The exact source is retained as an `application/json` artifact even on appraisal
failure. Generic host extraction/invocation/storage failures remain record errors.
Rust records retain artifact files; Python snapshots retain content, while their
temporary paths can expire on replacement. See [architecture](architecture.md).

The observer has **no per-request challenge channel**. Its configured attempt
cannot establish fresh nonce exchange with the remote producer. A positive EAR
alone does not bind evidence to the current TLS peer. Connection binding and
application admission are separate; production hardware/workload composition
remains [#377](https://github.com/ga4gh/ga4gh-sdk/issues/377).

## Errors and lifetime

Provider statuses are translated; native numeric statuses are never forwarded:

| SDK status | Stage / meaning |
| --- | --- |
| 1 | Invalid configuration/input, request association; native statuses 1–5 |
| 2 | Unsupported SDK operation or capability revision |
| 3 | Native technical failure (9–17/unknown), load failure or invalid output |
| 4 | Unsupported selection/version/native ABI (native 6–8), or missing configured operation |
| 5 | EAR signature, time, decoding or signed-association admission failure |
| 11–18 | Existing independent [connection binding statuses](session-binding.md#provider-statuses) |

Safe explicit failure payloads identify `stage` and `kind`, such as
`invocation/deadline`, `request_mapping/unrelated`, or `ear_admission/signature`.
Default SDK exceptions omit those private payloads. Signed negative appraisal
is operation success with native tier/vector and original EAR preserved. The
application's later rejection is its own decision, not a native invocation error.

Configuration and ordinary operation input are bounded at 16 MiB. `admit` allows
a 64 MiB JSON envelope to accommodate base64 expansion; decoded request and EAR
remain bounded at 16 MiB each. Native output is copied only after checking its
size and is freed exactly once on every path. Observer replies allow 64 MiB to account
for JSON string escaping under the existing host cap. Each engine owns monotonic
attempt IDs. The SDK serializes a provider instance and drains active calls
before close. Confido enforces the configured relative deadline. Host cancellation
does not terminate synchronous native work; invoking cancel on the same instance
cannot interrupt a serialized call. Native engines/binding handles close on Drop.
Both the loaded Go module and its Rust provider remain mapped for process
lifetime. Go background work and Rust thread cleanup must retain their executable
code after the SDK releases its module handles. This trades module memory for
safe runtime lifetime. Instance state is still drained and closed normally.

## Scope and checks

```sh
make confido-extension PYTHON=python
make confido-python PYTHON=python  # matching SDK wheel installed
```

These generate private synthetic fixtures from the pinned Confido test helpers,
then exercise the packaged provider through public Rust, CLI and installed Python.
Five cases cover `/1`, `/2`, `/3` and signed `/2`/`/3` negative results. Language
parity compares canonical associations and categories, not separately signed JWT
bytes. SDK tests own host/ABI/extraction boundaries; Confido retains its evidence,
cryptographic and fixed-policy regressions. TLS gate tests retain protected
request counts, wrong signatures/bindings, cancellation and no-dispatch failures.
Generic host budget/capacity/output/drain/artifact checks remain in the workspace
suite using the shared opaque C fixture.

See [qualification](qualification.md) for source/artifact identities and executed
checks. Historical old-verifier checks do not qualify this migrated adapter.
