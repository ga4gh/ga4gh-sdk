# Confido session binding

Confido supplies `prepare` and `complete` under the generic
`ga4gh.transport.connection` revision 1 capability. Its installation and enablement
activate the SDK connection gate within the selected registry scope. The SDK
knows the transport contract; Confido owns challenges, binding encodings, evidence
signatures, appraisal, failure statuses and permission to send application traffic.
The existing standalone `appraise` and Service Info observer keep their contracts.

The initial implementation uses the explicit signed fixture profile below. It
proves transport behavior without hardware. It does not appraise actual TEE
evidence. Production Attester/Verifier composition and profile support belong to
[#377](https://github.com/ga4gh/ga4gh-sdk/issues/377); the portable Verifier's
standalone supported profiles are unchanged.

## Install and configure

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
      "profile": "ga4gh-sdk-fixture-v1",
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

## Fixture profile v1

The bootstrap is a credential-free JSON POST with exactly `profile` and a fresh
32-byte CSPRNG `challenge`. The ordinary exporter label is
`EXPORTER-ga4gh-sdk-fixture-v1`. Its context is the UTF-8 compact JSON array
`[profile_id,"server",https_origin,challenge]`, with challenge encoded as byte
numbers and the origin derived locally. Exporter output is 32 bytes.

The peer independently derives the exporter on its own live TLS connection.
Its response has `profile`, `binding` (32 bytes), `approved` (boolean) and
`signature` (64 Ed25519 bytes). Binding is SHA-256 of the concatenation of profile
identifier UTF-8 bytes, challenge, exporter and authenticated leaf certificate
SHA-256, in that order. The signed bytes are compact JSON
`["ga4gh-sdk-fixture-v1",binding,approved]`.

Confido checks the selected profile, authenticates the signature using the pinned
fixture key, compares the commitment against locally supplied TLS context and
requires approval. A valid binding cannot override a rejected appraisal. The
local challenge/state never comes from the peer response. A new connection always
needs its own decision, including connections using the same certificate key.
This is an exporter-bound application exchange, not RFC 9261 or EXPat.
Cryptographic binding alone does not prove TLS keys or workload placement inside
an attested boundary; production profiles must establish that independently.

| Provider status | Session-binding meaning |
| --- | --- |
| 4 | Session binding has not been configured |
| 11 | Missing evidence / unsuccessful bootstrap HTTP status |
| 12 | Malformed fixture evidence |
| 13 | Connection commitment mismatch |
| 14 | Invalid fixture signature |
| 15 | Fixture appraisal rejected |
| 16 | Unsupported binding profile/operation |
| 17 | Invalid binding configuration |
| 18 | Technical binding failure |

These are Confido adapter statuses, preserved through `ExtensionError.status`.
The SDK owns only generic transport failures and size limits. It never interprets
Confido evidence, signing keys, measurements or the meaning of these statuses.

## Run the local checks

From the repository root with the documented Rust/Python development tools:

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
[The downstream example](../../docs/downstream.md#required-connection-binding)
includes a runnable local peer and client. All keys are generated in memory;
only public keys/certificates and a fixed fixture token enter its configuration.
