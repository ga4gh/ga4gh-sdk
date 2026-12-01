# Extension-driven connection admission

The SDK provides a generic transport hook through `ga4gh.transport.connection`
revision 1. An enabled extension prepares a bootstrap exchange and decides whether
that connection may carry the originating application request. The SDK owns TLS,
HTTP, bounds, deadlines, cancellation and the exact socket. Protocol payloads,
exporter context encoding and permission policy belong to the extension.
HTTPS encryption and certificate/name authentication do not require an extension;
the hook adds an application admission decision for the selected TLS connection.

The [Confido extension](../extensions/confido/session-binding.md) uses this hook
for session binding. No evidence model, attestation profile, signature check,
provider name or provider-specific failure category is built into the SDK.

## Integration boundary

The transport integrates through the generic connection capability and remains
independent of evidence formats and verifier implementations. Provider activation
and invocation use the SDK's existing extension registry and native `invoke` ABI.
Providers must implement the selected capability revision and its transport
contract; their verification libraries remain implementation details of the
provider.

Using the existing extension mechanism keeps registration, enablement, capability
negotiation and native-instance lifetime on one path. The connection hook has no
separate direct-verifier callback API. Applications can reuse a provider's
underlying verification library through that library's own API, as the Confido
adapter does with its portable component.

## Activation and scope

Installation stores bytes without executing them. Enabling a trusted extension
in a registry authorizes native execution. When a transport is constructed, it
selects enabled providers whose **selected artifact** advertises the connection
capability. Zero providers uses ordinary HTTP/TLS; one installs the gate; more
than one is an explicit configuration error. Unsupported revisions fail before I/O.
The host does not test for a provider name or require a separate feature flag.

`Configuration::from_path` / `from_file` and their CLI/Python callers use the
sibling `extensions.json` registry. Rust configurations created in code set
`extension_registry` explicitly; Python uses `set_extension_registry(path)`.
Figment callers using `from_provider` likewise select their registry explicitly.
No process-global registry is searched for a programmatically created configuration.
Per-service `extensions` entries supply each provider's opaque `configuration`.
A required entry fails if missing or disabled, and cannot silently turn ordinary.
Only that provider's configuration is forwarded, never service credentials.

Rebuild a client/transport after enablement or configuration changes. Existing
transports retain their selected gate. Before creating each operation's provider
instance, the manager checks current registration, enablement, digest and ABI;
disabling/removing a selected provider fails future operations of an existing
transport. It does not downgrade that transport. Running callbacks can finish.

## Call contract

The [shared protocol](../extension-protocol/src/connection.rs) defines JSON types
used through the existing C ABI v1 `invoke` function:

1. `prepare` receives the service HTTPS origin. The provider returns a `Plan`:
   ordinary exporter label/context/length, one API-relative bootstrap POST with
   opaque body and content type, opaque local state, and an optional explicit PEM
   certificate trust store. Without a PEM store the host uses system roots.
2. The host authenticates the actual TLS peer using ordinary certificate-chain
   and service-name validation. It derives the requested ordinary exporter on
   that connection; raw traffic secrets and early exporters are not exposed.
3. The host sends only the planned bootstrap request on that owned connection.
   No bearer/Basic tokens, cookies, service headers or protected body are copied.
   It passes the HTTP status and bounded raw response body to `complete`, with
   that operation's local state, exporter and authenticated leaf certificate DER.
4. Only a valid `Decision` with `allow: true` permits application dispatch.
   Denial, native failure, malformed/oversized replies, timeout or cancellation
   closes the connection. The provider's decision is never cached or applied to
   a different request or connection. The response retains socket ownership and
   the original request deadline until body completion/drop.

The native provider is trusted code in the host process. The host cannot make an
always-allow implementation enforce a domain policy. Each operation gets its own
provider instance. Native calls and system trust-store loads run outside the
executor with at most 16 active calls, including work whose request future was
dropped. Late completions cannot
reach protected dispatch; they release their owned instance when they finish.

Bootstrap bodies and local state are bounded to 64 KiB, native JSON messages to
1 MiB, printable ASCII exporter labels to 249 bytes, exporter output to 1024 bytes,
exporter context to 64 KiB and explicit PEM
to 128 KiB. Bootstrap bytes and decisions remain opaque. Provider-specific status
codes are retained in `ExtensionError.status`, reachable through the SDK error's
`downcast_ref`. Host TLS/I/O failures retain their source for explicit inspection.
Default diagnostics omit nested causes, arguments, outputs, evidence and secrets.

## Backend decision and supported features

Status: experimental initial backend. Reqwest's public connection type does not
provide ownership of a TLS socket and its exporter during an application exchange.
The gated path uses upstream rustls 0.23, tokio-rustls and Hyper's HTTP/1.1
connection API. Reqwest remains the ordinary backend and request/response facade.
A TLS fork is unnecessary. The tradeoff is one fresh connection per request.

| Feature | Gated path |
| --- | --- |
| TLS | TLS 1.3; standard certificate-chain and name authentication |
| HTTP | HTTP/1.1 negotiated through ALPN; HTTP/2 and upgrades rejected |
| Resumption, 0-RTT, pooling | Disabled; every new connection is checked independently |
| Proxies | Direct connections; system/environment proxy settings disabled |
| TLS termination | Context describes the terminator; no workload-placement claim |
| Redirects | Never followed automatically, including bootstrap redirects |
| Caller-owned reqwest clients/builders | Rejected before I/O when a gate is selected |
| SDK request builders | Direct `.send()` is blocked; use their transport’s `send_once` |

The transport captures the enclosing `Operation::run` absolute deadline, including
nested operations, without restarting its remaining duration. Absolute deadlines
include native calls, handshake, bootstrap, decision and body
I/O. Cancellation/dropped futures stop local dispatch and close the socket;
blocking native code can finish in the background without authorizing anything.
A failed gate precedes submission. After protected dispatch, lost acknowledgement
remains ambiguous: reconcile remote state before resubmitting. Read retries remain
caller-controlled; submissions are never automatically replayed.

The [Confido guide](../extensions/confido/session-binding.md) owns its fixture
profile, cryptographic checks, activation example and end-to-end regression commands.
