# Confido session binding

Confido supplies `prepare` and `complete` under the generic
`ga4gh.transport.connection` revision 1 capability. Its installation and enablement
activate the SDK connection gate within the selected registry scope. The SDK
knows the transport contract. The adapter owns configuration, challenge generation,
ABI statuses and permission to send application traffic; Confido binding C ABI 1 owns binding encodings and cryptographic verification.
The same embedded module supplies appraisal C ABI 3; see the separate
[appraisal migration](README.md#interfaces-and-migration). Binding configuration
and the generic connection gate remain compatible.

The current backend is Confido's signed fixture. It proves transport behavior
without hardware and does not appraise actual TEE
evidence. Production Attester/Verifier composition and profile support belong to
[#377](https://github.com/ga4gh/ga4gh-sdk/issues/377).

## Portable component boundary

The root Cargo workspace pins the upstream
[Confido component](https://github.com/jandigitrust/confido/blob/bdf5f87e5b275fbe9352fb8d2b66406f969af6cc/binding/binding.go).
The adapter creates a public-key-only native binding handle, passes a fresh
locally generated challenge to `prepare`, and maps the returned exporter/body/state
into the SDK's generic plan. Confido defines the protocol identifier and exporter
label; service configuration does not supply a profile, session ID or workload ID.

HTTP paths/statuses, CA configuration, outer JSON and ABI operation dispatch stay
here. A non-200 bootstrap or empty body maps to status 11. Otherwise the adapter
passes the exact local state, exporter, peer leaf and response body to Confido's
`complete` and translates its typed outcome. The host enforces TLS 1.3 before this
callback, so the adapter passes that guarantee as `TlsContext.negotiated_version`.

Verification is deterministic; repeated checks do not create a new freshness or
admission event. The SDK owns the connection attempt, moves its state into one
completion call and enforces the original deadline before protected dispatch.
Confido performs no transport I/O or implicit replay-cache management.

## Install and configure

Authoring requires Linux x86_64/glibc, C tooling, Python 3.11+, the repository
Rust toolchain, and the Go toolchain selected by the pinned Confido `go.mod`.
See [build prerequisites](README.md#build-and-install). Runtime callers need no
Go tools. Native extraction requires executable temporary storage; use the
[documented `TMPDIR` setting](README.md#build-and-install) on `noexec` systems.

Build the package and install it in the registry beside the service configuration:

```sh
python3 extensions/confido/package.py target/confido-package
ga4gh-cli extension add target/confido-package/manifest.json
ga4gh-cli extension enable confido
```

Put provider settings under a service's existing `extensions` array:

```json
{
  "name": "confido",
  "required": true,
  "capabilities": {"ga4gh.transport.connection": [1]},
  "configuration": {
    "session_binding": {
      "bootstrap_path": "attest",
      "verification_key": [0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,
                           0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0],
      "root_certificate_pem": "<explicit fixture CA certificate in PEM>"
    }
  }
}
```

Replace the placeholder public key and certificate with the fixture peer's values.
No development roots are added automatically. Absent/null PEM uses system roots;
supplying PEM replaces that store. Unknown fields and a null/malformed
`session_binding` object fail.
An enabled Confido connection hook without a selected supported `session_binding`
configuration fails before protected I/O; it never silently falls back to TLS.
`required: true` also prevents disabling/removal from silently weakening new clients.
A configuration entry supplies policy; the enabled artifact's capability activates
its hook without any SDK attestation flag. Rebuild clients after activation.

## Fixture protocol

The request, exporter parameters and signed response format are defined by the
[pinned Confido contract](https://github.com/jandigitrust/confido/blob/bdf5f87e5b275fbe9352fb8d2b66406f969af6cc/docs/protocols/session-binding.md).
The `profile` value on the wire identifies that protocol, not a peer, TLS session
or workload. It is supplied and checked by Confido. Applications do not configure
an identity value to match against it.

The bootstrap is a credential-free JSON POST carrying the profile and a fresh
32-byte challenge. The peer independently derives the ordinary exporter on its
own live TLS connection and signs its response under the locally pinned fixture
key. Confido authenticates the signature, compares the commitment with the local
TLS context and requires the signed approval. A valid binding cannot override a
signed rejection. Challenges and local state never come from the peer response.
Each new connection needs its own decision, including sessions with the same
certificate key. The portable component bounds state, evidence and peer leaf DER
individually to 64 KiB; the host may enforce stricter outer-message limits.

This is a synthetic exporter-bound exchange, not RFC 9261 or EXPat. Cryptographic
binding alone does not prove TLS keys or workload placement inside an attested
boundary; production profiles must establish that independently.

## Pre-merge fixture migration

Earlier versions of this PR required `session_binding.profile` and used an
SDK-specific fixture protocol. Remove that configuration field and update the
fixture peer to Confido's pinned default protocol. Both the former value and an
attempt to set Confido's protocol ID manually are rejected as unknown
configuration fields, before connection I/O. There is no legacy alias or silent
protocol fallback. This changes the development fixture, not an attested peer's
identity; the signing key and TLS hostname/CA remain locally selected trust inputs.

## Provider statuses

| Provider status | Session-binding meaning |
| --- | --- |
| 1 | Malformed outer configuration, including the obsolete `profile` setting |
| 4 | Session binding has not been configured |
| 11 | Missing evidence / unsuccessful bootstrap HTTP status |
| 12 | Malformed fixture evidence |
| 13 | Connection commitment mismatch |
| 14 | Invalid fixture signature |
| 15 | Fixture appraisal rejected |
| 16 | Unsupported peer protocol, operation or TLS version |
| 17 | Invalid binding configuration |
| 18 | Technical binding failure |

These are Confido adapter statuses, preserved through `ExtensionError.status`.
`UnsupportedProfile` and `UnsupportedTlsVersion` map to 16. Invalid local context,
resource limits, internal failures and unknown future categories fail closed as 18.
Local settings and peer evidence never
select a different profile automatically.
The SDK owns only generic transport failures and size limits. It never interprets
Confido evidence, signing keys, measurements or the meaning of these statuses.

## Run the local checks

From the repository root with the Rust/Python, C and pinned Confido Go
authoring tools described above:

```sh
make confido-extension
(cd python && maturin develop --locked)
make confido-python PYTHON="$PWD/.venv/bin/python"
```

The live TLS regressions use the packaged native provider through the manager's
installation, activation, admission and ABI invocation paths. They cover relay
(including A's exporter with B's fresh challenge), rejected signatures/appraisal,
missing/malformed/oversized evidence, pending callbacks, deadlines/cancellation,
concurrent callers, raw-builder bypass, custom clients and lost acknowledgements.
An exact wire vector checks the pinned component's default protocol, and a live
regression rejects obsolete profile settings before any connection I/O. The live
peer has an independent test-only transcript helper;
binding verification comes from the embedded Confido native module. Binding-only
creation requires no CoRIM, Rego model or private EAR signing key.
[The downstream example](../../docs/downstream.md#required-connection-binding)
includes a runnable local peer and client. All keys are generated in memory;
only public keys/certificates and a fixed fixture token enter its configuration.
