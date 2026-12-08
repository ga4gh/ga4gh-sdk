# GA4GH SDK

[![License](https://img.shields.io/badge/License-Apache_2.0-blue.svg)](LICENSE)
[![Documentation](https://readthedocs.org/projects/ga4gh-sdk/badge/?version=latest)](https://ga4gh-sdk.readthedocs.io/en/latest/)
[![Coverage](https://codecov.io/gh/ga4gh/ga4gh-sdk/graph/badge.svg?branch=main)](https://codecov.io/gh/ga4gh/ga4gh-sdk)

Rust clients, Python bindings and a command-line tool for
[GA4GH](https://ga4gh.org/) API services. Submit and monitor tasks and workflows,
resolve access to data objects, retrieve workflow descriptors and discover services.

Use the same SDK in applications, scripts or a downstream SDK with custom endpoints
and models. Optional native extensions add workflow contracts and Evidence appraisal.

[Documentation](https://ga4gh-sdk.readthedocs.io/en/latest/) ·
[CLI guide](cli/README.md) · [Python guide](python/README.md) ·
[Rust API reference](https://ga4gh-sdk.readthedocs.io/en/latest/rust/ga4gh_sdk/)

## Supported APIs

| API | What you can do |
| --- | --- |
| Task Execution Service (TES) | Submit, inspect, list and cancel tasks; follow their state and collect logs. |
| Workflow Execution Service (WES) | Submit workflows with attachments; inspect, list and cancel runs. |
| Data Repository Service (DRS) | Read object metadata, request access URLs and resolve data references. |
| Tool Registry Service (TRS) | Find tools and workflows; retrieve versions, descriptors and files. |
| Service Info | Read metadata from a configured service. |
| Service Registry | Discover services and service types from a registry. |

All APIs are available in Rust, the CLI and Python, but the operations covered differ
by interface. See the
[interface matrix](docs/usage.md#available-interfaces) for operations and
[API compatibility](docs/api_compatibility.md) for supported contracts and limits.

## Installation

| Interface | Get it | Continue with |
| --- | --- | --- |
| Python | `python -m pip install ga4gh-sdk` in a virtual environment; CPython 3.11+. | [Python setup and usage](python/README.md) |
| CLI | Download a platform archive from [releases](https://github.com/ga4gh/ga4gh-sdk/releases). | [Binary installation](docs/installation.md#download-the-cli) and [CLI guide](cli/README.md) |
| Container | `docker run --rm ghcr.io/ga4gh/ga4gh-cli:0.1.0 --help` | [Container guide](docs/container-image.md) |
| Rust | Add the `ga4gh-lib` Git dependency; import it as `ga4gh_sdk`. | [Rust installation](docs/installation.md#rust-library) and [usage](docs/usage.md#rust-library) |

The [installation guide](docs/installation.md) covers platform requirements,
checksums, source builds and the distinction between package and import names.
The Python distribution contains the bindings; install the CLI separately.

## Quick start

The examples below read metadata from a TES service running at
`http://localhost:8000/ga4gh/tes/v1`. Follow the
[local TES tutorial](docs/quickstart.md) to start Funnel and submit a first task,
or replace this URL with your service's API root.

The API root includes the deployment path, such as `/ga4gh/tes/v1`;
endpoint paths are resolved below it. Configure credentials separately using the
[authentication guide](docs/authentication.md).

### Python

After installing the Python package:

```python
from ga4gh_sdk import Configuration, ServiceInfo

config = Configuration("http://localhost:8000/ga4gh/tes/v1")
print(ServiceInfo(config).get_service_info())
```

Continue with [TES tasks](python/README.md#using-tes),
[WES runs](python/README.md#using-wes), [DRS objects](python/README.md#using-drs),
[TRS registries](python/README.md#using-trs) or
[registry services](python/README.md#using-the-service-registry).

### CLI

Create the configuration directory:

```sh
mkdir -p ~/.ga4gh-cli
```

Then add a TES section to `~/.ga4gh-cli/config.json`, keeping any existing sections:

```json
{
  "TES": {
    "base_path": "http://localhost:8000/ga4gh/tes/v1"
  }
}
```

Read the metadata:

```sh
ga4gh-cli service-info --service TES
```

See the [CLI examples](cli/README.md#cli-examples) for submission and other commands.

### Rust

Add the library and an async runtime to your application's `Cargo.toml`:

```toml
[dependencies]
ga4gh-lib = { git = "https://github.com/ga4gh/ga4gh-sdk", tag = "v0.1.0" }
tokio = { version = "1", features = ["macros", "rt-multi-thread"] }
```

Read the metadata:

```rust
use ga4gh_sdk::{clients::serviceinfo::ServiceInfo, utils::configuration::Configuration};

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let config = Configuration::new("http://localhost:8000/ga4gh/tes/v1".parse()?);
    let service = ServiceInfo::new(&config)?.get().await?;
    println!("{}", service.name);
    Ok(())
}
```

Continue with [Rust client examples](docs/usage.md#rust-library).

## Extensions and downstream use

The [Extension Manager](docs/extensions.md) supports explicitly installed native
providers with versioned capabilities. Available providers include:

| Extension | Purpose |
| --- | --- |
| [Workflow](extensions/workflow/README.md) | Pinned I/O validation, invocation plans, result verification and comparison; optional submission through the host WES client. |
| [Confido](extensions/confido/README.md) | Standalone Evidence appraisal through a Verifier, with optional collection and appraisal of Service Info Evidence. |

Built-in `wes` commands handle the standard execution API; the workflow extension
adds workflow contracts. Confido's appraisal output is for the application's
Relying Party policy; it does not establish TLS session binding.
See the [extensions overview](extensions/README.md) for capabilities and bindings.

To add service-specific endpoints, models or CLI commands in your own crate,
follow [Build on this SDK](docs/downstream.md).
[Provider contract RFCs](docs/rfcs/README.md) describe proposals separately from
implemented features.

## Documentation

| Task | Guide |
| --- | --- |
| Configure clients and make API calls | [Usage](docs/usage.md) |
| Configure credentials, tokens and OIDC | [Authentication](docs/authentication.md) |
| Control retries, waiting, paging and workflow preparation | [Compose service operations](docs/service-operations.md) |
| Check API versions and deployment differences | [API compatibility](docs/api_compatibility.md) |
| Update an existing source integration | [Source migration notes](docs/migration.md) |
| Develop and test the SDK | [Developer guide](DEVELOPER_GUIDE.md) |

The [documentation site](https://ga4gh-sdk.readthedocs.io/en/latest/) combines
these guides with the Rust and Python API references.

## Development

From a clone of this repository, install the pinned Rust toolchain and platform
build dependencies as described in the [developer setup](DEVELOPER_GUIDE.md#set-up-a-development-environment).
With CPython 3.11 or newer, set up the repository tools and run the checks:

```sh
python3 -m venv .venv
. .venv/bin/activate
python utils/dependencies/manage.py setup --group dev
make check PYTHON=python
```

The setup helper installs the repository-pinned uv and Python tools.
`make check` runs dependency checks, formatting, Clippy, the workspace build and default tests.
The [developer guide](DEVELOPER_GUIDE.md) covers setup and repository layout;
[development](docs/development.md) covers documentation and hooks. Real-service
suites are [opt-in](tests/README.md). Generated models are maintained through the
[OpenAPI generation workflow](docs/autogenerate_OAI_models.md).

## Versioning

The project follows [semantic versioning][semver] and is pre-1.0; APIs can change.
This README describes `main`, including features beyond the current release.
For a released API, select the matching
[release tag](https://github.com/ga4gh/ga4gh-sdk/tags) and its documentation.

## Contributing

Report bugs and request features in the [issue tracker][issue-tracker]. To
contribute code or documentation, start with the [developer guide](DEVELOPER_GUIDE.md),
[contributor guidelines][contributing] and [code of conduct][code-of-conduct].

## License

This project is covered by the [Apache License 2.0][badge-license-url] also
[shipped with this repository][license].

## Contact
The project is maintained by [ELIXIR Cloud & AAI][elixir-cloud-aai], a Driver
Project of the [Global Alliance for Genomics and Health (GA4GH)][ga4gh], under
the umbrella of the [ELIXIR][elixir] [Compute Platform][elixir-compute].

To get in touch with us, please use one of the following routes:

- For filing bug reports, feature requests or other code-related issues, please
  make use of the project's [issue tracker][issue-tracker].
- For private/personal issues, more involved communication, or if you would like
  to join our team as a regular contributor, you can either join our
  [chat board][badge-chat-url] or [email] the community leaders.


[![logo-elixir]][elixir] [![logo-elixir-cloud-aai]][elixir-cloud-aai]

[badge-chat-url]: https://join.slack.com/t/elixir-cloud/shared_invite/enQtNzA3NTQ5Mzg2NjQ3LTZjZGI1OGQ5ZTRiOTRkY2ExMGUxNmQyODAxMDdjM2EyZDQ1YWM0ZGFjOTJhNzg5NjE0YmJiZTZhZDVhOWE4MWM
[badge-license-url]: http://www.apache.org/licenses/LICENSE-2.0
[code-of-conduct]: https://elixir-cloud-aai.github.io/about/code-of-conduct/
[contributing]: https://elixir-cloud-aai.github.io/guides/guide-contributor/
[dockstore]: https://dockstore.org/
[elixir]: https://elixir-europe.org/
[elixir-cloud-aai]: https://elixir-cloud.dcc.sib.swiss/
[elixir-compute]: https://elixir-europe.org/platforms/compute
[email]: mailto:cloud-service@elixir-europe.org
[ga4gh]: https://ga4gh.org/
[issue-tracker]: https://github.com/ga4gh/ga4gh-sdk/issues
[license]: LICENSE
[logo-elixir]: ./images/logo-elixir.svg
[logo-elixir-cloud-aai]: ./images/logo-elixir-cloud-aai.svg
[semver]: https://semver.org/
[trs]: https://ga4gh.github.io/tool-registry-service-schemas/
[workflowhub]: https://workflowhub.eu/
