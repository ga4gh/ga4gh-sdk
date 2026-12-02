# SDK Confido migration qualification

This record covers the SDK provider migration in SDK #390. Native invocation is
qualified on Linux x86_64/glibc; no HTTPS route is advertised. The artifact embeds
Confido appraisal C ABI 3 and binding C ABI 1. The generic SDK extension ABI remains
1. Tests use signed synthetic evidence, not a deployed TEE.

## Sources and identities

- SDK implementation: `ce80d97b6a349899bc3008f20abe5d9ba1d9677f`.
- SDK base: `d7e8118a8bdea27f0bc0931aabaebbf2cfcca111`.
- Confido source: `bdf5f87e5b275fbe9352fb8d2b66406f969af6cc` (merged binding restoration #27).
- Veraison base: `9648cd9649df6283ad7eba3fbde11960620d2aac`.
- Embedded Veraison source: `812257e647523a779f1263a288f9da05faaf0bd9c5acd5700c44ee7016b18222`.

Executed locally on 2026-12-02 with Rust 1.100.0, Go 1.26.11, CPython 3.13.12
and glibc 2.35. Python tests use the installed `cp311-abi3` SDK wheel.

| Artifact | Identity |
| --- | --- |
| Packaged SDK provider SHA-512 | `4b88d89e8953d9588fba44ce688083d3deeb605565f364b3d7f8789d62b84970bd0142087c3482f5171761a28f184766732ef254f05f129e7cb3c0b6d57993fe` |
| Embedded Confido library SHA-256 | `1941bb1b2a3732ddd85fa2b0074d980ecffb4623b78af433b7eeae484c22c212` |
| Embedded notices archive SHA-256 | `23f09bfb7ca406f1e2a4d7ea30b7bb69af96fae01af9a89c4b395c25e19fbd71` |
| Installed SDK wheel SHA-256 | `b42bfe87bc17166a95320588547df17aad97f9c0d48d5f9465c725c4fcaf9165` |

Private generated configuration bodies contain synthetic signing keys and are
excluded from Git. Hashes identify this run; they are not production trust inputs
or reproducible-signature claims.

| Fixture | Configuration SHA-256 | Original request SHA-256 |
| --- | --- | --- |
| enrolled | `780ea295e7a7ab119c24455b4a25bafd0aef3d76df1808c80ee39f040ecc6582` | `9479201ae722413b6c88e1b054804c1ef2c74498ee65158b9fdf0cdda01e8290` |
| measured | `4a5208841ec62ca5a9916ef4793c14f38b36d7efe81e8b202293d19dcc7498fd` | `4fd8a8a66ef65d0ca074b47bed4478c1afee47fdec5f3dca66efb66a338ed8e2` |
| strict | `f6601c3e0715cc3cf1d3a1744b21667bb76aea3dbd890bb35ad33ad87099dc17` | `569c5b1980f92ea3bd30ca490ae32c37ad76111139901adab187dd2cff4873f8` |
| measured-negative | `95a35f663185e7242b3fb6741f6a3ae06af5e02f73712b1e32fc520d4db2e9b3` | `354aa58d9256c6389cbfddd4b13fb519a2b94b9403eb0ab31ff163da2069ef38` |
| strict-negative | `cafeee68c6fef021b608216b08e6f72e1ddf9252bf538256a50e53ec225bc234` | `922acec636bc927375777b2ce54f85c7477abea9be58124f4c9110709297c8e8` |

## Newly executed checks

All passed on the implementation above, with generated artifacts kept outside Git:

- `make check`: formatting, workspace Clippy/build, 880 Rust unit/integration/doc tests.
- `make dependency-check`: policy, native lock freshness and 12 tooling tests.
- `make downstream`: standalone consumer Clippy/build and 15 tests; the actual
  `confido-appraise` example returned `affirming` through the installed provider.
- `make confido-extension`: 6 adapter unit tests (including load/ABI, buffers,
  deadline/unique IDs), 3 packaged appraisal tests, 4 Service Info tests,
  CLI admission and all 22 live TLS gate tests. The installed-Python entry point
  is intentionally run by the next target.
- `make confido-python`: 3 installed Python appraisal/observer/parity tests and
  the installed Python required-binding entry point, including signed denial,
  replay and invalid signature categories.
- Default installed Python SDK suite: 710 passed, 2 opt-in skips, 3 subtests.

The first appraisal run exposed a thread-cleanup crash; the resident-provider fix
is included above and the same scenario passes. The initial TLS helper also
omitted connection capability negotiation; it now requests revision 1 explicitly.
The system-temp exhaustion attempt is recorded below and excluded from passes.

## Sourcery follow-up qualification

SDK code: `910384b383080c866fa9964efa2e119744f60987` (2026-12-02).
The original record above identifies the first candidate; the following artifacts
and freshly generated private fixtures identify the reviewed fixes.

`admit` now accepts a 64 MiB outer JSON envelope, while configuration, ordinary
operation input, decoded request and EAR retain their 16 MiB bounds. Public Rust
and installed Python pass an authenticated affirmative request padded with JSON
whitespace to exactly 16 MiB through appraisal and base64 admission. Rust also
rejects a larger request and a larger token. This is a limit regression, not a
claim about typical evidence size.

Native initialization caches successes and serializes loading; a transient error
can be retried on a later caller operation. The provider's own mapping is retained
once, even if initial native loading fails. A unit test covers failure/recovery
and reuse. Runtime executable-temp/TMPDIR requirements and binding Go authoring
prerequisites are now explicit. Fixed authoring subprocess calls were audited:
current interpreter, clean pinned owner scripts, literal argv, `shell=False`,
constant `-c` code and a separate output-path argument; scoped audit annotations
do not apply to runtime or untrusted peer input.

Historical verifier revision 1 remains intentionally rejected, as the accepted
migration requires. The cancellation architecture decision explains why SDK ABI 1
cannot invoke out-of-band cancellation during its serialized synchronous call;
native relative deadlines and host close/drain remain the supported mechanism.
These two Sourcery comments were answered and resolved with the contract rationale.

Newly rerun: `make check` (881 passed), `make confido-extension` (7 unit,
4 appraisal, 4 observer, CLI entry point and all 22 TLS tests), `make confido-python`
(3 Python tests including the size boundary, plus installed binding entry point),
all-target extension Clippy, packaging tests, and the final focused oversized
request/token regression. All passed. The first CI candidate also passed all CI
jobs apart from the review findings addressed here; current-head CI/review remains
in the PR checks and threads rather than being inferred from that historical run.

The two remaining scanner findings were traced to the taint rule's
`focus-metavariable: $CMD`: its suppression belongs on the argv-list span,
separately from the call-span audit annotation. Local Opengrep 2.1.0 with the
official two subprocess rules reproduces two findings in the previous file and
zero in the corrected file, with no scan errors. Only the audited annotation
locations changed; all four packaging unit tests passed again.

| Artifact | Identity |
| --- | --- |
| SDK provider SHA-512 | `b5f351c093d9e7c2094687faf5c61ea5d2359f3b4a0f0d292235c51804756b77df20ca40bde96516f9de900b5c8f429dfefa0213f24fdfb2c67f3d0c5cab1937` |
| Confido library SHA-256 | `1941bb1b2a3732ddd85fa2b0074d980ecffb4623b78af433b7eeae484c22c212` |
| Notices SHA-256 | `23f09bfb7ca406f1e2a4d7ea30b7bb69af96fae01af9a89c4b395c25e19fbd71` |

| Fixture | Configuration SHA-256 | Original request SHA-256 |
| --- | --- | --- |
| enrolled | `177e73f694bd3b9ef289394b19cbeda2c4fd8e55b3ba6b0fce1b2eb5f9fd5bf2` | `a799858c8dddb707a47e7b7058d840393c450c72cdb5f00292fe49ace6c5454a` |
| measured | `8ad692b71a5e9ef1f5a2c37cad58f3de989db6c708ae645604c2a3c5add4124d` | `125f151c5dc259a882718ae60f75b063f6a579c7a34b86a46fee6a7a0791d334` |
| strict | `544bf6ac48b34ba70066e6e99b00bcdf9c7b176f25688de062879c612800f6e3` | `b51ceb13747155d9176974a6c450fd5230cfc926b60de9245135be25dce1e371` |
| measured-negative | `d69eff775a76691e3ec0349fc0ee3fa8e529e0e1032ec903dbd43569bed6fe36` | `592ea5c28d743d793f1a067928bcea07b5cb947bf7d6031635cde9e0db3be925` |
| strict-negative | `36e2781549e9050571e7cfda120a776740e943ca944af2a0218b354e54bacf5f` | `bbdf9eceec4dff2e2a44865936031143231313f3aaa9d9267c35415932232901` |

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
