# Dependency management

The SDK, CLI, bindings and maintained extensions share dependency requirements
and resolved versions within each ecosystem. Package manifests still describe
their own dependencies and features. Sharing a graph does not require sharing
release versions or enabling every package's features in every artifact.

## Authoritative files

| File | Owns |
| --- | --- |
| Root `Cargo.toml` | Rust workspace membership, dependency versions, sources and aliases |
| Root `Cargo.lock` | Resolved Rust versions for maintained packages |
| `rust-toolchain.toml` | Rust compiler and components; the image agreement test checks Docker's matching version |
| Root `pyproject.toml` | Python workspace membership, repository tool groups and selected uv bootstrap version |
| Root `uv.lock` | Resolved Python package/tool versions and distribution hashes |
| Package `Cargo.toml` / `pyproject.toml` | Package metadata, actual dependency use, feature/target choices and published compatibility requirements |
| `.github/dependabot.yml` | Update coverage, schedule and grouping |
| `utils/dependencies/` | Checks, setup/export helpers and generated build constraints |

Keep Cargo and uv workspace manifests and locks at the repository root, where
their tools discover them. Auxiliary tooling belongs in `utils/dependencies/`.
Do not introduce a second universal dependency catalogue or copy exact tool
selections into workflow steps. Python's package metadata must still declare
runtime requirements: the repository lock does not constrain an external
consumer's environment. External Rust consumers likewise resolve their own graph.

## Starting or resuming work

After this structure merges, rebase ongoing work onto `main` before continuing
implementation. Read this guide and the rebased `AGENTS.md`; adapt packages added
or changed by the branch to the shared structure. Preserve their feature work
while replacing private workspace/lock/tool selections. These rules are maintained
on `main` and reach ongoing branches through the normal rebase workflow.

## Python tools and builds

Use CPython 3.11+ and an activated virtual environment. The root project is
non-distributable; the `test`, `build`, `dev` and `docs` groups describe repository
tools. `dev` includes test/build tools; docs includes the shared test group.
The docs group requires Python 3.11.5+ because of its existing dependencies;
CI and Read the Docs use Python 3.13 for it. This does not raise the SDK's minimum.

From the repository root:

```sh
python3 -m venv .venv
. .venv/bin/activate
python utils/dependencies/manage.py setup --group dev --group docs
make dependency-check PYTHON=python
```

The setup helper installs the uv version in `tool.uv.required-version`, exports
the requested groups from the checked lock and installs those exact artifacts
with hash checking into the selected interpreter. It never installs workspace
members, so documentation setup does not compile the binding. CI uses the same
helper through `.github/actions/python-tools`; Read the Docs calls it directly.
The wheel action reads its Maturin version from `uv.lock` through that helper.

For binding development and tests:

```sh
(cd python && maturin develop --locked)
(cd python && python -m pytest)
```

The SDK uses Maturin and the workflow facade uses setuptools. Their build-system
compatibility requirements stay in their package manifests. The build group
selects the versions used by this repository. `utils/dependencies/build-constraints.txt`
is generated from that group and the lock, including transitive build tools.
Apply it when a frontend creates an isolated PEP 517 build environment:

```sh
uv build --package ga4gh-sdk --build-constraint utils/dependencies/build-constraints.txt
uv build --package ga4gh-workflow --build-constraint utils/dependencies/build-constraints.txt
```

