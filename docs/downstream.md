# Build on this SDK

Services often extend a GA4GH API: they add endpoints, add fields to the
specification's models, or offer commands of their own. A downstream SDK for
such a service can build on this SDK instead of forking it. This guide walks
through [`examples/downstream-sdk/`](../examples/downstream-sdk/), a small
crate that does so through public APIs only. CI builds and tests it (job
`downstream`), so changes to the public API paths exercised by the example
are checked before merge.

The example's extensions are made up: a TES service that offers
`GET /tasks/{id}/usage` with the resource usage of a task and a `priority`
field on tasks, and a separate service that offers `GET /quota`.

| File | Shows |
| --- | --- |
| [`src/usage.rs`](../examples/downstream-sdk/src/usage.rs) | A client for an additional endpoint that shares the SDK's `Transport` |
| [`src/task.rs`](../examples/downstream-sdk/src/task.rs) | A model that extends `TesTask` with a field |
| [`src/cli.rs`](../examples/downstream-sdk/src/cli.rs), [`src/main.rs`](../examples/downstream-sdk/src/main.rs) | A binary with its own name, version, configuration file and token variable that adds subcommands to the SDK's CLI |
| [`tests/downstream.rs`](../examples/downstream-sdk/tests/downstream.rs) | Tests of all three against a mock service |
| [`examples/confido-appraise.rs`](../examples/downstream-sdk/examples/confido-appraise.rs) | Calls an installed Confido extension through the existing loader, carrying opaque input bytes without a Confido dependency |
| [`examples/confido-service-info.rs`](../examples/downstream-sdk/examples/confido-service-info.rs) | Attaches a raw Service Info observer and reads per-endpoint extension records without an evidence model in the SDK |
| [`examples/session-bound-request.rs`](../examples/downstream-sdk/examples/session-bound-request.rs) | Sends a request through required TLS connection admission using caller-selected configuration |

## Confido appraisal

The existing provider now negotiates verifier capability revision 2 and consumes
Confido request-v4 bytes. Pass a schema-2 local configuration before the request:

```sh
cargo run --manifest-path examples/downstream-sdk/Cargo.toml --example confido-appraise -- \
  /path/to/registry.json /path/to/configuration.json /path/to/request.json
```

The example prints the authenticated native EAR tier. The application still
chooses admission policy. See the [provider migration guide](../extensions/confido/README.md)
for local selection/key/nonce expectations and the independently preserved TLS
binding contract.

## Required connection binding

