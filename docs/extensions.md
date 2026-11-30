# Experimental native extensions

The Extension Manager installs artifacts, resolves compatible releases, loads
native modules, and provides independent instances and invocation handles.
This implements the v1 contract for
[#64](https://github.com/ga4gh/ga4gh-sdk/issues/64). The
[design record](extension-manager-v1.md) records the scope and concurrency rules.
Downstream crate composition remains described in [downstream.md](downstream.md).

Native loading is explicit and requires trusted code. The manager does not
sandbox a plugin. Library initializers can run before exported API validation.

## Manifest and installations

A v1 manifest describes one artifact:

```json
{
  "manifest_version": 1,
  "name": "example",
  "version": "1.0.0",
  "target": "aarch64-apple-darwin",
  "abi_version": 1,
  "digest": "<128 lowercase SHA-512 hexadecimal characters>",
  "capabilities": {"example": [1, 2]},
  "path": "./libexample.dylib"
}
```

Replace `target` with the plugin build's full Rust target triple, including the
platform ABI. Rust callers can read `extension::HOST_TARGET`; Python callers use
`ExtensionManager.host_target()`. Replace `digest` with the SHA-512 digest of the
library bytes. Release versions use SemVer. Capability interface revisions are
independent positive integers. Names contain ASCII letters, digits, `-`, `_`,
and `.`; empty names, `.`, `..`, trailing dots, and Windows device names
such as `CON`, `NUL`, and `COM1` (including names with extensions) are rejected.
Targets contain only ASCII letters, digits, `-`, `_`, and `.`.

`path` accepts a local file relative to the manifest, an absolute local file, or
an HTTP(S) URL without userinfo or a fragment. Local files are copied into managed
storage; applications and Python packages need no download. Both source paths
verify the bytes before publication. Installation never executes the library.
Manifests are trusted installation instructions: the caller must approve their
source paths and network destinations before installation. Private repositories
are supported; the manager does not apply a public-network allowlist. HTTP
redirects are rejected, so manifests must name the final artifact URL. HTTP(S)
schemes are case insensitive. After download, persisted metadata replaces the
source with the managed library filename, discarding URL query tokens and source
paths. Debug output omits the source even before installation.

Each artifact is limited to 512 MiB (`MAX_ARTIFACT_BYTES`), for local files,
HTTP responses (including streamed bodies), and installed libraries at load time.
Oversized artifacts return `ArtifactTooLarge`; hashing uses bounded chunks.

Artifacts are published at
`<installation-root>/<name>/<digest>/library.<platform suffix>`. Published files
are never overwritten by manager operations. The installation directory must be
trusted: applications must not let untrusted writers replace its files or parent
paths. Checksums identify bytes; they do not authenticate a publisher.

Publishing an artifact uses the shared `JsonStore` lock mechanism for that
artifact. Registration and selection use one atomic registry update. Copying,
network I/O, and hashing do not hold the registry lock. Mutations reload the latest
registry, so stale managers preserve unrelated changes. `get_extensions()` is a
metadata snapshot; `refresh()` reloads it. `resolve()` and instance admission
always read current metadata. Rust hosts can use `resolve_selected_from_snapshot()`
to interpret metadata and resolve the selection from the same snapshot instead.
This does not change the admission check.

Registries start at version 1. Installing an artifact with capability metadata
upgrades the registry to version 2. Older managers reject that version rather
than silently discarding metadata when they update an unrelated extension.

A first installation starts disabled. Installing another artifact selects it
and preserves enablement. It keeps earlier artifacts registered. If persistence
fails after replacement, `JsonStoreIoError::replacement_completed()` remains
inspectable through the error source. Inspect the registry before retrying;
unregistered published artifacts may remain after an earlier failure.

## CLI management

```sh
ga4gh-cli extension add /path/to/manifest.json
ga4gh-cli extension enable example
ga4gh-cli extension list
ga4gh-cli extension select example <installed-sha512-digest>
ga4gh-cli extension disable example
ga4gh-cli extension remove example
```

`list` shows each registered artifact with its version, target, digest, and
selection status.

The default registry is `~/.ga4gh-cli/extensions.json`; installations are below
`~/.ga4gh-cli/extensions/`. A downstream `CliContext` uses its own configuration
directory. Profiles share installations. Management commands require no service
configuration and never load plugin code, including when enabling or selecting.

`disable` blocks new instance admissions. `remove` unregisters the extension.
**Removal retains artifact files and does not reclaim disk space.** Existing
instances and invocation handles continue working in both cases. Physical
cleanup is a separate, future mechanism because other processes may use files.

## CLI command providers

Enabling a trusted provider grants the CLI permission to execute its native
code when a user invokes one of its commands. Root help, command help and
management use installed metadata, not the library. The host reads command
definitions and resolves their providers from one registry snapshot. Selection
changes after parsing do not redirect an invocation; disablement, removal or
replacement of the parsed installation before instance creation prevents it.
There is no fallback to a different artifact.

`ga4gh.cli.commands` revision 1 declares groups in both the installation
manifest and exported descriptor. For a minimal `words echo <word>`:

```json
{
  "capabilities": {"ga4gh.cli.commands": [1]},
  "capability_metadata": {"ga4gh.cli.commands": {"1": [{
    "name": "words", "about": "Word tools", "commands": [{
      "name": "echo", "arguments": [{"name": "word", "required": true}]
    }]
  }]}}
}
```

The manager persists `capability_metadata` per artifact and advertised revision,
and compares it with the binary descriptor on load. The CLI interprets it.
Metadata is public: do not include tokens, private file paths or other secrets.
Group, command and argument names start with a lowercase ASCII letter and
contain up to 64 lowercase letters, digits or hyphens. Groups have 1–64 commands,
each with at most 64 string arguments. Positionals are required, in array order;
`long: true` defines `--name`, `repeat: true` collects occurrences, `requires`
names a companion argument, and `help` is display text. A group cannot shadow a
built-in, downstream command/alias or another enabled provider. Disable one of
the conflicting providers using `extension disable` to recover. Built-in and
downstream commands and their help remain available if discovery fails.

**Invocation.** A fresh instance receives `{}` as its config. Within the v1 C ABI,
the capability name, negotiated revision **1**, and operation identify each UTF-8
JSON message (64 MiB maximum per request or reply). `execute` receives, for example,
`{"group":"words","command":"echo","profile":null,"arguments":{"word":["hello"]}}`.
The profile is the explicit selection or profile variable; `null` means use the
host's default. Missing arguments are absent. Return ABI success and
`{"complete":{"stdout":"hello\n","stderr":"","exit_status":0}}` for a command
result, including expected validation failures with a nonzero exit status. The
host escapes text (retaining a final newline), validates and escapes JSON stdout
when `json_stdout` is true, and writes to caller-owned streams. A nonzero ABI
status is an internal plugin failure: its private bytes are not user diagnostics.

**WES action.** Only a command declaring `wes_submit: true` may instead return
`{"wes_submit":{"request": <WES RunRequest>, "attachments": [{"filename":"main.cwl",
"base64":"..."}]}}`. Attachment data is standard padded Base64, not paths. The
host submits those bytes once with its WES client. It calls `wes_outcome` on the
same instance with either `{"submitted":{"run_id":"..."}}` or
`{"failed":{"message":"..."}}`. This operation must return the bare output object,
never another action. An ambiguous response or failed completion does not replay
the POST. If WES accepted the run but the provider returned an unusable result
or a nonzero exit status, the host reports the run ID so the caller can inspect
it instead of resubmitting. A provider cannot turn a host submission error into
success; it receives a generic failure notification, not private error details.
The workflow provider validates inputs and descriptor bytes before this
handoff and keeps the prepared invocation in the instance until completion.

Maintained provider sources live in `extensions/`. See the [workflow extension
guide](../extensions/workflow/README.md) for installation and commands and the
[downstream guide](downstream.md#native-extensions-at-runtime) for composition.

## Rust loading and invocation

```rust
use ga4gh_sdk::utils::extension::Capabilities;
use ga4gh_sdk::utils::extension_manager::ExtensionManager;

fn example() -> Result<(), Box<dyn std::error::Error>> {
let manager = ExtensionManager::with_paths("state/extensions.json", "native-artifacts")?;
let required: Capabilities = [("example".to_owned(), vec![1, 2])].into();
let resolved = manager.resolve("example", None, None, &required)?;
// SAFETY: the caller trusts this artifact to meet the complete C ABI v1 contract.
let instance = unsafe { manager.create_instance(&resolved, br#"{"client":"one"}"#)? };
let method = instance.method("example", "operation")?;
let result: Vec<u8> = method.call(b"adapter-defined input")?;
let _ = result;
Ok(())
}
```

With no version or digest requirement, resolution uses the explicitly selected
artifact. A release requirement such as `Some("^1.2")` chooses the highest
compatible installed release. A digest pins exact bytes. Matching releases with
the same precedence and different digests require a pin or return
`AmbiguousArtifact`. Each required capability negotiates its highest common
interface revision. If no candidate is compatible, the error precedence is
`MissingCapability`, `TargetMismatch`, `UnsupportedAbi`, then
`NoMatchingArtifact`: the closest usable candidate determines the classification,
independent of installation order. Resolution never loads code.

`ResolvedExtension` freezes the version, target, digest, ABI, artifact location,
and negotiated interfaces. Creation uses exactly that result. Selecting another
artifact cannot retarget it. An old resolution remains usable while that exact
artifact is registered and enabled, subject to the process constraint below.
There is no fallback to another release after load or initialization failure.

Every `load` or `create_instance` checks the current registry under its short
writer lock and records admission. The lock is released before native execution.
A creation already admitted can finish after disable/removal; later admissions
fail, even through stale manager objects. A loaded module cannot create new
instances without manager admission.

One exact artifact per extension is allowed in a process, shared across managers
and registries. Loading another version or digest returns `RestartRequired` with
current and requested identities. Installing/selecting another version remains
allowed, and a new process can load it. The pin survives dropping every runtime
handle. It also survives failed API validation after the OS loaded the library,
because native initializers may have executed. First loading during application
runtime and reloading the same artifact are supported.

`manager.load(&resolved)` loads a module without creating an instance. Instances
retain their module; method handles retain their instance. Dropping the manager
therefore cannot invalidate a call. Each instance serializes invocation and
buffer release. Different instances, their creation, and destruction may overlap.
A single instance may be created, invoked, and destroyed on different OS threads.
Plugins requiring thread affinity do not meet v1.

## Shared application configuration

Read configuration with the existing Figment-backed `Configuration` APIs. A
service's `extensions` array stays in `Configuration::extra`:

```json
{
  "TES": {
    "base_path": "https://tes.example.org/ga4gh/tes/v1",
    "extensions": [{
      "name": "example",
      "required": true,
      "version": "^1",
      "capabilities": {"example": [1, 2]},
      "configuration": {"client": "one"}
    }]
  }
}
```

`unsafe { manager.from_configuration(&configuration) }` returns independent
instances. Only each entry's JSON `configuration` is passed to its creator;
service credentials are not forwarded. Omitted `configuration` defaults to an
empty JSON object; an explicit `null` stays `null`. Missing or disabled optional
entries are skipped, including when disabled or removed between resolution and
instance admission. A present enabled entry with incompatible requirements or failed
initialization returns an error. `required` enforces availability and loading,
including required capabilities; it adds no attestation or appraisal policy.

## Python

```python
import json
from ga4gh_sdk import ExtensionManager

manager = ExtensionManager("state/extensions.json", "native-artifacts")
# Install/enable first, or use a registry prepared by the application.
resolved = manager.resolve("example", capabilities={"example": [1, 2]})
# Explicitly execute trusted native code implementing C ABI v1.
instance = manager.create_instance(resolved, json.dumps({"client": "one"}).encode())
method = instance.method("example", "operation")
result: bytes = method.call(b"adapter-defined input")
```

Python wraps the same Rust manager and loader and exposes no raw pointers. Native
loading, creation, invocation, and resource release run without the GIL. Registry
and artifact paths belong to the caller. `install`, `list`, `select`, `enable`,
`disable`, and `remove` are metadata operations. `ExtensionError.kind`, `status`,
`current`, and `requested` provide classified failures. Its `private_payload`
contains plugin error bytes and may contain secrets; default diagnostics omit it.

## Package a native provider

The repository authoring helper [`utils/extension_package.py`](../utils/extension_package.py)
builds a selected provider and prepares its native library, README and v1
installation manifest. It uses Python's standard library and Cargo; it is not a
runtime dependency of the Rust/Python SDK or Extension Manager. The maintained
`extensions/workflow/package.py` entry point delegates to this helper and keeps
its existing destination and `--debug` options. Workflow prints the destination
in the supplied relative/absolute form; the shared CLI also supports the
resolved-output convention used by the Confido wrapper.

Another provider can import the helper from an SDK checkout:

```python
from pathlib import Path
import sys

sdk_checkout = Path("/path/to/ga4gh-sdk")
sys.path.insert(0, str(sdk_checkout / "utils"))
from extension_package import package_native_extension

manifest = package_native_extension(
    project_dir=Path("/path/to/example-provider"),
    cargo_package="example-provider",
    library_target="example_provider",
    destination=Path("target/example-package"),
    debug=True,
)
```

`project_dir` must contain the provider's `Cargo.toml`. The helper runs literal
`cargo build --locked --package NAME --lib`, using release mode unless
`debug=True`. Cargo inherits its environment, including `CARGO_TARGET_DIR` and
configured build targets. Output locations never become shell commands. The
destination is relative to the caller's working directory; the README defaults
to the project's `README.md`, or can be selected with `readme=...` relative to
the project (an absolute path also works).

The helper matches Cargo's compiler artifact by project manifest, library target
and `cdylib` type, then matches its descriptor by package identity. The provider's
trusted build script must write a valid v1 descriptor as `descriptor.json` in its
Cargo `OUT_DIR`. Missing or ambiguous artifacts fail rather than selecting
another target/dependency. The helper supplies packaging fields; the Rust
manager remains authoritative for semantic manifest compatibility and native
API checks. Packaging itself does not certify that a provider can be loaded.

Packaging copies the library while calculating SHA-512, gives it a
digest-qualified filename and writes a relative manifest path. It stages files
on the destination filesystem and replaces the manifest after its referenced
library is ready. A failed build or interrupted publication leaves the previous
manifest and library available. Old digest-qualified artifacts remain for
existing users; cleanup belongs to a separate lifecycle operation. Packaging
does not load the native library. Installation, compatibility checks, enabling
and native execution continue to belong to the manager/caller.

The current SDK installation limit is 512 MiB per library; packaging checks
both the initial file size and the bytes streamed before switching the manifest.

The caller owns build scheduling. Keep build inputs/outputs stable and use a
dedicated `CARGO_TARGET_DIR` and destination for an invocation, or serialize
builds and packaging externally. This helper does not coordinate concurrent
writers to Cargo's mutable outputs or decide which package version should win.
The manifest replacement selects the completed package; intentionally publishing
an older build is allowed.

The atomic selection covers the manifest and its already prepared library.
`README.md` is a convenience copy written before that commit point and may have
been updated if manifest replacement subsequently fails. There is no atomic
transaction over all directory entries. Use a fresh destination per build and
retain those directories when complete, version-specific documentation snapshots
are required. This preserves the existing wrappers' publication behavior.

Run `make extension-package-tests` for shared publication and Cargo-selection
regressions. Provider-specific wrapper tests check only provider selection;
`make workflow-extension` also packages and exercises the actual native provider.

## Plugin ABI and migration

The [small ABI crate](../extension-abi/src/lib.rs) and matching
[C header](../extension-abi/include/ga4gh_extension.h) define the entry point,
fixed table prefix, status codes, borrowed inputs, opaque instances, and
plugin-owned output buffers. The host copies results and calls the plugin's
`free_buffer` on success and failure before releasing the instance or module.
No Rust collections or dependency-specific values cross the native boundary.
Adapters define operation payloads; the manager treats them as opaque bytes.

Rust providers can use the optional [native provider helpers](../extension-runtime/README.md)
for instance allocation, borrowed-argument validation, success/error buffers and
panic containment. Implement `Provider` and export its table with `export_provider!`.
These helpers leave payloads, capability dispatch, limits and status meanings with
the provider. The C ABI/header and the declaration-only crate remain unchanged.

The former Rust `init(Value)`/method ABI, manifest format, and registry format are
incompatible. Rebuild plugins against the C header, create a v1 manifest with a
fresh digest, and install into a new registry and artifact directory. Keep the
old registry and files until old processes stop using them. Unsupported metadata
is rejected without automatic conversion, rewriting, or deletion.

TLS handshakes, EA/EXPat, connection pools, request gates, appraisal policies,
and TES task rules remain separate adapter work.

## Shared capability JSON contracts

The optional [`ga4gh-extension-protocol` crate](../extension-protocol/README.md)
shares capability identifiers and JSON codecs without a dependency on the SDK,
CLI, Verifier, or native runtime. Service Info observer revision 1 provides
borrowed provider artifacts, direct typed-result serialization and a bounded
host decoder retaining opaque raw JSON. The host continues choosing resource
limits and owning files, cache, cancellation and diagnostics. Non-Rust providers
can implement the documented JSON contract directly.


For the concrete RATS roles, Evidence source and appraisal boundaries of the
Confido integration, see its [architecture guide](../extensions/confido/architecture.md).
The generic observer wire contract remains in the [shared protocol guide](../extension-protocol/README.md).