Direct `maturin build --locked` uses the already selected tool and Rust lock.
For the SDK release sdist, Maturin reduces the Cargo workspace but currently
copies the original lock without pruning it. After creating the archive, run
`python utils/dependencies/manage.py normalize-sdist path/to/sdk.tar.gz` as the
distribution workflow does. This derives an archive-only lock using offline
Cargo resolution and rejects any package version/source/checksum absent from
the root lock. It preserves the archive's other entries and enables `--locked`
rebuilds from the sdist. There is no separately maintained binding lock.
Archive tooling requires Python 3.11.8+ for safe extraction; CI uses the latest
patch release. Remove this adaptation when the selected Maturin handles the
[workspace lock reduction](https://github.com/PyO3/maturin/issues/1442) itself.

An ordinary external `pip install` of an sdist uses its published build-system
requirements; repository constraints and workspace source overrides are not
published runtime requirements. CI tests installed wheels and sdist builds
outside the checkout, in addition to the native provider parity checks.

## Rust features and independent consumers

Maintained crates inherit version/source requirements from `[workspace.dependencies]`
using `workspace = true`. Put feature requests, `optional` and target conditions
on the consuming crate. Shared `default-features = false` on the SDK/HTTP
dependencies lets each artifact select its TLS backend. A consumer that requires
the SDK's defaults explicitly requests its `default` feature. Do not centralize
all consumers' features into a union: CLI and Python builds have different needs.

A dependency used only by one extension is still declared in that extension's
manifest; its version/source is defined in root `workspace.dependencies` and
its resolution appears in the common lock. Merely listing a dependency centrally
does not compile or link it into the SDK. Selecting that extension builds it;
selecting the SDK alone does not. Cargo has no lockfile inheritance/overlay:
a justified separate workspace owns a separate, independent lock.

Keep incompatible versions as named entries when needed: `reqwest` 0.12 and
the `object-store-reqwest` alias for 0.13 are intentional. A lockfile can contain
multiple versions. Updating one shared requirement updates every inheriting
consumer, but published Rust libraries do not impose this repository's lock.

Cargo resolves the whole workspace when preparing its lock, including optional
and target-specific dependencies. Selecting `-p` controls compilation, not the
entire resolution boundary. Review external Git dependencies with that effect
in mind. Build CLI, Python and providers separately to check their actual feature
graphs; a green `--workspace` build can hide missing features through unification.

Two explicit `workspace.exclude` entries are independent consumer fixtures:

| Directory | Reason and validation |
| --- | --- |
| `examples/downstream-sdk` | Exercises public Rust/CLI APIs as an external SDK. `make downstream` copies the root lock, resolves the fixture entry and rejects additional dependency versions/sources. |
| `examples/native-observer` | Proves a provider builds using only the ABI/runtime/protocol graph, without full SDK/Verifier dependencies. `make observer-protocol` uses the same lock-copy/subset check and tests its packaged artifact through the host. |

Their generated locks are ignored. Their manifest requirements are intentionally
independent, and the root lock supplies their tested versions. Another independent
workspace needs an explicit exclusion, a reason/update path here and a check that
proves the boundary; it is not the default for a new extension.

Confido is a root workspace member with its thin Rust client Git revision declared
in root `workspace.dependencies` and resolved in the common Cargo lock. Its
packager builds the C ABI library from that same clean revision and embeds the
module plus native dependency notices in the hashed SDK artifact. The pinned
Confido `go.mod` owns the Go authoring toolchain; SDK runtime users need no Go. Selecting
the SDK or CLI alone does not compile/link the Verifier; workspace resolution
can still fetch its pinned source. `make confido-extension` packages the adapter
before its opt-in `native-extension-tests`; ordinary workspace tests need no
installed adapter. Its protocol types come from `ga4gh-extension-protocol`.

Workflow is a root workspace member and remains independently built and packaged.
Tests requiring a packaged provider have `native-extension-tests` as a required
feature. `make workflow-extension` builds the artifact before running them, and
`make workflow-bindings` compares Rust and installed Python calls against that
same artifact. Ordinary workspace tests need no pre-existing provider package.

Heavyweight Toil/external-service harnesses retain their isolated environments
and pinned upstream service versions in `tests/`; they are not SDK Python
packages or default tool groups. Their scripts and integration guide own those
inputs. Review an integration-only resolution separately if it cannot share the
supported Python/platform range.

## Updates and checks

```sh
# Validate ownership, locks and generated constraints without rewriting them.
make dependency-check

# Deliberately update the shared graphs, then review and test the result.
make dependency-update
```

For a focused update, edit the root requirement and use `cargo update -p NAME`
or `uv lock --upgrade-package NAME`. Regenerate backend constraints with
`python utils/dependencies/manage.py constraints` after changing Python build
tools. To update uv itself, edit its one `required-version` selection and rerun
setup before updating/checking the lock. Do not hand-edit generated locks/constraints.

`make dependency-check` includes checks for unregistered manifests/private
workspaces, tracked secondary locks, non-inherited Rust requirements, private
Python tool groups and stale backend constraints. It checks Cargo/uv lock
freshness in their native check modes. New files must be visible to Git
(tracked or non-ignored untracked files). Do not hide dependency manifests in
ignore rules. CI runs the check under its required Test job.

Dependabot monitors Cargo and uv at the root, including their members. Compatible
routine updates share a scheduled ecosystem group; major-version updates remain
deliberate focused maintenance changes. Review compatibility-sensitive 0.x
changes as breaking when appropriate. Keep advisory failures/security alerts
actionable; a fix requiring a breaking upgrade needs that focused change promptly.
The configuration excludes major version updates from that routine group;
initiate them by editing root requirements in a focused change.
Bot changes to build tools also need the generated constraint export refreshed.
Validate policy/tool tests, standalone builds, native provider and binding parity,
downstream examples, Python installed artifacts, strict docs and advisories as
applicable. The existing release-platform matrix remains the platform check;
one local host cannot establish support on every target.

## Adding a package or language

1. Add a Rust crate to root `workspace.members`; add its dependency requirements
   to `workspace.dependencies` and inherit them locally. Native providers belong
   under `extensions/<name>/` and reuse `utils/extension_package.py`.
2. Add a Python distribution to root `tool.uv.workspace.members`. Keep metadata
   and runtime compatibility in its own manifest; put shared contributor tools
   in root groups. Add workspace sources for local cross-package dependencies,
   and verify built distributions outside the checkout.
3. Regenerate/check the relevant lock, update CI/packaging paths and feature
   checks, and run the package through its real consuming language/application.

New top-level language bindings go under `bindings/<language>/`; the existing
`python/` location stays. Extension facades go under
`extensions/<name>/bindings/<language>/`. Create directories when adding the
binding, not as empty placeholders.

WASM Rust crates join Cargo with target-specific dependencies/features. If a
JavaScript distribution is introduced, add a native npm/pnpm workspace and its
lock at the chosen JS workspace root; do not copy Rust TLS/runtime features into
browser builds. Java uses the selected JVM build's standard central mechanism
(Gradle version catalogue or Maven dependency management/BOM), with its normal
reproducibility controls; JNI Rust crates follow Cargo's rules. Select the JVM
build tool when implementing the binding. Register new manifests, updater
coverage, toolchain/native-target compatibility and install tests at that point.

Each ecosystem retains its own resolver and version scheme. Coordinate updates
and boundary tests across them rather than inventing a universal lockfile.
