# Confido extension

`confido` registers one method, `appraise`, in capability
`ga4gh.attestation.verifier` revision 1. It calls the actual
[Confido Verifier](https://github.com/genxnetwork/confido/tree/3c26765400eff0294bc59a9691189ea2e50b0073/verifier),
pinned from `main` at `3c26765400eff0294bc59a9691189ea2e50b0073`.
The existing SDK loader supplies installation, capability negotiation, instances
and calls in Rust and Python. There is no separate binding package.

## Install

```sh
python3 extensions/confido/package.py target/confido-package
ga4gh-cli extension add target/confido-package/manifest.json
ga4gh-cli extension enable confido
```

Build prerequisites are the repository's Rust toolchain and Python 3. This creates
a target-specific C ABI v1 library and a manifest with its SHA-512 digest.
Loading it executes trusted native code with the host application's privileges.
The old `confido.ga4gh-sdk-extension.json` and its Rust ABI binary are incompatible;
rebuild and reinstall explicitly.

## Method contract

Pass the exact bytes of upstream's
[verification-input-v2 envelope](https://github.com/genxnetwork/confido/blob/3c26765400eff0294bc59a9691189ea2e50b0073/schemas/verification-input-v2.json).
It has `schema_version: 2`, base64-encoded report, AMD chain, VCEK, reference and
policy bytes, plus the caller's expected nonce and evaluation time. The evidence
profile is `azure-snp-vtpm-ima/1`, wire version 1. The caller selects policy, trust
anchors and reference values independently of the untrusted service response.
Instance configuration is `{}`; verification inputs are supplied per call.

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

Hosts can also use `ExtensionManager::from_configuration` to select configured
extensions, then find instances exposing this capability at their appraisal hook.
The integration test exercises that path. `required: true` enforces successful
initialisation; the host still interprets each appraisal result. The manager and
base SDK do not parse TEE reports or vTPM quotes.

## Scope and checks

This is the standalone part of [#72](https://github.com/ga4gh/ga4gh-sdk/issues/72).
The selected Verifier reports `scope: evidence_only`: its nonce/certificate/log
binding does not establish TLS session binding or relay resistance. No binding
profiles are advertised, and a `verify_bound` call fails as unsupported. A
verified appraisal cannot authorise protected traffic. Verifier integration and
[TLS session binding (#73)](https://github.com/ga4gh/ga4gh-sdk/issues/73) are parallel
work streams under [attested TLS (#71)](https://github.com/ga4gh/ga4gh-sdk/issues/71).
Automatic service-info extraction is a separate evidence-source adapter.

The Verifier evaluates enrolled SNP platform policy and vTPM/IMA evidence; its
result lists coverage and limitations. It does not establish independent
freshness, application/model/GPU coverage or automatic revocation/advisory checks.
This follows the RATS separation between appraisal and the relying party's
decision; the local result is not a signed transferable token.

Run `make confido-extension`, then `make confido-python PYTHON=python` with a
matching base SDK wheel installed. Tests install the real native provider in
temporary registries and compare Rust/Python results for signed synthetic
evidence, invalid signatures, disallowed measurements, wrong nonce, unsupported
wire version and incomplete/malformed inputs. `tests/synthetic.json` uses
synthetic ARK/ASK/VCEK and AK keys, an SNP report, a signed quote and an enrolled
IMA reference; private keys are not included. It is not a captured hardware report
or a real AMD trust anchor. These tests establish adapter behaviour, not a
production attester or live TLS guarantee.