Install the [Confido authoring prerequisites](../extensions/confido/README.md#build-and-install),
including the Go toolchain selected by the pinned Confido `go.mod`. From the
repository root, start the local fixture peer in one terminal. Choose
a new output path: the peer refuses to overwrite an existing file.

```sh
mkdir -p target/session-binding-demo
python3 extensions/confido/package.py --debug target/confido-package
cargo run --locked -p ga4gh-confido-extension --example session-binding-peer -- target/session-binding-demo/config.json
```

It generates test keys in memory and writes a service configuration containing
the public certificate, public signing key and fixed fixture token. In a second
terminal, run the downstream example from the repository root:

```sh
cargo run --manifest-path examples/downstream-sdk/Cargo.toml \
  --example session-bound-request -- target/session-binding-demo/config.json TES
```

The peer installs and enables Confido in the demo directory registry. The client prints
service info only after a successful fixture binding and appraisal; admission
failure exits unsuccessfully before sending that protected request. The profile
is a transport test fixture and does not verify TEE evidence.
Stop the peer with Ctrl-C when finished. See
[the Confido profile contract](../extensions/confido/session-binding.md) for binding encodings and limits.

## Dependencies

The library's package is `ga4gh-lib` (crate `ga4gh_sdk`), the CLI's
`ga4gh-cli` (crate `ga4gh_cli`). The example refers to them by path, because
it lives in this repository; a downstream crate uses Git dependencies, pinned
to a commit, because the SDK isn't on crates.io yet and its API may still
change (see [Versioning](../README.md#versioning)):

```toml
[dependencies]
ga4gh-lib = { git = "https://github.com/ga4gh/ga4gh-sdk", rev = "<commit>" }
# Only to extend the CLI
ga4gh-cli = { git = "https://github.com/ga4gh/ga4gh-sdk", rev = "<commit>" }
anyhow = "1"
clap = "4"
serde = { version = "1", features = ["derive"] }
serde_json = "1"
tokio = { version = "1", features = ["macros", "rt-multi-thread"] }
url = "2"
```

Replace `<commit>` with the same commit SHA in both dependency entries.
Use the same major versions of `clap` and `serde` as the SDK: the CLI hands
out Clap 4 `Command`s, and the models implement Serde 1 traits. HTTP types
are re-exported as `ga4gh_sdk::reqwest` (reqwest 0.12), so a crate that needs
them doesn't have to match the SDK's `reqwest` version. A `reqwest::Client`
that you pass to `Transport::with_client` must come from that version.

## A client for an additional endpoint

[`UsageClient`](../examples/downstream-sdk/src/usage.rs) holds a
`Transport` and sends its requests through it:

```rust
pub async fn task_usage(&self, id: &str) -> ga4gh_sdk::Result<TaskUsage> {
    let path = format!("tasks/{}/usage", urlencode(id));
    let body = self.transport.get(&path, None).await?;
    Ok(serde_json::from_str(&body)?)
}
```

- `Transport::get`, `post`, `put` and `delete` take paths relative to the
  configured API root (`base_path`). Absolute URLs and paths that leave the
  root are rejected. `urlencode` encodes a path segment, such as an ID.
- `UsageClient::from_transport(tes.transport().clone())` shares the
  transport of an SDK client, such as `TES`. The new client then uses the
  same base path, user agent, configured credentials and HTTP client:
  timeouts, TLS settings and connection pool. To use an injected HTTP client
  for both, build the SDK client with it, as in
  `TES::with_transport(Transport::with_client(&config, client))`;
  `tes.configuration()` then returns that transport's configuration.
  `UsageClient::new(&config)` creates its own transport and applies the same
  configured credentials. An injected HTTP client has a separate
  authentication policy; see the
  [authentication guide](authentication.md#request-boundary-and-failures).
- For other methods, headers or bodies, `request_builder` returns a
  `reqwest::RequestBuilder` for a path beneath the root, and
  `request_response` returns the response with its status and headers; see
  [Bound transport and retries](service-operations.md#bound-transport-and-retries). For a dynamic token
  provider, use `authorized_request_builder()` instead.
- An error status comes back as `ga4gh_sdk::Error::Http`, holding an
  `HttpError`, and an invalid body as `ga4gh_sdk::Error::Parse`; see
  [Errors](usage.md#errors). Return `ga4gh_sdk::Result` from your own client,
  so that `?` keeps these kinds for your callers.
  `HttpError` has the status. Its bounded body is available to Rust callers,
  but omitted from default error messages because the server may echo secrets.
- A custom section in the configuration file (any name besides the built-in
  ones) can hold the service's settings; read it with
  `CliContext::load_config(ServiceType::Custom("MY_SERVICE".into()))` from
  the binary's own file (see [below](#a-cli-with-added-subcommands)), or
  with `Configuration::from_file`, which reads `ga4gh-cli`'s file, and find
  unknown keys in `Configuration::extra`. See the
  [usage guide](usage.md#configuration-file).

For layered settings, `Configuration::sources(path, profile, section)` returns
a Figment for that service. Merge explicitly prefixed environment providers or
programmatic overrides, then call `Configuration::from_provider`. The
[configuration guide](usage.md#layered-configuration-in-rust) defines source
precedence and null behavior. `config.extra_as::<T>(key)` reads a downstream
setting into its own schema. The example test
`layered_configuration_drives_a_downstream_authenticated_request` combines a
custom profile and overrides, extracts typed routing settings, and verifies the
endpoint and bearer header of a request through `UsageClient`.

`ga4gh_sdk::utils::json_store::JsonStore` is public so the separate CLI crate
can reuse persistence without putting token schemas or application paths into
the SDK. The CLI token store and [Extensions Manager](extensions.md) reuse it.
The assumptions consumers must confirm are a local
filesystem, cooperating writers using the same path and lock file, and atomic
replacement of one JSON document. The directory and its ancestors must be
trusted: another user with directory write access can replace the lock file
and bypass the lock. Paths, schemas, missing-file defaults and
access policies remain caller-owned. Use `private()` for credential stores;
on Unix it rejects broadly accessible data and lock files. It creates new
parent directories with mode `0700` but does not secure existing directories.

A caller can keep application state at its own path and update it under the
writer lock:

```rust
use ga4gh_sdk::utils::json_store::JsonStore;

let store = JsonStore::new("my-app/state.json", "application state");
let item_count = store.update::<Vec<String>, _>(|items| {
    items.push("new item".into());
    Ok(items.len())
})?;
```

The `json_store_supports_downstream_locked_updates` example test exercises
this API, preserves application errors, and inspects the replacement status
of an I/O failure. Callbacks return `ga4gh_sdk::Result`; convert an application
error with `app_operation(items).map_err(ga4gh_sdk::Error::other)?` inside the
callback. The returned error retains its original type for
`error.downcast_ref::<AppError>()`. A failed callback does not save its changes.

`write` syncs the temporary file before replacement and, on Unix, the parent
directory afterwards. A failure before replacement preserves the old file;
a directory-sync failure after replacement can leave the new file visible.
Other platforms do not sync directories, and newly created ancestor
directories are not synced. These operations do not promise power-loss
durability on every filesystem. I/O errors preserve their original cause for
`error.downcast_ref::<std::io::Error>()`; default diagnostics omit JSON values
and custom serialization messages.

An I/O error also downcasts to `JsonStoreIoError`. If its
`replacement_completed()` method returns true, the new document is already
visible: do not repeat a non-idempotent update. Inspect the saved state and
handle the durability failure separately. No automatic retry is safe merely
because an operation returned an error; callback side effects are not rolled
back.

## A model that extends `TesTask`

[`PrioritizedTask`](../examples/downstream-sdk/src/task.rs) embeds the SDK's
`TesTask` with `#[serde(flatten)]` and adds its own field:

```rust
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct PrioritizedTask {
    #[serde(flatten)]
    pub task: TesTask,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub priority: Option<u8>,
}
```

The JSON stays one flat object. When reading, `priority` goes to the outer
field, the specification's fields to `task`, and any other fields to
`task.extra`, which the SDK's models keep and write back (see
[Models](usage.md#models)). To send and read such a model, the example uses
the TES client's generic methods:

```rust
pub async fn submit(&self, tes: &TES) -> ga4gh_sdk::Result<Task> {
    tes.create_as(self).await
}

pub async fn fetch(tes: &TES, view: TesView, id: &str) -> ga4gh_sdk::Result<Self> {
    tes.get_as(view, id).await
}
```

- `TES::create_as` submits any type that serializes to a TES task, after
  checking, as `TES::create` does, that the JSON is a valid TES task;
  `TES::create_value` does the same for a `serde_json::Value`.
- `TES::get_as` reads the task into any type that deserializes from it;
  `TES::get_raw` returns the task as the service sent it.
- `WES::get_run_as`, `Run::log_as` and `DRS::get_object_as` do the same for
  WES run logs and DRS objects.

If the service's service info names its own artifact rather than `tes`,
create the client with `TES::with_artifact(transport, "my-artifact")`;
`WES::with_artifact` and `DRS::with_artifact` work the same way (the latter
also accepts a group other than `org.ga4gh`). The constructors check the
artifact once; the methods then don't check it again.

For a single extra field, `TesTask::extra` alone is enough; a typed wrapper
like this one is worth it when the downstream code reads or writes the field
often.

## A CLI with added subcommands

The example's binary, `downstream-cli`, has its own name, version,
configuration file and token variable. A `ga4gh_cli::CliContext` holds them;
[`cli::context`](../examples/downstream-sdk/src/cli.rs) creates it:

```rust
CliContext::new("downstream-cli", env!("CARGO_PKG_VERSION"))
    .with_about("CLI for GA4GH services, with service extensions")
    .with_token_env(
        "DOWNSTREAM_CLI_TOKEN",
        [ServiceType::TES, ServiceType::Custom("QUOTA".into())],
    )
```

| Setting | Default for `CliContext::new(name, …)` | `ga4gh-cli` (`CliContext::default()`) | Example |
| --- | --- | --- | --- |
| Name and `bin_name` | `name` | `ga4gh-cli` | `downstream-cli` |
| Version (`--version`) | as given | the CLI crate's version | the example crate's version |
| Configuration file | `~/.<name>/config.json`; `with_config_path` sets another | `~/.ga4gh-cli/config.json` | `~/.downstream-cli/config.json` |
| Token variable | none; `with_token_env` sets one and its sections | none | `DOWNSTREAM_CLI_TOKEN` for `TES` and `QUOTA` |
| Profile variable | none; `with_profile_env` sets one | `GA4GH_CLI_PROFILE`; `without_profile_env` turns it off | none |
| Token store of `login` | `tokens.json` next to the configuration file; `with_token_store_path` sets another | `~/.ga4gh-cli/tokens.json` | `~/.downstream-cli/tokens.json` |

The name, version and help text are `&'static str`, usually literals or
`env!` values. For the default configuration file, the name must be usable
as a directory name (not empty, `.` or `..`, and without `/` or `\`);
otherwise, set the path with `with_config_path`.

The token variable holds an OAuth access token for the listed sections. It
applies only when a listed section has no credential. A section's Basic,
OAuth bearer, or generic bearer credential takes precedence. Other sections
never receive the token. If a listed section has no credential, an unset,
empty, or invalid token variable is an error before the request. To send a
token to another service, name a variable in its section with
`oauth_access_token_env`. The SDK applies the credential to discovery and
service requests under the configured API root; see the
[authentication guide](authentication.md).

The context's command tree also has `login` and `logout`, for sections with
`oidc` settings (see
[Logging in with OpenID Connect](../cli/README.md#logging-in-with-openid-connect)).
`dispatch_to` runs both, writing the interactive login prompt to its caller-owned
writer. `dispatch` runs `logout` but returns an error for `login`, since a
completed `CommandOutput` cannot deliver the prompt before approval.
`dispatch_with_config` and `dispatch_with_config_to` return `None` for them,
as they need the context.
`load_config` gives sections with `oidc` a token provider with the stored
login. When the token variable applies to such a section and is set, its
token is used instead; for such a section, an unset variable is no error.

Downstream contexts also inherit the built-in `tes files`, `tes log` and
`tes save` commands. The [CLI guide](../cli/README.md#tes-logs-and-output-files)
describes their selectors and storage URL policy; artifact downloads do not
forward the TES section's credential.

They also inherit `service-info --service <SECTION>`, which reads any section
of the context's file, including the binary's own: the example's test runs
`downstream-cli service-info --service QUOTA` with the `QUOTA` section's
credential. See the [Service Info command](../cli/README.md#service-info-command).
A binary that added its own top-level `service-info` subcommand before this
built-in one must rename it, or replace the built-in one with
`mut_subcommand("service-info", ...)` and handle it before calling the
built-in dispatcher. Otherwise debug builds panic on the duplicate name, and
release builds parse the command as the built-in one and run it.

The configuration file can hold [profiles](usage.md#profiles). The context's
command tree has a global `--profile` option; its dispatch methods apply it
to built-in commands. For an added command, the example calls
`context().with_profile_from(&matches)` before `load_config()`, so
`downstream-cli --profile metered quota` reads the `QUOTA` section of
`metered`. The long option name `--profile` is reserved throughout the
command tree. A positional argument named `profile` can still be used because
the global option has the distinct Clap id `ga4gh-cli-profile`.

[`cli::command`](../examples/downstream-sdk/src/cli.rs) starts from the
context's command tree and adds `tes usage <ID>` and a top-level `quota`:

```rust
// Abridged: the example also sets help texts.
context()
    .command()
    .mut_subcommand("tes", |tes| {
        tes.subcommand(Command::new("usage").arg(Arg::new("ID").required(true)))
    })
    .subcommand(Command::new("quota"))
```

After dispatching installed commands, the binary calls `cli::run` for the
remaining matches. It handles its own commands and leaves
everything else to the SDK:

- For `tes usage`, it reads the `TES` section with
  `CliContext::load_config` and calls `cli::run_extension`, which takes the
  configuration as an argument and returns `None` for commands it doesn't
  own.
- For `quota`, it reads its own `QUOTA` section with
  `load_config(ServiceType::Custom("QUOTA".into()))` and calls `cli::quota`.
- For all other commands, it calls `CliContext::dispatch_to`, which runs a
  built-in command with its own service's section of the context's
  configuration file and returns `None` for commands it doesn't own.
  `ga4gh_cli::dispatch_with_config_to` does the same with a configuration
  that the caller supplies; that configuration must be for the command's
  service. The free functions `ga4gh_cli::command`, `dispatch` and
  `dispatch_to` use `CliContext::default()`, so they read `ga4gh-cli`'s
  file.
- They write to caller-owned writers, so tests can capture the output.
- `ga4gh_cli::CommandOutput` gives an added command the output and exit
  codes of the built-in ones: `CommandOutput::json` checks and escapes a
  JSON response, `CommandOutput::failure` escapes an error message and sets
  a failure exit code, `CommandOutput::success` takes text that is already
  escaped, and `write_to` writes both streams and returns the exit code.
  `cli::quota` uses them.
- `ga4gh_cli::printable` escapes control characters in values from the
  service, as the SDK's CLI does in its text output.

Run it from the repository root. Set `DOWNSTREAM_CLI_TOKEN` for the `TES`
section and create `~/.downstream-cli/config.json` in the format described in
the [usage guide](usage.md#configuration-file). Include a `QUOTA` section to
run `quota`. The `usage` command needs a TES server that implements the
example's additional endpoint. Replace the sample ID with an ID from that
server:

```sh
cargo run --manifest-path examples/downstream-sdk/Cargo.toml -- --version
task_id='task-from-your-service'
cargo run --manifest-path examples/downstream-sdk/Cargo.toml -- tes usage "$task_id"
cargo run --manifest-path examples/downstream-sdk/Cargo.toml -- tes list
cargo run --manifest-path examples/downstream-sdk/Cargo.toml -- quota
```

## Checks

`make downstream` runs what the CI job `downstream` runs: formatting, Clippy
(warnings are errors) and the tests of the example. A test also runs the
binary with an isolated configuration and token variable. The example has its
own Cargo workspace, so that the SDK's crates are built as dependencies, as
in a downstream repository; the workspace commands such as `make check`
leave it out. It has no lockfile of its own: the target copies the repository's
`Cargo.lock` into it, lets Cargo add the example's own entry, and fails if
any other package isn't locked at a version and source from the root
lockfile. The example thus builds with the SDK's dependency versions; a
dependency that only the example needs must be added to the workspace
first. Without `make downstream`, Cargo resolves the example's dependencies
afresh.

When you change a public API that the example uses, update the example and
this guide in the same pull request.

## Scope

- The example tests its configured token variable and one file credential.
  The SDK supports other credential sources described in the
  [authentication guide](authentication.md); this example does not exercise
  each one.
- The example reads client state through accessors, such as
  `tes.transport()` and `tes.configuration()`. The client fields are
  private; the [client state ownership record](state_ownership.md#migration)
  lists the replacement of each former public field and explains why.
- The example is Rust only. Building on the Python bindings is tracked in
  [#78](https://github.com/ga4gh/ga4gh-sdk/issues/78), with the other
  remaining steps for downstream SDKs.

## Native extensions at runtime

For typed workflow operations, use `ga4gh_workflow::Workflow` in Rust or
`ga4gh_workflow.Workflow` in Python. Neither implementation needs CLI arguments,
temporary files, stdout parsing or WES credentials for local operations.
Both require the matching base SDK and a separately installed, enabled native
provider. The Rust crate does not enable `ga4gh-lib/workflow-contracts`.

```python
from ga4gh_workflow import Workflow

workflow = Workflow(manager)  # Explicitly resolve and load trusted native code.
with workflow.prepare(profile_bytes, pins, request, identity) as plan:
    print(plan.record["fingerprint"])
    receipt = plan.submit(wes, {"main.cwl": descriptor_bytes})
```

In Rust, use `unsafe { Workflow::open(&manager)? }` only for a trusted artifact,
then `let plan = workflow.prepare(profile_bytes, &pins, &request, &identity)?;`
and `plan.submit(&wes, attachments).await?`. Both bindings retain the native
instance for the plan. Rust drop or Python context exit releases an unused
plan; re-prepare from the original bytes to import an exported record.
The Python API is synchronous, including `submit`: releasing the GIL does not
make it awaitable. If the application runs it in a worker thread, cancelling
the await does not cancel an in-flight POST. Reconcile with WES, never replay
automatically. Cancelling the Rust future after dispatch can likewise leave a
remote run even when no receipt is returned.

Run the standalone Rust example from the repository root with a trusted
installation (no login or network access is needed):

```sh
cargo run --manifest-path examples/downstream-sdk/Cargo.toml --example workflow-prepare -- \
  "$HOME/.ga4gh-cli/extensions.json" examples/sequence-qc
```

The [experimental extension manager](extensions.md) loads shared libraries at
runtime. It is separate from this guide's composition through downstream crates.
Its CLI commands use the same `CliContext` configuration-directory ownership.
The example's `native_extensions_use_explicit_downstream_paths` test exercises
the manager through a downstream crate with separate caller-supplied registry and
artifact paths and shared typed configuration. It checks a missing required
extension and the public runtime types' `Send + Sync` contract. The C ABI,
resolver, instance lifecycle, and experimental Rust ABI migration are described
in the extension guide.

`ga4gh_cli::workflow::{command, run}` is no longer a built-in API. Install the
[workflow provider](../extensions/workflow/README.md#install-and-enable) using your
downstream binary's `extension add` and `extension enable` commands. The old
`command`, `dispatch[_to]` and `dispatch_with_config[_to]` APIs still work for
built-ins and do not implicitly rediscover plugins from bare `ArgMatches`.

For runtime commands, pass the final tree (including your commands) to
`context.parse_from(tree, argv)`. The returned `ParsedCli` owns the matches,
profile selection and provider binding. Call `parsed.dispatch_to(stdout, stderr)`
for both installed commands and built-ins, or call
`parsed.dispatch_extension(Some(&wes_config))` to inject configuration. For
a preconfigured WES transport use `parsed.dispatch_extension_with_wes(&wes)`.
`dispatch_extension(None)` reads the context's WES configuration only if the
provider requests submission. `None` **returned** by either extension dispatcher
leaves `parsed.matches()` for your existing dispatch path; do not parse again.
On a WES submission failure, the extension dispatchers preserve the SDK error:
downcast to `ga4gh_sdk::Error` to inspect the cause. An `AmbiguousSubmissionError`
or `AcknowledgementError` means the run may already exist; reconcile it before retrying.
See `examples/downstream-sdk/src/main.rs` for this pattern.

Rust hosts building their own command catalogs can pair `get_extensions()` with
`resolve_selected_from_snapshot(name, required)` on the same manager. This binds
the selection to the metadata being displayed without another registry read.
Use `resolve` instead when you want the current on-disk selection. Both paths
check the installed artifact and enablement again before creating an instance.

## A native provider in Rust

The [`native-provider` example](../examples/downstream-sdk/examples/native-provider.rs)
builds a separate `cdylib` using the optional `ga4gh-extension-runtime` dependency.
Its owned `Provider` state accepts configuration and dispatches opaque byte calls;
`export_provider!` supplies the C ABI table, buffers and panic containment. Its
build script selects the actual target for the immutable descriptor. The
[runtime guide](../extension-runtime/README.md) describes ownership, threading
and panic constraints; domain semantics remain the provider's responsibility.

```sh
cargo build --manifest-path examples/downstream-sdk/Cargo.toml --locked --example native-provider
```

`make downstream` builds this library as well as checking the downstream SDK.
For installation, generate a manifest with the resulting library's SHA-512 digest
and matching descriptor fields as described in the [extension guide](extensions.md).
The independently packaged [workflow provider](../extensions/workflow/README.md)
shows the full loader, capability and bindings path.

For a capability-specific JSON protocol without the full SDK dependency, see
[the standalone Service Info observer](../examples/native-observer/README.md).
`make observer-protocol` builds it in a separate workspace and calls the native
artifact through the SDK host. Its dependency graph contains only the protocol,
Serde/JSON and the native runtime/ABI.
