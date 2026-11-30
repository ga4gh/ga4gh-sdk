# Run a local TES task

Use the CLI to submit a task to Funnel, then inspect the task's status.
The task runs a greeting in an Alpine container without external storage.

## Prerequisites

- Install the [CLI](installation.md#download-the-cli).
- Install [Funnel](https://ohsu-comp-bio.github.io/funnel/download/) and Docker.
  The repository's integration suite uses Funnel v0.11.14.
- Clone this repository and run the client commands from its root, so that
  `examples/tes-hello.json` is available.
- Start Docker; Funnel uses it to execute tasks.

## Start the service

Run Funnel in another terminal and leave it running:

```sh
funnel server run --Server.HTTPPort=8000
```

## Configure the client

Create `~/.ga4gh-cli/config.json` with this TES section. If the file already
exists, add or update the section while keeping the other services. Create the
configuration directory if needed:

```sh
mkdir -p ~/.ga4gh-cli
```

Then edit the file:

```json
{
  "TES": {
    "base_path": "http://localhost:8000/ga4gh/tes/v1"
  }
}
```

`base_path` is the full API root, including the service's deployment path.
Check that the endpoint responds:

```sh
ga4gh-cli service-info --service TES
```

The command prints the service's metadata as JSON. If it returns 404, check
the path prefix against the [API-root guide](usage.md#api-root-base_path).

## Submit and inspect a task

From the repository root:

```sh
task_id=$(ga4gh-cli tes create examples/tes-hello.json)
ga4gh-cli tes status "$task_id"
ga4gh-cli tes list
```

Submission returns a task ID. The task may still be queued or running when
you first check; run the status command again to observe completion. Docker
may download the Alpine image on the first run.

For scripts that preserve arbitrary server-provided IDs, use
`ga4gh-cli tes create examples/tes-hello.json --format json` and parse its
`id` field. Text output is intended for ordinary IDs.

For the same task in Python, follow the [Python example](../python/README.md#usage).
The [CLI guide](../cli/README.md#cli-examples) and
[Rust usage guide](usage.md#tes) describe further operations.
