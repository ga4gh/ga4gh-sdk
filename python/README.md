## GA4GH-SDK Python Bindings

This directory provides Python bindings for the GA4GH SDK using
[PyO3](https://docs.rs/pyo3/latest/pyo3). Releases use the PyPI distribution
name `ga4gh-sdk`. The other instructions build the bindings from this
repository. Start at the repository root; after `cd python`, run later commands
from `python/` with the virtual environment active.

## Install from PyPI

Install a release into a CPython 3.11+ environment:

```sh
python -m pip install ga4gh-sdk
python -c 'from ga4gh_sdk import TES; print(TES.__name__)'
```

pip skips pre-releases such as `0.2.0rc1` unless you add `--pre` or name the
version (`ga4gh-sdk==0.2.0rc1`). The release workflow builds wheels for Linux
(x86-64 and aarch64, glibc 2.28 or newer), macOS (x86-64 and arm64) and
Windows (x86-64); installing them needs no Rust toolchain. Elsewhere, for
example on musl-based Linux such as Alpine or with an older glibc, pip builds
the bindings from the sdist, which needs the prerequisites below. See the
[release guide](../docs/releasing.md) for the publication process.

See [dependency management](../docs/dependency-management.md) for the shared
workspace, locked tooling and dependency updates.

## Prerequisites

To build the bindings from source:

- CPython 3.11 or newer (PyPy and free-threaded builds are not supported)
- The [Rust toolchain](../docs/installation.md#build-from-source)

The bindings use rustls, so unlike the library's default build, building them
with maturin needs no OpenSSL development files or `pkg-config` on Linux.

## Installation

From the repository root, create an environment, build the bindings, and check
the import:

```sh
cd python
python3 -m venv .venv
. .venv/bin/activate
python ../utils/dependencies/manage.py setup --group test --group build
maturin develop --locked
python -c 'from ga4gh_sdk import TES; print(TES.__name__)'
```

Use a Python 3.11+ executable if `python3` points to an older version. The
distribution is named `ga4gh-sdk`; the import name is `ga4gh_sdk`. Earlier
source builds used `from GA4GH import ...`; update those imports before using
the released package. An uppercase import alias is not shipped because it can
collide with the older `ga4gh` package on case-insensitive file systems.

## Build a wheel

Build the Python library wheel:

```bash
maturin build --locked
```

The bindings use Python's stable ABI (`abi3`), so a `cp311-abi3` wheel can be
installed on CPython 3.11 and newer on the same platform.

## Running Tests

After the shared setup and `maturin develop`, run the Python binding tests with:

```bash
pytest
```

The tests use mock services. Smoke tests of the TRS bindings against
WorkflowHub and Dockstore need network access and run only on request:

```bash
GA4GH_TRS_PUBLIC_TESTS=1 pytest tests/test_trs_public.py
```

## Supported surface

| Python API | Current behavior |
| --- | --- |
| `Configuration` | Set one service API root, authentication source and time limits, or read a built-in or custom section of `~/.ga4gh-cli/config.json`; `get_extra()` returns the section's other keys. `set_token_provider()` supplies dynamic bearer tokens. See [Reading the configuration file](#reading-the-configuration-file), [Authentication](#authentication), [Timeouts](#timeouts) and [Token providers](#token-providers). |
| `ServiceInfo` | Fetch service info as a formatted string; it is not yet a typed Python model. `with_observers()` explicitly attaches raw-response native observers; `extension_records()` exposes per-endpoint results as raw JSON text and temporary artifacts. See the [Service Info contract](../docs/api_compatibility.md#service-info) and [Confido example](../extensions/confido/README.md#observe-service-info). |
| `TES`, `Task`, `TesTask`, `ListTasksParams` | Create, inspect, list, poll, cancel and wait for TES tasks; read full task JSON including unknown fields. See [Waiting for tasks](#waiting-for-tasks). |
| `AsyncTES`, `AsyncTask` | The same TES calls for `asyncio`, as awaitables; see [asyncio](#asyncio). |
| `Transport` | Send relative HTTP requests with JSON, query parameters, or multipart bodies; responses are text. |
| `DRS`, `DrsResolver` | Read DRS objects and access URLs, one at a time or in bulk, wait while the server prepares them, and plan access for `drs://` URIs; read full JSON including unknown fields. See [Using DRS](#using-drs). |
| `WES`, `Run`, `RunRequest` | Start runs (with workflow attachments), list, inspect, poll, and cancel WES runs, and read their tasks; read full JSON including unknown fields. See [Using WES](#using-wes). |
| `TRS`, `Tool`, `ToolVersion`, `FileWrapper`, `ToolFile`, `ToolPage` | List tools page by page, read tools, versions, descriptors, test files, file lists, ZIP archives and container files of TRS 2.0.1 and 2.0.2 registries; read full JSON including unknown fields. See [Using TRS](#using-trs). |
| `ServiceRegistry`, `ExternalService` | List the services of a GA4GH Service Registry 1.0, optionally of one type artifact, get one service by ID, and list the service types; read full JSON including unknown fields. See [Using the Service Registry](#using-the-service-registry). |
| Native extension manager | Explicit C ABI v1 installation, resolution, modules, instances and invocation handles through `ExtensionManager`. `ExtensionInstance.invoke(..., max_output_bytes=n)` bounds native replies before copying. Native calls release the GIL; raw pointers are not exposed. The separate `ga4gh-workflow` distribution supplies workflow-specific types. See the [extension guide](../docs/extensions.md#python). |

Enabled extensions advertising the generic connection capability activate the
[shared transport gate](../docs/session-binding.md). `Configuration.from_file()`
selects the sibling registry; `set_extension_registry(path)` selects a registry
for programmatic configurations. Provider configuration stays in the service's
`extensions` entries. See [Confido session binding](../extensions/confido/session-binding.md).

The Python API is maintained by hand; a new Rust SDK method or model does not
appear in Python automatically. For each SDK change, decide whether to expose
it here, then update the wrapper, this table, and the mock-backed tests and
examples. CI checks the documented Python behavior, but it cannot infer that
a new Rust API needs a Python counterpart.

## Usage

`Configuration` takes the API root, including the service's path prefix (see
the [usage guide](../docs/usage.md#api-root-base_path)).

Run this example from `python/` after starting Funnel and Docker as described
in the [quick start](../docs/quickstart.md). The checked-in task is
[`examples/tes-hello.json`](../examples/tes-hello.json) from the repository
root, so its path from `python/` is `../examples/tes-hello.json`. It runs
`echo` in an Alpine container without external storage.

```python
from ga4gh_sdk import Configuration, ServiceInfo, ServiceType, TES

config = Configuration("http://localhost:8000/ga4gh/tes/v1")
# Or read the TES section of ~/.ga4gh-cli/config.json:
# config.from_file(ServiceType.TES)

print(ServiceInfo(config).get_service_info())

tes = TES(config)
task = tes.create("../examples/tes-hello.json")
print(task.id, task.status())

for t in tes.list(None).tasks:
    print(t.id, t.status)

print(tes.get("FULL", task.id).status)
```

`TES.create()` accepts a `dict`, a `TesTask`, or a path to a JSON task file.
Use `TesTask.from_json(text)` when the task starts as JSON text.
For a task that is still running, call `task.cancel()`.
`from_file` replaces the API root. `Task.status()` and `Task.cancel()` are methods;
`id` and `status` on tasks returned by `list()` and `get()` are attributes.

## Reading the configuration file

File loading uses the shared SDK configuration layer. Combining Figment sources
and extracting additional settings into Rust types are currently Rust-only
APIs; Python retains the file-reading and `get_extra()` APIs described below.

`config.from_file()` reads a section of `~/.ga4gh-cli/config.json` (format in
the [usage guide](../docs/usage.md#configuration-file)). In a file with
[profiles](../docs/usage.md#profiles), it reads the default profile. Name a
built-in section with `ServiceType` (`TES`, `DRS`, `TRS`, `AAI`, `WES`,
`REGISTRY`), and any other section with a `str`. `config.get_extra()` returns
the keys of the
section that the SDK doesn't use itself, as a `dict` with the values as they are
in the file, so don't log it if it can hold credentials:

```python
from ga4gh_sdk import Configuration, ServiceType

config = Configuration("https://example.org")
config.from_file(ServiceType.TES)
config.from_file("MY_SERVICE")
queue = config.get_extra().get("queue")
```

A section can name an environment variable for its token with
`oauth_access_token_env` or `bearer_access_token_env`. A missing section or an
unset variable raises `ValueError`, a missing file `FileNotFoundError`.

## Authentication

Set one source before constructing a client: `set_basic_auth(username,
password=None)`, `set_oauth_access_token(token)`,
`set_bearer_access_token(token)`, or a [token provider](#token-providers). Use
`clear_auth()` before choosing a different source. `from_file()` can read
static credentials from the selected service section.
The client uses that credential for discovery and later operations; invalid or
conflicting sources raise an exception before sending the request. The SDK does
not follow redirects automatically. See the
[authentication guide](../docs/authentication.md) for file keys, injected
transport boundaries and errors. The [token-provider section](#token-providers)
describes dynamic credentials.

## Timeouts

`config.set_timeouts()` sets time limits of requests, in seconds, as keyword
arguments; `config.get_timeouts()` returns all four as a `dict`. A section of
the configuration file sets them with its `timeouts` object:

```python
from ga4gh_sdk import Configuration, TES

config = Configuration("https://example.org/ga4gh/tes/v1")
config.set_timeouts(discovery=30, submission=600)
config.get_timeouts()
# {'connect': 10.0, 'discovery': 30.0, 'request': 60.0, 'submission': 600.0}
tes = TES(config)
```

- `connect` (default 10): opening each connection.
- `request` (default 60): each request that the limits below don't apply to.
- `discovery` (default 10): the service check of `TES(config)`, `AsyncTES`,
  `WES(config)`, `DRS(config)` and `TRS(config)`, and `TRS.service_info()`, in
  place of `request`.
- `submission` (default 300): `TES.create()`, `AsyncTES.create()` and
  `WES.run()`, including uploads, in place of `request`. A submission that runs
  out of time after its request started raises `RuntimeError` with "submission may have
  been accepted"; look for the task or run before you submit it again.

Clients and `Transport` read the limits when they are built, so set them first.
Calls with a `timeout` argument, such as `DRS.resolve_object()`, stop at that
timeout as well. The [usage guide](../docs/usage.md#timeouts) has the details.

## Token providers

`config.set_token_provider(provider)` makes the clients and `Transport` built from
`config` ask `provider` for a bearer token before each request, including the
service check of `TES(config)` and the other clients. `provider(audience)` gets the
API root (or the `audience` given to `set_token_provider()`) and returns the token
as a `str`, or as a `(str, float)` tuple with the seconds for which the SDK may
reuse it:

```python
from ga4gh_sdk import Configuration, TES


def token_provider(audience: str) -> tuple[str, float]:
    token, expires_in = get_token_for(audience)  # your code
    return token, expires_in - 30  # reuse it until 30 seconds before it expires


config = Configuration("https://example.org/ga4gh/tes/v1")
config.set_token_provider(token_provider)
# Or with the audience of a token exchange:
# config.set_token_provider(token_provider, audience="https://example.org/ga4gh/tes")
tes = TES(config)
```

- Set the provider after `from_file()`, which replaces all settings. Clients and
  `Transport` take it when they are built; `set_token_provider(None)` removes it
  for those built later.
- After `401 Unauthorized`, the SDK drops a reused token and asks the provider
  again; a `GET` request is sent once more right away with a current token, while
  submissions such as `TES.create()` and `WES.run()` are never sent twice. The
  provider isn't told about the rejection, so don't let it cache tokens itself:
  return a `(str, float)` tuple and let the SDK reuse the token instead.
- If the provider raises, returns something else, or an empty token or one with
  characters other than visible ASCII, the call raises `RuntimeError` and the
  pending request is not sent. A read-only request may already have received
  `401` before a failed refresh. The default message omits the provider's
  exception text, which could contain a secret.
  HTTP errors such as `401` also raise `RuntimeError`; the message distinguishes
  them from provider failures.
- A provider can't be combined with other credentials from the configuration file
  (`basic_auth`, `oauth_access_token`, or a user or password in `base_path`): calls
  then raise `RuntimeError` before anything is sent.
- The provider runs on a thread of the SDK's runtime, with the GIL, also for the
  [asyncio](#asyncio) classes. It may block, for example on a token endpoint, but
  each call waits for it.

The [usage guide](../docs/usage.md#token-providers) describes the contract.

## Network behavior

The Python build uses rustls for HTTPS and loads trusted certificates from the
host system. On Linux, install the system CA certificate bundle for HTTPS
requests; building the bindings does not need OpenSSL development headers.

Synchronous network methods release the Python GIL while Rust waits for I/O.
They share a process-lifetime multi-thread Tokio runtime, so a client's HTTP
connections remain reusable between calls. Inputs are decoded before releasing
the GIL and Python results/exceptions are constructed after reacquiring it.
No Python callback runs on the runtime, except a [token provider](#token-providers),
on a blocking thread of its own. The [asyncio](#asyncio) classes run
their requests on the same runtime. Use multiprocessing's `spawn` mode rather
than forking a process after starting threaded I/O.

`tests/test_io_runtime.py` exercises all synchronous network wrappers against a
Python-thread HTTP server, including a heartbeat during delayed I/O, keep-alive
connection reuse, and error recovery. Each scenario runs in a subprocess with a
15-second timeout so a GIL regression cannot hang the test worker.

`Configuration.from_file()` raises `FileNotFoundError` when the config file is
missing and `ValueError` when its contents are malformed. Invalid URLs and JSON
arguments also raise `ValueError`.

## Using TES

`TES` is a client for a Task Execution Service. It takes tasks as `dict`s, so Python apps
need neither task files on disk nor JSON parsing:

```python
from ga4gh_sdk import Configuration, ListTasksParams, TES, TesState, TesTask

tes = TES(Configuration("http://localhost:8000/ga4gh/tes/v1"))

task = tes.create({
    "name": "hello",
    "executors": [{"image": "alpine", "command": ["echo", "hello"]}],
})
print(task.id)

if task.status() is TesState.QUEUED:
    task.cancel()

details = tes.get("FULL", task.id)
print(details.state, details.executors, details.to_dict())

page = tes.list(ListTasksParams(state=TesState.RUNNING, page_size=50))
for listed in page.tasks:
    print(listed.id, listed.state)
```

- `TES.create(task)` takes a `dict` (or other mapping), a `TesTask`, or the path of a JSON
  file (`str` or `os.PathLike`). A `str` is always a path, unlike for `TesTask(task)`; pass
  JSON text as `TesTask.from_json(text)`. A `str` that starts with `{` raises `ValueError`;
  pass such a path as a `pathlib.Path`. It sends the task's JSON as given, including
  fields that the TES models don't know, and returns a `Task`.
- `Task` addresses a task on the server by its `id`. `Task.status()` returns the current
  state as a `TesState`; `Task.cancel()` cancels the task and returns `None`.
  `Task.wait()` waits until the task ends; see [Waiting for tasks](#waiting-for-tasks).
- `TES.get(view, id)` returns a `TesTask`; `view` is `"MINIMAL"`, `"BASIC"` or `"FULL"`
  (case-insensitive). Invalid views raise `ValueError` before a request.
- `TES.list(params=None)` returns a `ListTasksResponse` with `tasks` (a list of
  `TesTask`) and `next_page_token`; see [Listing tasks](#listing-tasks).
- Errors: invalid tasks and arguments raise `ValueError`, a missing task file
  `FileNotFoundError` (an `OSError`). Failed requests and responses that don't fit the TES
  models raise `RuntimeError`. If task creation fails after submission, the error may
  mean the server created the task but its acknowledgement was lost or malformed;
  do not retry automatically. HTTP failures include the status in the exception
  message but omit the server's untrusted response body.

### Task objects

`TesTask` holds a task: one to create, or one as returned by the server. Build one with
`TesTask(task)` from a `dict` or JSON text, or with `TesTask.from_dict(d)`,
`TesTask.from_json(text)` or `TesTask.from_file(path)`; all of them check the task
against the TES models and raise `ValueError` if it doesn't fit. The classmethods call
`cls(task)`, so further constructor arguments of a subclass need defaults. Tasks can be
pickled and copied, including the attributes of subclass instances.

Its fields are properties: `id`, `state`, `name`, `description`, `creation_time`,
`inputs`, `outputs`, `resources`, `executors`, `volumes`, `tags` and `logs`. Missing
fields are `None`, except `state`, which is `TesState.UNKNOWN` then. A state that TES
1.1 doesn't define is also `TesState.UNKNOWN`; `to_dict()` keeps the server's value.
Nested values, such as executors, come as `dict`s and `list`s. The `status` property is the same as `state` and
is kept for compatibility. Data objects such as `TesTask` have properties; `Task`, which
asks the server, has methods (`Task.status()`).

`task.to_dict()` returns the whole task as a new `dict` and `task.json()` as JSON text,
both including fields that the TES models don't know. `ListTasksResponse` has the same
two methods for the whole page.

### Task states

`TesState` is a Python `enum.Enum` of the TES states (`UNKNOWN`, `QUEUED`,
`INITIALIZING`, `RUNNING`, `PAUSED`, `COMPLETE`, `EXECUTOR_ERROR`, `SYSTEM_ERROR`,
`CANCELED`, `PREEMPTED`, `CANCELING`). Its members are also strings:
`TesState.RUNNING == "RUNNING"`, and `str()`, f-strings and `json.dumps()` give the
state's name. `TesState("RUNNING")` looks a state up by name. Members can be pickled.

### Waiting for tasks

`Task.wait()` polls a task until it ends, so apps need no polling loop of their own:

```python
from ga4gh_sdk import Configuration, TES, TesState, WaitTimeoutError

tes = TES(Configuration("http://localhost:8000/ga4gh/tes/v1"))
task = tes.create({"executors": [{"image": "alpine", "command": ["echo", "hello"]}]})

try:
    state = task.wait(timeout=3600)
except WaitTimeoutError as error:
    print(f"{error.id} still {error.last_state} after an hour")
else:
    if state is not TesState.COMPLETE:
        print(task.id, "ended in", state)

# Or get the ended task in a view, for example with its logs:
details = task.wait(timeout=3600, view="FULL")
print(details.state, details.logs)
```

- `Task.wait(timeout=None, *, poll_interval=1.0, max_interval=None, view=None)` returns
  once the task is in a terminal state: `COMPLETE`, `EXECUTOR_ERROR`, `SYSTEM_ERROR`,
  `CANCELED` or `PREEMPTED`. It returns that state as a `TesState`; with a `view`
  (`"MINIMAL"`, `"BASIC"` or `"FULL"`, in any case), it returns the task in that view as
  a `TesTask`. The minimal view is what it polls, so that view needs no further request.
- It uses the Rust SDK's waiter. Polls ask for the task in the minimal view, starting
  `poll_interval` seconds apart; the interval doubles after each poll, up to
  `max_interval` (by default 10 seconds, or `poll_interval` if that's longer). Other
  states, including states that TES 1.1 doesn't define, don't end the wait.
- `timeout` is the time in seconds for the whole wait, including the polls and the
  request for the view; `None` waits as long as it takes. When the time runs out, it
  raises `WaitTimeoutError`, a `TimeoutError`, whose `id` is the task's ID and
  `last_state` the last polled state (`None` if no poll succeeded). If the time runs
  out while it gets an ended task in a view, `last_state` is that task's final state.
  Each request also keeps the configuration's [timeouts](#timeouts).
- A failed poll, for example an HTTP error or a response without a state, raises
  `RuntimeError`; polls are not retried. Invalid arguments, such as a negative timeout,
  a `poll_interval` of 0 or a `max_interval` below `poll_interval`, raise `ValueError`.
- The wait releases the GIL, so other threads run meanwhile. In the main thread, it
  runs signal handlers within about 0.1 seconds: Ctrl-C stops it with
  `KeyboardInterrupt`, as does any exception that a handler raises. Handlers may call
  the SDK, for example `task.cancel()`. Python runs signal handlers in the main thread
  only, so a wait in another thread goes on until it ends or times out.
- A wait never cancels the task: not when the time runs out, not on Ctrl-C, not when a
  poll fails. Call `Task.cancel()` for that. To keep waiting, call `wait()` again, also
  with a new `Task(id, transport)` in another process.

### asyncio

`AsyncTES` and `AsyncTask` are the TES client and task for `asyncio` apps. They have the
same methods as `TES` and `Task`, take the same arguments and give the same results
(`TesTask`, `ListTasksResponse`, `TesState`), but each method returns an awaitable:

```python
import asyncio

from ga4gh_sdk import AsyncTES, Configuration, TesState


async def main():
    tes = await AsyncTES.connect(Configuration("http://localhost:8000/ga4gh/tes/v1"))
    task = await tes.create({"executors": [{"image": "alpine", "command": ["echo", "hello"]}]})
    if await task.status() is TesState.QUEUED:
        await task.cancel()
    details, page = await asyncio.gather(tes.get("FULL", task.id), tes.list())
    print(details.to_dict(), [listed.id for listed in page.tasks])


asyncio.run(main())
```

- The built-in `AsyncTES` methods check the service info before their first TES
  request. `AsyncTES(config)` doesn't contact the server: its first method call
  checks the service, once for concurrent calls. If the check fails, the
  calls that waited for it raise its `RuntimeError`, and a later call tries again.
  `await AsyncTES.connect(config)` checks it right away and gives the
  client. On a subclass, `connect()` builds `cls(config, *args, **kwargs)` at once, in
  the caller's thread and context, and gives it once the check is done. A
  subclass's `__init__` can send its own requests before that check completes.
- `AsyncTES.create()` gives an `AsyncTask`; `AsyncTask(id, transport)` addresses an
  existing task, like `Task`. `config`, `transport` and `id` are plain properties.
- `await task.wait(...)` waits for a task like `Task.wait()`, with the same arguments,
  results and errors. Cancelling the awaiting coroutine, for example with
  `asyncio.wait_for()`, stops polling; the task on the server goes on. Between polls, a
  pending wait sleeps on the runtime without a call thread (see below); it takes one
  only for each request. So an app can wait for many more tasks than there are call
  threads, and other async calls, including `cancel()`, can run while waits sleep.
  They may still queue if polls or other requests occupy all 256 call threads.
  The `timeout` also holds while a request waits for a call thread: if the time runs
  out before the first poll, `WaitTimeoutError` has `last_state` `None`.
- The requests run on the runtime of the sync API without the GIL, so they don't block
  the event loop, and several of them run at the same time. Because the SDK's futures
  aren't `Send` yet, each active request takes a thread of a pool of its own: up to 256
  requests run at once. A wait releases its slot between requests. Further calls wait
  for a slot without occupying a pool thread;
  cancelling a waiting call prevents it from starting. This limits concurrent calls,
  not the number of futures an app can schedule.
- The methods return `asyncio.Future`s of the running event loop, so call them from a
  coroutine or a callback of the loop; outside of one, they raise `RuntimeError`.
- Cancelling an awaitable, for example with `asyncio.wait_for()` or
  `asyncio.Task.cancel()`, returns at once and drops its request: the connection is
  closed. Whether the server already acted on a request that was sent is unknown then.
- Invalid arguments raise `ValueError` (or `OSError` for task files) when the method is
  called; failed requests and invalid responses raise `RuntimeError` when awaited.
- `transport` gives a `Transport` for further endpoints. Its methods are synchronous:
  they release the GIL but block the event loop while a request runs, so run them with
  `await asyncio.to_thread(...)` in a coroutine. There is no async `Transport` yet.

### Type hints

The package ships type stubs (`ga4gh_sdk.pyi`, with a `py.typed` marker), so editors and
type checkers such as mypy see every class and method. Their docstrings form the
[Python API reference](api.md). Where Python exposes a runtime docstring for a class,
method or property, `help()` shows the same text. Descriptions of attributes and enum
members are available in the API reference. `tests/test_stubs.py` checks stub coverage
and the docstrings shared with the runtime module.

## Using WES

`WES` is a client for a Workflow Execution Service (WES 1.1). Like `TES`, it takes run
requests as `dict`s, and workflow files as `bytes` or paths:

```python
from pathlib import Path
from ga4gh_sdk import Configuration, WES, WesState

wes = WES(Configuration("https://your-wes.example/ga4gh/wes/v1"))

run = wes.run(
    {
        "workflow_type": "CWL",
        "workflow_type_version": "v1.2",
        "workflow_url": "main.cwl",
        "workflow_params": {"message": "hello"},
        "tags": {"project": "demo"},
    },
    attachments={"main.cwl": Path("main.cwl"), "tools/echo.cwl": b"cwlVersion: v1.2\n..."},
)
print(run.id)

if run.status() is WesState.RUNNING:
    run.cancel()

details = wes.get(run.id)  # or run.log()
print(details.state, details.outputs, details.to_dict())

page = wes.list(page_size=50)
for summary in page.runs:
    print(summary.run_id, summary.state)
more = wes.list(page_token=page.next_page_token)

tasks = run.tasks(page_size=10)
for task in tasks.task_logs:
    print(task.id, task.name, task.exit_code)
print(run.task(tasks.task_logs[0].id).stderr)
```

- `WES(config)` reads the service info and raises `RuntimeError` if the service isn't
  reachable or isn't a WES.
- `WES.run(request, attachments=None)` starts a run and returns a `Run`. `request` is a
  `dict` (or other mapping), a `RunRequest`, or the path of a JSON file (`str` or
  `os.PathLike`); as for `TES.create()`, a `str` is always a path, so pass JSON text as
  `RunRequest.from_json(text)`. `workflow_type`, `workflow_type_version`, `workflow_url`
  and `workflow_params` are required; `workflow_params` must be a JSON object.
  The request goes to the server as the fields of the WES `RunRequest` form. Fields
  that the WES models don't know, such as a server's extension fields, go as further
  form parts: strings as they are, other values as JSON. A `workflow_attachment` field
  raises `ValueError` before a request; pass files with `attachments` instead.
- `attachments` maps filenames to contents, as `bytes` (or `bytearray`) or as the path of
  a file (`os.PathLike`, such as `pathlib.Path`), which is streamed rather than read into
  memory. A list of `(filename, content)` pairs works too. Filenames are relative paths
  with `/` separators, such as `tools/echo.cwl`; absolute paths, `..`, backslashes,
  colons and repeated filenames raise `ValueError` before a request. Refer to an
  attachment in `workflow_url` by its filename. The upload and the server's answer must
  finish within the `submission` limit of the configuration, 300 seconds by default
  (see [Timeouts](#timeouts)).
- `Run` addresses a run on the server by its `id`. `Run.status()` returns a `WesState`,
  `Run.cancel()` cancels the run and returns `None`, and `Run.log()` returns a `RunLog`.
  `Run.tasks(page_size=None, page_token=None)` returns a `TaskListResponse` with
  `task_logs` (a list of `TaskLog`) and `next_page_token`; `Run.task(task_id)` returns one
  `TaskLog`. The task endpoints are new in WES 1.1.
- `WES.get(id)` returns a `RunLog`, like `Run(id, wes.transport).log()`.
- `WES.list(page_size=None, page_token=None)` returns a `RunListResponse` with `runs` (a
  list of `RunSummary`) and `next_page_token`. A bare array of runs, as WES 0.2.0 servers
  (such as the GA4GH Starter Kit) send it, becomes a page without a token.
- Errors: invalid requests, attachments and arguments (such as an empty ID, `.` or
  `..`) raise `ValueError`; request or attachment files that are missing or unreadable
  raise an `OSError` with the path, such as `FileNotFoundError`. Failed requests and responses that don't fit the WES models raise `RuntimeError`. If
  starting a run fails after submission, the error may mean the server started the run
  but its acknowledgement was lost or malformed; do not retry automatically.

`RunRequest` holds a run request, like `TesTask` holds a task: build one with
`RunRequest(request)` from a `dict` or JSON text, or with `RunRequest.from_dict(d)`,
`RunRequest.from_json(text)` or `RunRequest.from_file(path)`. Unlike `WES.run()`, which
reads a `str` as a path, `RunRequest(text)` parses a `str` as JSON. Its fields are properties:
`workflow_type`, `workflow_type_version`, `workflow_url`, `workflow_params`, `tags`,
`workflow_engine`, `workflow_engine_version` and `workflow_engine_parameters`. Requests
can be pickled and copied.

The results are typed objects with properties, and keep the JSON that the server sent,
including fields that the WES models don't know: `to_dict()` returns it as a new `dict`
and `json()` as JSON text.

- `RunLog`: `run_id`, `request` (a `RunRequest`, or `None`), `state`, `run_log`,
  `task_logs_url`, `task_logs` and `outputs`.
- `RunSummary`: `run_id`, `state`, `start_time`, `end_time` and `tags`.
- `TaskLog`: `id`, `name`, `cmd`, `start_time`, `end_time`, `stdout`, `stderr`,
  `exit_code`, `system_logs` and `tes_uri`.

Missing fields are `None`, except `state`, which is `WesState.UNKNOWN` then. A state
that WES 1.1 does not define also reads as `WesState.UNKNOWN`; `to_dict()` keeps
the server's original value. Nested values, such as `run_log`, come as `dict`s
and `list`s. `WesState` is a `str` enum of the
WES states (`UNKNOWN`, `QUEUED`, `INITIALIZING`, `RUNNING`, `PAUSED`, `COMPLETE`,
`EXECUTOR_ERROR`, `SYSTEM_ERROR`, `CANCELED`, `CANCELING`, `PREEMPTED`) that works like
`TesState`, but is a separate class.

To read a WES section of `~/.ga4gh-cli/config.json`, use
`config.from_file(ServiceType.WES)`.

The checked-in [WES example](examples/wes_run.py) uploads a workflow file, polls the
run and prints its details. Run it from `python/` against a WES service:

```sh
python examples/wes_run.py https://your-wes.example/ga4gh/wes/v1 main.cwl CWL v1.2
```

The Python test suite runs this same file against a mock service.

## Runnable example

After installing the bindings with `maturin develop`, run the checked-in
[Python script](tests/example.py) from `python/` with Funnel and Docker running:

```sh
python tests/example.py
```

The output depends on server timing, for example:

```text
TASK ID: <task-id>
STATE:   COMPLETE
TASK:    {'id': '<task-id>', 'state': 'COMPLETE', ...}
```

The ID, state, and number of listed tasks depend on the server and timing.
The script creates a task from a Python `dict` and also works when invoked
from the repository root. Set `GA4GH_TES_URL` to use another TES API root.
CI runs this exact script against a mock service and checks the submitted task body.

## Using DRS

`DRS` is a client for a Data Repository Service (DRS 1.4). It reads object metadata and
access URLs, one at a time or in bulk. It never downloads object bytes:

```python
from ga4gh_sdk import Configuration, DRS, PendingResolution

drs = DRS(Configuration("https://your-drs.example/ga4gh/drs/v1"))

obj = drs.get_object("my-object-id")
print(obj.id, obj.size, obj.checksums)
for method in obj.access_methods or []:
    print(method["type"], method.get("access_id"))

access = drs.get_access_url("my-object-id", "my-access-id")
# Fetch the bytes from access.url with access.headers; don't log signed URLs.

# The server may still be preparing an answer (202 Accepted):
answer = drs.get_object_once("my-object-id")
if isinstance(answer, PendingResolution):
    print("ask again in", answer.retry_after, "seconds")
obj = drs.resolve_object("my-object-id", timeout=120, max_attempts=10)

report = drs.get_bulk_objects(["id-1", "id-2"])
for outcome in report.outcomes:
    if outcome.is_success:
        print(outcome.object_id, outcome.resolved[0].size)
    else:
        print(outcome.object_id, outcome.failure_codes, outcome.pending, outcome.errors)
urls = drs.get_bulk_access_urls({"id-1": "my-access-id"})
```

The checked-in [DRS example](examples/drs_read.py) reads one object without
printing any access URL or header. Run it from `python/` after installing the
bindings:

```sh
python examples/drs_read.py https://your-drs.example/ga4gh/drs/v1 my-object-id
```

The Python test suite runs this file against a mock DRS service.

- `DRS(config)` reads the service info and raises `RuntimeError` if the service isn't
  reachable or isn't a DRS.
- `DRS.get_object(object_id)` returns a `DrsObject`. `DRS.get_access_url(object_id,
  access_id)` returns an `AccessURL`; `access_id` is the `access_id` of one of the
  object's `access_methods`. IDs are sent as one URL path segment each. The
  `get_object_raw()` and `get_access_url_raw()` variants return the complete JSON
  object as a `dict` without applying the generated models.
- A DRS server can answer `202 Accepted` with a `Retry-After` header while it prepares
  an object or URL. `get_object()` and `get_access_url()` then raise `RuntimeError`.
  `get_object_once()` and `get_access_url_once()` send one request and return a
  `PendingResolution` instead, with `retry_after` (seconds), `endpoint` and `api_root`
  (without credentials). `resolve_object()` and `resolve_access_url()` wait and ask
  again as the server says, up to `max_attempts` requests (default 5) and `timeout`
  seconds in all (default 60), then raise `RuntimeError`.
- `DRS.get_bulk_objects(ids, passports=None, policy=None, timeout=60.0)` asks for several
  objects with `POST objects`; `DRS.get_bulk_access_urls(pairs, ...)` asks for access
  URLs with `POST objects/access`. `pairs` maps object IDs to access IDs, or is a list of
  `(object_id, access_id)` pairs, with one access ID per object per call. Repeated IDs
  are asked for once. `passports` is a list of GA4GH Passport tokens to send in the
  request body. Both calls return a `BulkReport` with one `BulkOutcome` per distinct ID
  (or pair), sorted by ID, and `diagnostics` for problems with the server's answer that
  belong to no ID. `dialects` names the reply shapes seen across the call:
  `standard` and, for object lookups, `gen3`.
- The typed bulk calls validate resolved entries against the generated models. The
  `get_bulk_objects_raw()` and `get_bulk_access_urls_raw()` variants return complete
  JSON `dict`s in `outcome.resolved` while still correlating IDs and reporting
  failures. Use `get_bulk_objects_raw()` for Gen3 objects with
  `created_time: null`; the typed call records those entries as errors.
- A `BulkOutcome` has `object_id`, `access_id`, `resolved` (the `DrsObject`s or
  `BulkAccessURL`s that the server returned for the ID), `failure_codes` (such as
  `[404]`), `pending` (a `PendingResolution` if the server is still preparing the
  answer), `errors` and `is_success` (exactly one result and nothing else). Failures of
  single IDs and of requests are reported in the outcomes, not raised. For a pending
  outcome, call the bulk method again for its IDs; its `endpoint` is the bulk endpoint.
- `BulkPolicy(chunk_size=100, advertised_limit=None, concurrency=4, max_requests=1000,
  max_split_depth=8, max_attempts=1, initial_delay=0.2, max_delay=10.0)` limits a bulk
  call: IDs per request, parallel requests, requests in all, halvings of a request that
  the server rejects as too large (413), and retries of network errors, 429 and 503.
  `policy.with_service_info(info)` also keeps to the `maxBulkRequestLength` of the
  service info, for example `json.loads(drs.transport.get("service-info"))`.
- Errors: invalid IDs (empty, `.` or `..`), timeouts, attempt counts, bulk inputs and
  policies raise `ValueError` before a request. Failed requests and responses that don't
  fit the DRS models raise `RuntimeError`; model error messages name missing fields
  without quoting response values, as those may be credentials.
- The waiting calls block for up to `timeout` seconds without the GIL; Ctrl+C takes
  effect after they return.

`DrsResolver` turns hostname-based DRS URIs (`drs://<host>/<object-id>`) into an
`AccessPlan`: the access method to use, its `url` and `headers` (a list of `(name,
value)` pairs, unlike the `"Name: value"` strings of `AccessURL`), and its `region`:

```python
from ga4gh_sdk import Configuration, DrsResolver, DrsUri, Transport

resolver = DrsResolver().with_service(
    "drs.example.org", Transport(Configuration("https://drs.example.org/ga4gh/drs/v1"))
)
plan = resolver.access_plan("drs://drs.example.org/my-object-id", protocols=["https", "s3"])
print(plan.method, plan.region)  # use plan.url and plan.headers to fetch the bytes

uri = DrsUri("drs://drs.example.org/my-object-id")
print(uri.authority, uri.object_id, uri.default_api_root())
```

- `with_service(authority, transport)` asks the DRS service of `transport` for URIs with
  that host, using the transport's API root and settings. Other hosts are asked
  anonymously at `https://<host>/ga4gh/drs/v1`; settings are never sent to them.
  Add services before sharing a resolver between threads: while another thread plans
  access with it, `with_service()` raises `RuntimeError`.
- `access_plan(uri, protocols=None, regions=None, method_index=None, timeout=60.0,
  max_attempts=5)` reads the object, picks an available access method (by `protocols`
  and `regions`, in order of preference, or the one at `method_index`), and reads its
  access URL if the method has none. It waits while the server prepares an answer, as
  `resolve_object()` does. `access_plan_once()` sends each request once and returns a
  `PendingResolution` instead.
- Compact identifiers (`drs://prefix:accession`) are not supported; they and malformed
  URIs raise `ValueError`. No usable access method raises `RuntimeError`.

The results are typed objects with properties, and `DrsObject`, `AccessURL` and
`BulkAccessURL` keep the JSON that the server sent, including fields that the DRS models
don't know: `to_dict()` returns it as a new `dict` and `json()` as JSON text.

- `DrsObject`: `id`, `name`, `self_uri`, `size`, `created_time`, `updated_time`,
  `version`, `mime_type`, `checksums`, `access_methods`, `contents`, `description` and
  `aliases`. Nested values, such as `access_methods`, come as `dict`s and `list`s.
- `AccessURL`: `url` and `headers` (a list of `"Name: value"` strings).
- `BulkAccessURL`: `drs_object_id`, `drs_access_id`, `url` and `headers`.

Access URLs and headers may hold credentials, such as signatures or bearer tokens. The
`repr()` of `AccessURL`, `BulkAccessURL`, `BulkOutcome` and `AccessPlan` doesn't show
them.

To read a DRS section of `~/.ga4gh-cli/config.json`, use
`config.from_file(ServiceType.DRS)`. The Rust methods behind these classes are
listed in the [usage guide](../docs/usage.md#drs); `DRS::resolve_reference`, which
resumes from a stored reference, is not bound yet.

## Using TRS

`TRS` is a client for a Tool Registry Service (TRS 2.0.1 and 2.0.2), such as WorkflowHub
or Dockstore. It reads tools, their versions, descriptors and files through the Rust TRS
client, so it checks IDs, versions and filters as the Rust SDK and the CLI do:

```python
from ga4gh_sdk import TRS, Configuration

trs = TRS(Configuration("https://workflowhub.eu/ga4gh/trs/v2"))
print(trs.api_version, trs.version_source)  # 2.0.1 declared

page = trs.list_tools(tool_class="Workflow", limit=10)
for tool in page.tools:
    print(tool.id, tool.name, [version.id for version in tool.versions])
if page.next_page:
    page = trs.next_tools_page(page.next_page)

version = trs.get_version("26", "1")
print(version.name, version.descriptor_type)

descriptor = trs.get_descriptor("26", "1", "CWL")  # JSON: content, url, checksum
plain = trs.get_descriptor("26", "1", "PLAIN_CWL")  # the bare file, as content
other = trs.get_descriptor("26", "1", "CWL", relative_path="ro-crate-metadata.json")

for file in trs.list_files("26", "1", "CWL"):
    print(file.file_type, file.path)
archive = trs.get_files_zip("26", "1", "CWL")  # bytes, at most 64 MiB by default
```

The checked-in [TRS example](examples/trs_read.py) reads a version, its descriptor and its
file list. Run it from `python/`:

```sh
python examples/trs_read.py https://workflowhub.eu/ga4gh/trs/v2 26 1 CWL
```

The Python test suite runs this file against a mock TRS.

- `TRS(config, *, api_version="auto", tag_filter="auto", discovery=True)` reads the service
  info and raises `RuntimeError` if the service isn't reachable or isn't a TRS. It reads
  responses by the TRS version that the service declares:
  - `api_version="auto"` uses 2.0.1 or 2.0.2 as declared. A service that declares another
    version, or none, is read as 2.0.1, and `version_source` is `"baseline"`: the SDK
    hasn't checked that the service works with that.
  - `api_version="strict"` raises `RuntimeError` for such a service instead.
  - `api_version="2.0.1"` or `"2.0.2"` reads responses by that version, whatever the
    service declares.
  - `discovery=False` sends no service info request; it needs `api_version="2.0.1"` or
    `"2.0.2"`, and doesn't check that the service is a TRS.
  - `tag_filter="enabled"` or `"disabled"` says whether the server supports the `tags`
    filter of `list_tools()`, whatever its TRS version says. Use it only if you know
    the server.
  Invalid options raise `ValueError` before a request.
- `api_version` is the TRS version that responses are read with, `declared_version` the
  version that the service info declares (`None` without discovery), and `version_source`
  where the choice comes from: `"declared"`, `"caller"` or `"baseline"`. `tag_filter` is
  `"specified"` (TRS 2.0.2) or `"caller_enabled"` if `list_tools(tags=...)` may be sent;
  otherwise it is `"not_specified"`, `"caller_disabled"` or `"unknown"`.
  `discovered_service_info` is the service info as a `dict`; `service_info()` reads it again.
- `TRS.list_tools(*, id=None, alias=None, tool_class=None, descriptor_type=None,
  registry=None, organization=None, name=None, toolname=None, description=None,
  author=None, checker=None, tags=None, offset=None, limit=None)` returns a `ToolPage`. The
  filters are keyword-only, and unset filters are not sent. `limit` must be between 1 and
  2147483647, else it raises `ValueError`. `tags` is a list of tags (TRS
  2.0.2); they are sent as one comma-separated value, so a tag that is empty or contains a
  comma raises `ValueError`, as do tags for a server whose `tag_filter` doesn't allow them.
  Requested filters are never dropped silently.
- A `ToolPage` has `tools` (a list of `Tool`) and the TRS paging headers: `next_page`,
  `last_page`, `self_link`, `current_offset` and `current_limit` (`str`s, or `None` if the
  server didn't send them; a repeated header gives its first value);
  `headers()` returns all response headers as a `dict`, by lowercase name, with repeated
  headers joined by `", "` and headers that aren't text left out. They can hold cookies,
  so don't log them.
  `TRS.next_tools_page(page.next_page)` gets the next page. It follows only URLs of the
  tools endpoint of the client's API root, and raises `RuntimeError` for others before a
  request, so credentials never go to another server.
- `TRS.get_tool(id)` returns a `Tool`, `TRS.list_versions(id)` a list of `ToolVersion`s and
  `TRS.get_version(id, version_id)` one `ToolVersion`. Some registries, such as Dockstore,
  take the version's `name` as `version_id`.
- `TRS.get_descriptor(id, version_id, descriptor_type, relative_path=None)` returns the
  primary descriptor, or the file at `relative_path` below it, as a `FileWrapper`.
  `descriptor_type` is a TRS descriptor type such as `"CWL"`, `"WDL"`, `"NFL"`, `"GALAXY"`
  or `"SMK"`, or the same with `PLAIN_`, for which the server sends the bare file; it
  comes as a `FileWrapper` with only `content` set. Types are sent as given, also those
  that TRS doesn't define, so use the spec's uppercase names.
- `TRS.list_tests(id, version_id, descriptor_type)` returns the test parameter files as
  `FileWrapper`s; for `PLAIN_` types, a bare test file comes as one `FileWrapper`.
  `TRS.get_containerfiles(id, version_id)` returns the container specifications, such as
  Dockerfiles, as `FileWrapper`s.
- `TRS.list_files(id, version_id, descriptor_type)` returns the version's files as
  `ToolFile`s with `path` and `file_type`. `TRS.get_files_zip(id, version_id,
  descriptor_type, limit=None)` downloads them as one ZIP archive and returns it as
  `bytes`; it reads at most `limit` bytes into memory (`None`: 64 MiB), and a `limit`
  below 1 raises `ValueError`. Both take descriptor types without `PLAIN_`, such as
  `"CWL"`. A larger archive, or a response
  that isn't a ZIP archive (such as the JSON file list of a registry that ignores
  `format=zip`), raises `RuntimeError`. The archive isn't extracted or checked further.
- `TRS.list_tool_classes()` returns the registry's tool classes as `dict`s.
- Credentials set on the configuration (see [Authentication](#authentication)) go with
  the service info request and every TRS request, including `next_tools_page()`, which
  only follows URLs at the client's API root.
- IDs, version IDs and relative paths are sent unchanged, as one percent-encoded URL path
  segment each, so IDs such as Dockstore's `#workflow/github.com/org/repo` work. Empty
  values, `.` and `..` raise `ValueError` before a request.
- Errors: failed requests, such as a missing tool (`404`), and responses that don't fit the
  TRS models raise `RuntimeError`; the message has the HTTP status, not the server's
  response body. A version's
  `description` (TRS 2.0.2) that isn't a string is kept in the JSON, and the
  `description` property is `None` then.

The results are typed objects with properties. They hold the JSON of the Rust SDK's TRS
models, including fields that those models don't know: `to_dict()` returns it as a new
`dict` and `json()` as JSON text. Fields of the TRS models that the server sent as `null`
are left out.

- `Tool`: `id`, `url`, `aliases`, `organization`, `name`, `toolclass` (a `dict`),
  `description`, `meta_version`, `has_checker`, `checker_url` and `versions` (a list of
  `ToolVersion`).
- `ToolVersion`: `id`, `url`, `name`, `author`, `description`, `is_production`, `images`,
  `descriptor_type` (a list of `str`), `descriptor_type_version`, `containerfile`,
  `meta_version`, `verified`, `verified_source`, `signed` and `included_apps`.
- `FileWrapper`: `content`, `url`, `checksum` and `image_type`. Its `repr()` shows the
  length of `content`, not the content.
- `ToolFile`: `path`, `file_type` (as the server sent it, such as `"PRIMARY_DESCRIPTOR"`)
  and `checksum`.

Nested values, such as `images` and `checksum`, come as `dict`s and `list`s. To read a TRS
section of `~/.ga4gh-cli/config.json`, use `config.from_file(ServiceType.TRS)`. The
streaming ZIP download (`responses::files_zip`) of the Rust SDK is not bound yet; use
`TRS.get_files_zip()` with a `limit`.

## Using the Service Registry

`ServiceRegistry` is a client for a GA4GH Service Registry (Service Registry 1.0), which
lists GA4GH services and their base URLs. It reads them through the Rust registry client,
as the CLI's `registry` commands do, so a client can find a service's API root instead of
configuring each one:

```python
from ga4gh_sdk import TES, Configuration, ServiceRegistry

registry = ServiceRegistry(Configuration("https://registry.example.org/ga4gh/registry/v1"))
for service in registry.list_services(artifact="tes"):
    print(service.id, service.name, service.url)

for service_type in registry.list_service_types():
    print(service_type["group"], service_type["artifact"], service_type["version"])

service = registry.get_service("org.example.tes")
tes = TES(Configuration(service.url))
```

The checked-in [registry example](examples/registry_list.py) lists the service types and
the services of a registry, optionally of one type. Run it from `python/`:

```sh
python examples/registry_list.py https://registry.example.org/ga4gh/registry/v1 --type tes
```

The Python test suite runs this file against a mock registry. The registry controls the
values that the example prints, so it escapes control characters, such as terminal escape
sequences, before printing them; do the same when you show registry values in a
terminal.

- `ServiceRegistry(config)` builds a client for the registry whose API root is
  `config`'s base path, such as `https://host/ga4gh/registry/v1`. It sends no request.
- `ServiceRegistry.list_services(*, artifact=None)` returns the registry's services as
  `ExternalService`s, in the registry's order. With `artifact`, such as `"tes"`, it returns
  only the services whose type has that artifact, ignoring its case, as
  `ga4gh-cli registry list --type` does. The registry has no such filter: it sends all
  services, and the client filters them. An empty `artifact` raises `ValueError` before
  a request.
- `ServiceRegistry.get_service(id)` returns one service. The ID is sent as one
  percent-encoded URL path segment; an empty ID, `.` and `..` raise `ValueError` before a
  request.
- `ServiceRegistry.list_service_types()` returns the distinct types of the registry's
  services as `dict`s with `group`, `artifact` and `version`, and
  `ServiceRegistry.service_info()` the service info of the registry itself as a `dict`.
- `config` is the client's configuration and `transport` a `Transport` with it, for
  further endpoints of a registry implementation.
- Reads send no token unless the configuration has one (see
  [Authentication](#authentication)); a registry may still require one.
- A service's `url` is data from the registry and is not checked. Use registries you
  trust, and check the scheme and host of a discovered URL before you configure
  credentials for it.
- Errors: failed requests, such as a missing service (`404`) or a wrong API root, and
  responses that don't fit the Service Registry models, such as a service without `url`,
  raise `RuntimeError`. The message has the HTTP status, not the server's response
  body.

An `ExternalService` has the fields of the specification: `id`, `name`, `type` (a `dict`
with `group`, `artifact` and `version`), `description`, `organization` (a `dict` with
`name` and `url`), `contact_url`, `documentation_url`, `created_at`, `updated_at`,
`environment`, `version` and `url`, the service's base URL. `artifact` is a shortcut for
`type["artifact"]`, as the registry sent it. A service holds the JSON of the Rust SDK's
model, including
fields that the specification doesn't define, also inside `type` and `organization`:
`to_dict()` returns it as a new `dict` and `json()` as JSON text. Fields of the model that
the registry sent as `null` are left out. To read a `REGISTRY` section of
`~/.ga4gh-cli/config.json`, use `config.from_file(ServiceType.REGISTRY)`.

## Extending the bindings

The bindings are meant as a base for clients of services that add endpoints or
fields to the GA4GH APIs. `Configuration`, `ServiceInfo`, `Transport`, `TES`,
`Task`, `TesTask`, `ListTasksParams`, and `ListTasksResponse` can be subclassed,
as can `WES`, `Run`, `RunRequest`, `RunLog`, `RunSummary`, `RunListResponse`,
`TaskLog`, and `TaskListResponse`.
`ServiceType`, `TesState`, and `WesState` are enums and are not subclassable.

The base classes initialize in `__new__`. A subclass that needs extra
constructor arguments can define `__init__` and call `super().__init__()`
without arguments. For `TES` and `WES`, service-info discovery happens before the
subclass's `__init__`, so those extra arguments cannot change its first
request. A subclass without its own `__init__` accepts only the base arguments.

`DRS`, `DrsResolver`, `BulkPolicy` and `DrsUri` can be subclassed too. Like `TES`,
`DRS` reads the service info before a subclass's `__init__` runs.
`DrsResolver.with_service()` returns the resolver itself, so it keeps its subclass. The
result classes (`DrsObject`, `AccessURL`, `BulkAccessURL`, `PendingResolution`,
`BulkOutcome`, `BulkReport` and `AccessPlan`) allow subclasses as well, for Rust crates
that extend them, but the clients return instances of the base classes.

`TRS` can be subclassed in the same way; it reads the service info, unless
`discovery=False`, before a subclass's `__init__` runs. Its keyword arguments
(`api_version`, `tag_filter` and `discovery`) are taken by the base class; a subclass's
`__init__` receives them too. The result classes (`Tool`, `ToolVersion`, `FileWrapper`,
`ToolFile` and `ToolPage`) allow subclasses for Rust crates, like those of DRS.

`ServiceRegistry` can be subclassed too; it sends no request before a subclass's
`__init__` runs, and its `transport` reaches further endpoints of a registry
implementation. `ExternalService` allows subclasses for Rust crates, like the TRS results.

### Further endpoints

`Transport` sends requests below the configured API root and returns the
response body as text. `TES` and `Task` expose their `.transport`, so a
subclass reuses the client's configuration. The checked-in
[extension example](examples/tes_extension.py) adds a service-specific
`provenance` endpoint, encodes the task ID as one URL path segment, and parses
the response as JSON. Run it from `python/` against a TES service that provides
that extra endpoint:

```sh
python examples/tes_extension.py https://your-server.example/ga4gh/tes/v1 task-id
```

The Python test suite runs this same file against a mock service.

The methods are `get(endpoint, params=None)`, `post(endpoint, data=None, params=None)`,
`put(endpoint, data, params=None)`, `delete(endpoint, params=None)` and
`post_multipart(endpoint, fields=None, files=None, params=None)`:

- `endpoint` is relative to the API root, for example `tasks/123`. Encode IDs that you
  put into it yourself, for example with `urllib.parse.quote(task_id, safe="")`.
- `data` is any object that `json.dumps` accepts. A `str` is taken as JSON text, so
  pass `json.dumps(text)` to send a JSON string.
- `params` holds query parameters, as a `dict` or a JSON object string. Values are
  strings, numbers, booleans or lists of these; a list repeats the parameter
  (`{"tag_key": ["a", "b"]}` gives `tag_key=a&tag_key=b`), and `None` or an empty
  list leaves it out. Keys are sorted. Keys and values are form encoded (a space
  becomes `+`), as in the Rust SDK, and are appended after a query already in
  `endpoint`.
  - Other values, such as a `dict`, a nested list or `None` inside a list, raise
    `ValueError` before a request is sent.
  - **Behavior change:** earlier versions left out `None` list items. Remove them
    yourself, keeping `tag_key` and `tag_value` items aligned, since TES pairs them
    by position.
- `fields` is a list of `(name, value)` text parts; `files` is a list of
  `(name, filename, content)` or `(name, filename, content, content_type)` tuples, with
  `content` as `bytes`. Names may repeat, as for WES `workflow_attachment`.
  This illustrates the multipart API; to start a WES run, use
  [`WES.run()`](#using-wes) instead:

```python
from pathlib import Path
from ga4gh_sdk import Configuration, Transport

transport = Transport(Configuration("https://your-wes.example/ga4gh/wes/v1"))
transport.post_multipart(
    "runs",
    fields=[("workflow_type", "CWL"), ("workflow_type_version", "v1.2")],
    files=[("workflow_attachment", "main.cwl", Path("main.cwl").read_bytes())],
)
```

A failed request raises `RuntimeError`; invalid values raise `ValueError`, and arguments
of the wrong type (for example a `dict` for `fields`) raise `TypeError`.

### Fields the models don't know

`TES.get()` and the tasks of `TES.list()` are `TesTask` objects. Besides their typed
fields, they keep the task's JSON as the server sent it, including fields that the TES
models don't know: `task.json()` returns it as JSON text (object keys may come in another
order), `task.to_dict()` as a `dict`. `TES.create()` sends such fields as given, too.
`TesTask` was called `PyTesTask` before; the old name still works.

### Listing tasks

`ListTasksParams` takes the filters of the TES `ListTasks` request as keyword arguments:

```python
from ga4gh_sdk import ListTasksParams

params = ListTasksParams(state="running", tag_key=["project"], tag_value=["demo"], page_size=50)
page = tes.list(params)
for task in page.tasks:
    print(task.id, task.state)
next_page = tes.list(ListTasksParams(page_token=page.next_page_token))
```

`state` accepts a `TesState` or any TES state name in any case, and raises `ValueError`
for others; the `state` property returns a `TesState`.
`view` accepts `"MINIMAL"`, `"BASIC"` or `"FULL"` in any case; the property and
request use the uppercase TES spelling. Invalid views raise `ValueError` before a request.

### Rust crates

The `ga4gh` crate in this directory builds as a Python module and as a Rust library. A
PyO3 crate (same PyO3 version) can depend on it and extend the classes in Rust, for
example with `#[pyclass(extends = PyTES)]`. Existing extension crates need to update
their direct `pyo3` dependency to `0.30.1` (and `pyo3-async-runtimes` to `0.30.0` if
used) when updating `ga4gh`. Migrate removed PyO3 APIs such as `PyObject`,
`Python::with_gil`, and `Bound::downcast` to `Py<PyAny>`, `Python::attach`, and
`Bound::cast`, respectively; see the [PyO3 migration guide](https://pyo3.rs/v0.30.1/migration).
The `inner` field of each client and handle class holds the
library type (for `PyAsyncTES`, a `LazyTES` that connects on first use); result classes
have accessors instead (see [Result classes](#result-classes)).
Read the state of a library client through its accessors, such as
`self.inner.transport()` and `self.inner.configuration()` of `PyTES`: its
fields, and those of `Discovered` and `Transport`, are private (see the
[replacements](../docs/state_ownership.md#migration)). The Python getters,
such as `TES.config` and `TES.transport`, don't change:

```rust
// Before: read the former public field
let transport = self.inner.transport.clone();
// After
let transport = self.inner.transport().clone();
let root = &self.inner.configuration().base_path;
```

The TES calls that the sync and the async classes share are public functions in `clients::tes`, such as
`get_task()` and `task_status()`; an async extension method can run them with
`clients::tes_async::spawn_io` inside `clients::tes_async::future_into_py`, as
`clients::tes_async` does.
The extension module gets its own copies of the base classes,
which don't mix with those of the `ga4gh_sdk` module: a `ga4gh_sdk.Configuration` can't be passed
to it. So register every base class that its users need
(`m.add_class::<PyConfiguration>()` and so on, and `m.add("TesState",
tes_state_type(py)?)` for the state enum) in the extension module, and import everything
from there. The default feature `extension-module` builds the Python module; a dependent
crate can turn it off with `default-features = false` and enable it in its own features
instead.

`clients::tes::register(py, m)` registers all TES classes at once: the sync and the async
ones, the `PyTesTask` alias, the `TesState` enum and `WaitTimeoutError`. Use it instead of
adding these one by one; `m.add_class` and `tes_state_type` remain for an extension module
that needs only some of them.
The DRS classes (`PyDRS`, `PyDrsResolver` and so on, in `clients::drs`) follow the same
pattern; `clients::drs::register(py, m)` registers all of them.
The WES classes (`PyWES`, `PyRun` and so on, in `clients::wes`) follow the same pattern;
`clients::wes::register(py, m)` registers all of them, with the `WesState` enum.
The TRS classes (`PyTRS`, `PyTool` and so on, in `clients::trs`) follow it too;
`clients::trs::register(py, m)` registers all of them. For Rust code, `PyTRS::new(config)`
builds a client with the default options and `PyTRS::with_options(config, options,
discovery)` one with `TrsOptions`; its `inner` field holds the library's `TRS`.
`PyToolPage` keeps the response's `HeaderMap` in `headers`.
The Service Registry classes (`PyServiceRegistry` and `PyExternalService`, in
`clients::registry`) follow it as well; `clients::registry::register(py, m)` registers
both. `PyServiceRegistry::new(config)` builds a client without a request; its `inner`
field holds the library's `ServiceRegistry`.

`PyAsyncTES` keeps its state in its `transport` field:

- The first call connects the `LazyTES` with that transport, so the service check and all
  built-in calls use it. The `config` getter gives `transport.configuration()`.
- `PyAsyncTES::with_transport(transport)` builds a client with a given transport, for
  example one from `Transport::with_client`. Don't replace `transport` on a client that
  may be connected: a connected client keeps the transport it connected with.
- `PyAsyncTES::connection()` gives the `LazyTES` and the transport, for a call to move to
  `spawn_io`; `clients::tes_async::connected(tes, transport)` gives the connected client.
- The public `config` field is a copy of the configuration that the client was built
  with. The SDK doesn't read it, so changing it has no effect.

Migration: earlier versions connected a new `TES` from the `config` field, and
`connected()` took a `Configuration`. Pass the transport to `connected()`, and change the
client's configuration or HTTP client through `with_transport` instead of `config`.

#### Result classes

The result classes that keep JSON describe one JSON value: `PyTesTask`,
`PyTesListTasksResponse`, `PyRunRequest`, `PyRunLog`, `PyTaskLog`, `PyRunSummary`,
`PyRunListResponse`, `PyTaskListResponse`, `PyDrsObject`, `PyAccessURL`,
`PyBulkAccessURL`, `PyTool`, `PyToolVersion`, `PyFileWrapper`, `PyToolFile` and
`PyExternalService`. Read the
value with `raw()` and its model with `inner()`; the list responses also return their
items with `tasks()`, `runs()` and `task_logs()`. The typed getters, `json()` and
`to_dict()` describe that value, including fields that the models don't know.
For `PyTesTask` and `PyRunRequest`, pickling and the request that `TES.create()`
or `WES.run()` sends also use that value.

The classes have no setters. To change a value, change a copy of `raw()` and build a new
instance: with `from_value` for `PyTesTask` and `PyRunRequest`, and with `from_json` for
the other classes that keep a server's JSON. The TRS classes and `PyExternalService` keep
the JSON of their model, so build them from a changed model with `new`.

```rust
let mut raw = task.raw().clone();
raw["name"] = json!("changed");
let task = PyTesTask::from_value(raw)?;
```

The `inner` and `raw` fields of these classes, and the `tasks`, `runs` and `task_logs`
fields of the list responses, are private. A change to one of them would not change the
others, and the getters, `json()` and the request sent could then disagree. Python code is
not affected. In an extension crate, replace `task.inner` with `task.inner()`, `task.raw` with
`task.raw()`, and `page.tasks` with `page.tasks()`, which returns a copy; replace a struct
literal with the constructors above.

## Documentation

For more information on PyO3, visit the [PyO3 documentation](https://docs.rs/pyo3/latest/pyo3).

## Contributing

Contributions are welcome! Please open an issue or submit a pull request.
