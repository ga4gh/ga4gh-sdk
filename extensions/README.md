# SDK extensions

This directory contains maintained extension providers and their optional
bindings. An extension adds capabilities to the SDK or CLI and can be installed
independently of the application. Each provider's README describes its supported
operations, configuration, packaging and requirements.

## Available providers

| Provider | Capabilities | Entry point |
| --- | --- | --- |
| Workflow | CLI commands through `ga4gh.cli.commands` revision 1; in-memory workflow operations through `ga4gh.workflow` revision 1 | [Workflow guide](workflow/README.md) |
| Confido | Standalone appraisal through `ga4gh.attestation.verifier` revision 2; raw Service Info observation through `ga4gh.service-info.observer` revision 1; signed-fixture connection admission through `ga4gh.transport.connection` revision 1 | [Confido guide](confido/README.md) |

The built-in `wes` commands operate the standard WES API. The workflow extension
adds pinned I/O-profile validation, invocation fingerprints, result verification
and policy-based comparison. Only its `submit` command contacts WES, through the
host's WES client; execution belongs to the WES service and its workflow engine.

## Providers, capabilities and bindings

- A **provider** is the native library and installation manifest. It implements
  versioned capabilities through the SDK's C ABI.
- A **capability** defines operations and their request/reply contract. A
  provider can expose CLI commands, a programmatic API, or both.
- A **binding** offers a language-specific API over a capability. Installing
  or importing a binding does not install or enable its native provider.

The Extension Manager owns installation, compatibility checks, module loading
and instances. Callers and adapters interpret capability results. For example,
the workflow provider prepares a submission action; the host keeps its WES
client, credentials and HTTP policy and performs the submission.

Rust callers can also link `ga4gh_sdk::workflow` directly with the
`workflow-contracts` feature. This build-time library option is separate from
using an installed native provider through the workflow bindings.

## Install and use

Follow the selected provider's packaging guide to obtain a manifest and library
for your target. The common CLI installation steps are:

```sh
ga4gh-cli extension add /path/to/package/manifest.json
ga4gh-cli extension enable PROVIDER_NAME
ga4gh-cli extension list
```

Replace `PROVIDER_NAME` with the manifest's extension name. For workflow it is
`ga4gh-workflow-extension`. Enabling permits native execution; the manager does
not sandbox providers. Extension management and CLI help do not load the native
library. Programmatic callers explicitly resolve and create instances through
the manager, or use the provider's typed bindings.

Installed artifacts live in the manager's installation store, separately from
this source directory. See [Managing native extensions](../docs/extensions.md)
for installation, lifecycle and compatibility rules, and the
[C ABI header](../extension-abi/include/ga4gh_extension.h) for provider ownership
and threading requirements.
