# SDK Confido migration qualification

This record covers the SDK provider migration in SDK #390. Native invocation is
qualified on Linux x86_64/glibc; no HTTPS route is advertised. The artifact embeds
Confido appraisal C ABI 3 and binding C ABI 1. The generic SDK extension ABI remains
1. Tests use signed synthetic evidence, not a deployed TEE.

## Sources and identities

- SDK base: `d7e8118a8bdea27f0bc0931aabaebbf2cfcca111`.
- Confido source: `bdf5f87e5b275fbe9352fb8d2b66406f969af6cc` (merged binding restoration #27).
- Veraison base: `9648cd9649df6283ad7eba3fbde11960620d2aac`.
- Embedded Veraison source: `812257e647523a779f1263a288f9da05faaf0bd9c5acd5700c44ee7016b18222`.

Artifact and private generated-configuration digests are recorded below after
the final local execution. Configuration bodies include synthetic signing keys
and are deliberately excluded from the repository. Their hashes identify this
run; they are not production trust inputs or claims of reproducible signatures.

## Verification boundary

`make confido-extension` builds one pinned native module, packages it through the
normal SDK packager, generates private fixtures using pinned Confido test helpers,
and installs/loads the artifact through public Rust APIs. `make confido-python`
uses a built/installed SDK wheel and the same fixture corpus and artifact.

The five owning fixtures cover snapshot `/1`, measured `/2`, strict `/3`, and
cryptographically valid signed negative `/2` and `/3`. The Rust/Python comparison
checks canonical request/evidence/material/model associations and native categories.
JWT bytes from independently signed calls are not compared. Standalone appraisal
preserves the original trailing newline; observer tests retain exact producer-wire
source separately from the adapted request and signed identities.

Wrong signature/key, local nonce/context/hash association, self-consistent but
unrelated request/selection, and validity bounds are rejection paths. Other checks
cover native load/ABI failures, deadline propagation and unique IDs, output freeing
on success/error/unwind, distinct concurrent selections, observer artifacts,
installed CLI/Python connection binding and forbidden protected dispatch.

Generic SDK host fixtures retain serialization, native close/drain, capacity,
size/output bounds, cancellation, observer ordering and artifact lifetime tests.
Native relative deadlines bound synchronous appraisal. Host cancellation does not
terminate active native execution; cancellation on the same serialized provider
instance cannot interrupt it.

Both native and Rust provider mappings are retained for process lifetime: a
pre-PR concurrent test exposed a Rust thread-cleanup callback after provider
unload. The adapter now pins its own loader reference before native setup;
engines, instances and buffers retain close/free semantics. The existing
concurrent-thread test covers the original failing teardown.

The original signed binding protocol is independent of EAR appraisal, and remains
delegated to Confido. The local qualification sets `TMPDIR` on the spacious
workspace volume: each isolated installation can retain its module mappings
until process exit. The initial system temporary volume ran out of space during
the multi-registry TLS suite; that failed attempt is not passing evidence.

## Reused evidence and unperformed work

Confido's existing [integration qualification](https://github.com/jandigitrust/confido/blob/bdf5f87e5b275fbe9352fb8d2b66406f969af6cc/docs/qualification/review-integration.md)
and [binding restoration PR](https://github.com/jandigitrust/confido/pull/27)
retain their own source identities, exhaustive appraisal/fixed-policy/crypto tests,
native lifecycle checks and review dispositions. Those historical runs are reused
as owner evidence; they are not described as newly executed SDK checks.

This qualification does not establish deployed hardware provenance, a fresh remote
observer challenge, production workload TLS composition (SDK #377), protected AK,
revocation/currentness, GPU/application completeness, arbitrary Rego or material
provisioning, browser deployment, other native platforms, or an SDK HTTPS backend.
Portable result-only EAR admission does not grant application permission.

## Reconciliation of the eleven historical points

The [linked assessment on Confido #21](https://github.com/jandigitrust/confido/pull/21#issuecomment-7336610628)
compared the old #19 compatibility request with the accepted Veraison migration.
The [accepted decision](https://github.com/jandigitrust/confido/blob/bdf5f87e5b275fbe9352fb8d2b66406f969af6cc/docs/architecture.md#migration-decision-accepted)
supersedes retired compatibility requirements. The table records disposition,
not a claim that legacy contracts were restored.

| Point | Disposition and evidence / owner |
| --- | --- |
| 1: historical invocation/policy/config/results | Superseded by the accepted decision. SDK verifier revision 2, schema 2, request 4 and native EAR are documented in [migration](README.md#interfaces-and-migration); historical formats fail explicitly. |
| 2: VTS with a Rust appraisal bridge | Rust appraisal bridge superseded. Confido owns the sole Veraison appraiser through C ABI 3; Rust only adapts bytes and admits EARs. Five packaged SDK fixtures call the actual engine. |
| 3: caller policy/material and isolation | Arbitrary per-request policy/material superseded by immutable admission. Caller pins are independent and checked; `appraise.rs` covers unsupported selections and concurrent measured/strict-negative instances. Provenance approval remains application/operator responsibility. |
| 4: legacy payload in EAR | Superseded. Original signed native EAR is retained unchanged alongside authenticated claims; no legacy carrier is manufactured. |
| 5: explicit hosted backend and local portable appraisal | Portable evidence appraisal superseded. This SDK advertises one embedded native route; result-only admission needs no private signing configuration. Remote SDK backend is unimplemented and unadvertised. |
| 6: compatibility baseline and pins | Legacy compatibility promise superseded. Root Cargo requirement pins Confido; native packaging checks that same revision; actual source/artifact/configuration identities are recorded here. |
| 7: VTS/Rust path in old formats | Old formats superseded. Public Rust and installed Python exercise C ABI 3, VTS and authenticated original EAR through verifier revision 2. |
| 8: comparison with retired verifier | Equivalence requirement superseded. New qualification compares native canonical categories, exact request/evidence and approved material/model identities for `/1`, `/2`, `/3`; the old engine is not retained as a fallback. Confido owns exhaustive policy regressions. |
| 9: lookup/finalization/errors/distinct policies | Confido retains VTS lookup/finalization tests. SDK fixtures call the actual pipeline, preserve signed negative versus invocation/admission failures, and isolate concurrent immutable selections. |
| 10: portable API/bindings without Veraison appraisal | Local evidence API superseded. Portable EAR admission remains available; SDK native composition is packaged and exercised in public Rust/installed Python. Existing generic host and binding gate contracts remain. |
| 11: concrete GA4GH caller path | Implemented by SDK #390: [provider reference and runnable migration](README.md), downstream Rust example, installed Python and Service Info extraction/records tests, embedded native artifact and CI. |

Follow-up owner: SDK #377 owns production transport/workload composition; Confido
owns future protected-AK/workload profiles and broader evidence guarantees. These
are separate from delivering the versioned SDK migration.
