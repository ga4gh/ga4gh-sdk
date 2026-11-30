# Installation

[Release 0.1.0](https://github.com/ga4gh/ga4gh-sdk/releases/tag/v0.1.0)
ships the Python package on PyPI, binaries of the CLI and a CLI container
image. It is a prerelease: the APIs may still change before 1.0. The Rust
library isn't on crates.io; use it as a Git dependency (see
[Rust library](#rust-library)).

## Python package

The PyPI package `ga4gh-sdk` contains the Python bindings (import name
`ga4gh_sdk`) for CPython 3.11 and newer; PyPy and free-threaded CPython
builds are not supported. It doesn't include the CLI. Install it into a
virtual environment:

```sh
python3 -m venv .venv
. .venv/bin/activate
python -m pip install ga4gh-sdk==0.1.0
python -c 'from ga4gh_sdk import TES; print(TES.__name__)'
```

The [Python README](../python/README.md#install-from-pypi) lists the platforms
with prebuilt wheels and what pip needs elsewhere.

## Download the CLI

Each [release](https://github.com/ga4gh/ga4gh-sdk/releases) has an archive of
`ga4gh-cli` per platform, named `ga4gh-cli-<version>-<target>`, and a
`SHA256SUMS` file with the checksums of all archives:

| Platform | Target | Archive |
| --- | --- | --- |
| Linux x86-64 | `x86_64-unknown-linux-gnu` | `.tar.gz` |
| Linux aarch64 | `aarch64-unknown-linux-gnu` | `.tar.gz` |
| macOS x86-64 | `x86_64-apple-darwin` | `.tar.gz` |
| macOS arm64 | `aarch64-apple-darwin` | `.tar.gz` |
| Windows x86-64 | `x86_64-pc-windows-msvc` | `.zip` |
| Windows arm64 | `aarch64-pc-windows-msvc` | `.zip` |

The Linux binaries need glibc 2.34 or newer (for example Ubuntu 22.04,
Debian 12, RHEL 9 or newer), the OpenSSL 3 library (`libssl3` on Debian and
Ubuntu, `openssl-libs` on Fedora and RHEL) and CA certificates
(`ca-certificates`); minimal container images may lack the last two.
Elsewhere, build from source as below. The binaries aren't signed, so macOS
may block them until you remove the quarantine attribute
(`xattr -d com.apple.quarantine ga4gh-cli`). For example, on Linux x86-64,
download 0.1.0, check it against the release's `SHA256SUMS` and verify its build
provenance, then unpack it and run it. This example requires the GitHub CLI (`gh`).
The subshell stops on a failed download or verification before extraction or execution:

```sh
(
  set -eu
  version=0.1.0
  target=x86_64-unknown-linux-gnu
  archive="ga4gh-cli-$version-$target.tar.gz"
  base="https://github.com/ga4gh/ga4gh-sdk/releases/download/v$version"
  curl --fail --location --remote-name "$base/$archive"
  curl --fail --location --remote-name "$base/SHA256SUMS"
  sha256sum --check --ignore-missing SHA256SUMS
  gh attestation verify "$archive" --repo ga4gh/ga4gh-sdk
  tar -xzf "$archive"
  "ga4gh-cli-$version-$target/ga4gh-cli" --version
)
```

The archive unpacks into the directory `ga4gh-cli-<version>-<target>`, with
the binary (`ga4gh-cli`, or `ga4gh-cli.exe` on Windows), `README.md` and
`LICENSE`. Move the binary to a directory on your `PATH`, such as
`~/.local/bin`, to run it as `ga4gh-cli`.

## Container image

The image `ghcr.io/ga4gh/ga4gh-cli:0.1.0` runs the CLI for `linux/amd64`
and `linux/arm64`; pulling it needs no login. Its entrypoint is
`ga4gh-cli`, so the arguments after the image name are CLI arguments:

```sh
docker run --rm ghcr.io/ga4gh/ga4gh-cli:0.1.0 --version
```

The CLI in the container reads its configuration from
`/home/ga4gh/.ga4gh-cli/config.json`; mount yours read-only, and mount task
files under the working directory `/work`. The container runs as UID 10001
by default; `--user` runs it with your UID instead, so that it can read a
configuration file that only you can read. Run this example from the root of
a clone of this repository:

```sh
docker run --rm --user "$(id -u):$(id -g)" \
  --volume "$HOME/.ga4gh-cli:/home/ga4gh/.ga4gh-cli:ro" \
  --volume "$PWD/examples:/work:ro" \
  ghcr.io/ga4gh/ga4gh-cli:0.1.0 tes create tes-hello.json
```

The [container image guide](container-image.md) covers pinning the
image digest, verifying its provenance, credentials, file permissions and
running it as a Kubernetes Job.

## Rust library

Add the library as a Git dependency on the release tag (package
`ga4gh-lib`, crate `ga4gh_sdk`):

```toml
[dependencies]
ga4gh-lib = { git = "https://github.com/ga4gh/ga4gh-sdk", tag = "v0.1.0" }
```

Building it needs the prerequisites of [Build from source](#build-from-source).

## Build from source

These instructions install the SDK from this source repository.

Install [Rust](https://www.rust-lang.org/tools/install) via `rustup`, and install Git. The repository pins its toolchain in
[`rust-toolchain.toml`](../rust-toolchain.toml); `rustup` installs that version
on the first build. On Linux, the library and CLI also need the OpenSSL
development files and `pkg-config` (for example `libssl-dev pkg-config` on
Debian and Ubuntu).

Install the command-line tool `ga4gh-cli` into `~/.cargo/bin`:

```sh
git clone https://github.com/ga4gh/ga4gh-sdk.git
cd ga4gh-sdk
cargo install --path cli --locked
ga4gh-cli --help
```

To build the container image yourself, see
[Building the image](container-image.md#building-the-image). To build
the Python bindings (with [maturin](https://www.maturin.rs/)), see the
[Python README](../python/README.md#installation). Maintainers can follow the
[release guide](releasing.md).
