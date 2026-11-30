# Compose service operations

Use these Rust SDK operations to control transport, resolve data access,
discover capabilities and follow remote work. Start with the
[usage guide](usage.md) for client construction and basic calls. The
[Python guide](../python/README.md#supported-surface) lists the operations
exposed by the bindings.

## Bound transport and retries

Advanced transport callers can use `request_response` for status and headers
before parsing, then consume `reqwest::Response::chunk()` incrementally or call
`utils::transport::read_bounded` for lossless bytes. Dropping the response stops
consumption. The text helpers bound success bodies to 8 MiB and error bodies to 16 KiB while reading, including chunked bodies.
Use `request_text` with explicit `BodyLimits` for different bounds. A
`BodyLimitError` retains HTTP status even for an oversized error response.
`Transport::with_client` and `request_builder` support custom client budgets and
headers; HTTP types are re-exported as `ga4gh_sdk::reqwest`.

Configure connection, discovery, request and submission limits as described in
[Timeouts](usage.md#timeouts).

For a multi-attempt operation, `RequestOptions` holds one absolute deadline, a local cancellation
token, body bounds and an explicit replay classification. Retries are opt-in,
capped at 32 attempts, and use exponential backoff with jitter; 429/503 honor
delta/date `Retry-After` within that same deadline. Mark only protocol-defined
reads as `ReadOnly` (including appropriate lookup POSTs). A non-replayable
operation gets one attempt and reports lost-response ambiguity for reconciliation.
`send_once` also covers multipart headers/body and permits an explicit larger
upload budget. Dropping a future or canceling its token stops local I/O.
If cancellation or an expired deadline prevents the send future from being
polled, submission returns an inspectable `OperationError` and makes no attempt.
Once the send future is polled, interruption remains an
`AmbiguousSubmissionError`: the server may have accepted the request, so reconcile
remote state before resubmitting. Local interruption never cancels a remote job.

## Resolve DRS data access

DRS `get_object_once` and `get_access_url_once` return `Resolution::Ready` or
`Pending` with a credential-free resume reference. The immediate convenience
methods return a downcastable `PendingResolution` error on 202. Opt-in
`resolve_object`/`resolve_access_url` honor integral-second `Retry-After`, one
absolute `Operation` budget, cancellation and an attempt bound; failures retain
the reference and last pending state. Zero delay becomes one second; missing,
malformed, overflow or greater-than-one-hour delays are protocol errors.
Authentication and malformed 200 responses remain errors, without pending retries.

`clients::drs::uri::DrsResolver` accepts hostname-based `drs://host/encoded-id`
references, decodes IDs once, and returns an explicit access plan (URL and
object-store headers). Configure an authority-to-`Transport` mapping for gateways
and per-service credentials; unmapped authorities get a fresh anonymous HTTPS
transport. Protocol/region preferences and an explicit method index control
selection. Direct URLs and access-ID negotiation share deferred resolution;
pending, unsupported/unavailable methods and local interruption stay distinct.
The host is a name or an IPv4 address, without a port. IPv6 literals and
compact identifier forms are explicitly unsupported in this MVP. It never
downloads object bytes or copies DRS credentials into an object-store request.

DRS `get_bulk_objects` and `get_bulk_access_urls` accept optional Passports and
one service/credential context per call. `BulkPolicy` bounds chunk size,
concurrency, total HTTP attempts and 413 split depth; an advertised
`maxBulkRequestLength` can lower the caller-selected chunk size. Missing metadata
stays unknown. Replies are correlated by object/access identity rather than
position, with successful siblings, grouped failures, duplicate/omitted identity
diagnostics and pending outcomes retained. Duplicate inputs collapse. The MVP
requires one access ID per object per call, so object-only grouped errors never
receive fabricated per-access attribution. A 202 retains pending keys and delay;
resume through the same bulk API with caller-supplied credentials/Passports.
There is no singular or anonymous fallback. Compatibility is verified against
protocol fixtures, without a claim of broad real-service interoperability.

See [DRS bulk compatibility](api_compatibility.md#drs-bulk-responses) for
supported response dialects and deployment-specific limits.

## Discover capabilities and validate submissions

`TES::discover` and `WES::discover` return a `Discovered<T>` wrapper with a
cached `CapabilitySnapshot`. One service-info request supplies both the client
and the snapshot; typed/raw accessors make no requests and `refresh()` is
explicit; it replaces the client's discovered service and the snapshot
together. `client()` and `capabilities()` read the two parts, `into_parts()`
splits the wrapper, and `Deref` still reaches the client's methods. Raw
extensions are preserved. Preflight diagnostics distinguish
supported, unsupported and unknown/stale metadata. `create_validated` and
`run_validated` accept an explicit strict flag; ordinary submission stays
advisory. TES backend keys are case insensitive and storage is nonexhaustive.

## Wait for remote work

`Task::wait` and `Run::wait` accept `WaitOptions` with an operation budget, local
cancellation and polling/retry settings. The result distinguishes successful
completion, executor/system failures, preemption, cancellation, polling failure
and observation interruption, retaining the last state and a credential-free
`RemoteHandle`. Rebuild observation with caller-supplied configuration. Dropping
or canceling observation never cancels remote work; `cancel_and_wait` is an
explicit separate action. Optional failure logs are fetched once.

## Page through tasks and runs

TES/WES `pages` return a lazy `Pager` with `next_page` and `next_item` methods.
It preserves filters/view and opaque tokens, continues past empty intermediate
pages, detects token cycles, and bounds requests/items. Memory holds one page
plus fixed-size token digests bounded by `max_requests` (default 1000). Checkpoints bind
service, API root and query; a failed request retains the valid continuation.
At a partially consumed or truncated page, a checkpoint replays that page.
Mutable listings provide neither snapshot isolation nor exactly-once processing;
callers reconcile replays. Credentials are supplied separately when resuming.

## Stream workflow attachments

`WES::run_workflow_streaming` accepts `StreamingAttachment` sources as bytes,
files or owned async readers, with optional known lengths. Multipart content
follows backpressure and shares the normal transport header policy. Paths are
validated before I/O, nested relative filenames stay intact, and one absolute
operation budget covers preparation, upload and response. A consumed source
is never replayed; cancellation or a lost response after transmission reports
that submission may have been accepted. The existing bytes API remains usable.

## Prepare and submit a TRS workflow bundle

`clients::bundle::PreparedBundle::prepare` stages a CWL workflow and its declared
TRS descriptors without submitting it. It validates paths/collisions and the
static `run`, `$import` and `$include` dependency graph, verifies advertised
SHA-256 digests, and computes local digests over original staged bytes. Version
metadata (`is_production`, `meta_version`) and retrieved digests are preserved;
an explicit TRS version is not assumed immutable. Unsupported checksums fail by
default; explicit opt-in records them as unverified. The small MVP supports a
primary Workflow in CWL v1.0/v1.1/v1.2; packed/fragment, external and dynamic
dependencies are rejected before submission.

Preparation exposes a reviewable request plan and a credential-free provenance
manifest. Wrapper URLs require an explicit `DescriptorFetcher`; the provided
anonymous allowlist accepts only bare HTTP(S) origins, never reuses registry
credentials, and never follows redirects.
`submit` is a separate explicit call and uploads the same immutable staged bytes
that were hashed, returning a run plus manifest/execution linkage. Workflow
parameters, bearer tokens and signed descriptor URLs are excluded from provenance.
See the [named Toil integration check](../tests/README.md) for an actual CWL execution.

## Encode query parameters

Query parameters are a JSON object. `Transport`, `Pager` and the Python
bindings encode them with one policy, documented in `utils::query`: a string,
number or boolean gives one parameter, `null` leaves the parameter out, and a
list of strings, numbers and booleans repeats it once per item, in order
(`tag_key=a&tag_key=b`; an empty list sends nothing). Keys are sorted. Keys and
values are form encoded, so a space becomes `+`. Objects, nested lists and
`null` inside a list are rejected before a request is sent, because TES pairs
`tag_key` and `tag_value` items by position.
