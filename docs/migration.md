# Source migration notes

Use these notes when adapting older SDK integrations to the current source API.
The sections group changes by the affected API contract. For a released API,
read the documentation at its matching [release tag](https://github.com/ga4gh/ga4gh-sdk/tags).

## Required TLS connection binding

Connection admission is now an extension capability. Build `Configuration` using
constructors, then select `extension_registry` for programmatic configurations;
file-loaded configurations use the sibling registry automatically. An enabled
provider supplies its exchange and decision. Provider-specific settings live
under its `extensions[].configuration`, not in an SDK-wide attestation field.
Create custom builders through that transport's builder methods, then use its
`send_once` when a hook is selected. Foreign-client builders are unsupported.
See [the generic transport contract](session-binding.md) and
[Confido configuration](../extensions/confido/session-binding.md).

## API roots and errors

Configs that previously used only the host must include the service path prefix
described in the [API-root guide](usage.md#api-root-base_path).
`Transport::endpoint` now accepts only relative paths inside that root. It returns
`EndpointError` for invalid paths or roots; callers should not pass absolute URLs
or `.` and `..` path segments. `tes::urlencode` and
`wes::urlencode` now encode a path segment (so a space becomes `%20`, not `+`);
use form encoding for query values. Non-2xx responses are reported as
`ga4gh_sdk::Error::Http`, containing an `HttpError` (also exported as
`HttpStatusError`), instead of `std::io::Error`.

The library returns its own error type, `ga4gh_sdk::Error`, in place of
`Box<dyn std::error::Error>` (see [Errors](usage.md#errors)). It is an enum
of the kinds of failure (`Http`, `Transport`, `Endpoint`, `Parse`,
`Configuration`, `UnexpectedService`, `Other`) and is `Send + Sync`, so
clients and their futures can move between threads. This breaks some code:

- Functions that return `Box<dyn Error>` still accept the SDK's errors with
  `?`. But `downcast_ref::<HttpError>()` on such a box no longer finds the HTTP
  error, nor does it on an `anyhow::Error` or in a `source()` chain: downcast
  to `ga4gh_sdk::Error` and call its `downcast_ref`, or match on its variants.
- An error status in answer to the service-info request of `DRS::new` and
  `WES::new` is an `Other` error (with a hint on the API root for a 404),
  not `Http`; its `downcast_ref` returns the HTTP error. `TES::new` and
  `TRS::new` return `Http`. Other failures of that request keep their
  variant, such as `Transport` for a failed connection, and no longer have
  the "Error accessing … service" prefix.
- Implementations of `DescriptorFetcher` and the attempts passed to
  `drs::resolution::resolve_until` return `ga4gh_sdk::Error`; `?` or
  `Error::other(error)` converts other errors.
- An invalid Service Registry response is now `Error::Parse` with the
  `serde_json` diagnostic, instead of a string prefixed with the registry
  endpoint. Match the variant to handle it without parsing the message. The
  CLI still includes the endpoint in its error output.
- `TES`, `WES` and `DRS` constructors return discovery errors directly.
  Read the discovered service through `discovered_service_info()`; client
  fields are private. See [Client state](usage.md#client-state).
- The error of `ResolveCause::Request` and of the workflow contracts
  (`ContractError`) is `ga4gh_sdk::Error`.

`TES`, `WES` and `DRS` check the service type only in their constructors.
Individual TES/WES submission methods do not repeat that check. Use
`with_artifact` for a service whose service info names another artifact
(see [Build on this SDK](downstream.md)).

## WES models

The WES models follow WES 1.1.0 and use the schema names of the spec:
`WesRunRequest` is now `RunRequest`, `WesRunLog` is `RunLog`, `WesState` is
`State`, and so on (the `Wes` prefix is gone). `RunRequest::new` takes the
required `workflow_type`, `workflow_type_version` and `workflow_url`, which are
now `String`; `tags` and `workflow_engine_parameters` are string maps. Run list
items are `RunListResponseRunsInner` and deprecated task log items are
`RunLogTaskLogsInner`. `Run::list_tasks` and `Run::get_task` call the new task
endpoints.

## Unknown model fields and enum values

All models now keep what their spec doesn't define (see
[Models](usage.md#models)). This breaks some code:

- Model structs have a new public field, `extra`. Struct literals of models
  must set it or end with `..Default::default()`; prefer the models' `new`
  functions.
- Enums have a new variant, `Unrecognized(String)`, and are no longer `Copy`.
  `match` statements need an arm for it, and code that copies an enum value
  must `.clone()` it. `TesState` and the WES `State` are not affected: they
  stay `Copy` and read unknown states as `Unknown`, which is now their last
  variant (this changes their `Ord` order). They write such states back as
  `UNKNOWN`.
- Model enums of a single property, such as the DRS `access_method::Type`,
  now implement `Display`.
- `extra` keys with the name of a field of the model are sent twice in the
  JSON; only WES `run_workflow` rejects them.
- Unknown fields are no longer dropped: serializing a model, or
  `ga4gh-cli registry get`, now includes the fields that the server added.
- WES `run_workflow` sends `RunRequest.extra` as further form parts; names of
  the request's own parts are an error.
- TRS methods that take a descriptor type encode it as a path segment and
  reject `Unrecognized` values that are empty, `.` or `..`.
- `TesTask::new(executors)` now sets `executors`; it used to ignore them.

## HTTP dependencies and response decoding

The SDK uses reqwest 0.12 instead of 0.11:

- `ga4gh_sdk::reqwest` re-exports 0.12, and `Transport::with_client` and
  `with_client_and_configured_auth` take a reqwest 0.12 `Client`. Build it
  with `ga4gh_sdk::reqwest`, or move your own `reqwest` dependency to 0.12.
  Its header, method and status types come from `http` 1.
- The Python wheels verify TLS certificates with rustls 0.23. The CLI's S3
  downloads in `tes save` use OpenSSL, like its other requests.
- Charset decoding, HTTP/2 and the system proxy settings work as before.
  A `Transport` error reports a safe failure category by default; its
  `reqwest::Error` and source chain remain available for explicit inspection.

A service-info response that isn't valid UTF-8 is now an error of
`ServiceInfo::get`, `get_at`, the discovery of `TES::new`, `WES::new` and
`DRS::new`, and capability discovery, as it already was for `TRS::new`;
such text used to be repaired with replacement characters. See
[Service Info](api_compatibility.md#service-info).

## Query parameters

`Pager` used to send objects and nested lists as JSON text,
and `Pager` and the Python `Transport` left out `null` list items.
`Pager::new` and the Python methods now return an error for them instead;
remove such values from the query before the call.

## Client state

Use the [state-ownership migration table](state_ownership.md#migration) for
replacements of former public client fields and Python result-view fields.
