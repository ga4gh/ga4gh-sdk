# Common development commands; see docs/development.md. Run `make` or
# `make help` for the list. CI runs the same cargo commands.

# Fail a recipe line if any command of a pipe fails (`coverage` uses `tee`)
SHELL := bash
.SHELLFLAGS := -eu -o pipefail -c

CARGO ?= cargo
UV ?= uv
PRE_COMMIT ?= pre-commit
MKDOCS ?= mkdocs

# Generated OpenAPI models (see AGENTS.md) and the test support module
# `lib/src/utils/test_utils.rs` are left out of the coverage report
COVERAGE_IGNORE ?= lib/src/clients/[^/]+/(wire/[^/]+/)?models/|lib/src/utils/test_utils\.rs$$
COVERAGE_DIR ?= coverage
# Python with maturin, pip and pytest, for the Python tests of `coverage`;
# the bindings go to COVERAGE_SITE, not into its environment
PYTHON ?= python3
# The same interpreter from other directories: a path made absolute
COVERAGE_PYTHON = $(if $(findstring /,$(PYTHON)),$(abspath $(PYTHON)),$(PYTHON))
COVERAGE_WHEELS ?= target/coverage-wheels
# The instrumented bindings, on PYTHONPATH for pytest only
COVERAGE_SITE ?= target/coverage-site
# Sets cargo-llvm-cov's environment in a recipe line; a failure of `show-env`
# stops the line (a plain `eval "$$(...)"` would hide it)
COVERAGE_ENV = coverage_env="$$($(CARGO) llvm-cov show-env --sh)" && eval "$$coverage_env"

# Example crate with its own workspace (see docs/downstream.md)
DOWNSTREAM_DIR ?= examples/downstream-sdk

.DEFAULT_GOAL := help

.PHONY: help build test fmt fmt-check clippy lint check coverage docs site-rustdoc site \
	models pre-commit clean-coverage downstream

help: ## Show this list of targets
	@grep -E '^[a-z-]+:.*## ' $(MAKEFILE_LIST) | \
		awk 'BEGIN {FS = ":.*## "}; {printf "  %-15s %s\n", $$1, $$2}'

build: ## Build the workspace (library, CLI, Python bindings)
	$(CARGO) build --workspace --locked

test: ## Run the unit and documentation tests
	$(CARGO) test --workspace --locked

fmt: ## Format all code, including the generated models
	$(CARGO) fmt --all

fmt-check: ## Check the formatting without changing files
	$(CARGO) fmt --all --check

clippy: ## Run Clippy on all targets
	$(CARGO) clippy --workspace --all-targets --locked -- -D warnings

lint: fmt-check clippy ## Check formatting and run Clippy

check: dependency-check lint build test ## Run the standard checks from AGENTS.md

.PHONY: extension-package-tests
extension-package-tests: ## Test shared native extension packaging without building providers
	python3 -B -m unittest discover -s utils -p 'test_extension_package.py'

OBSERVER_DIR := examples/native-observer
OBSERVER_PACKAGE := $(abspath target/observer-package)

.PHONY: observer-protocol
observer-protocol: ## Exercise a standalone observer using only protocol and runtime dependencies
	cp Cargo.lock $(OBSERVER_DIR)/Cargo.lock
	$(CARGO) metadata --manifest-path $(OBSERVER_DIR)/Cargo.toml --format-version 1 > /dev/null
	$(PYTHON) utils/dependencies/check.py --consumer $(OBSERVER_DIR)
	$(CARGO) fmt --manifest-path $(OBSERVER_DIR)/Cargo.toml --all --check
	CARGO_TARGET_DIR=$(abspath target) $(CARGO) clippy --locked --manifest-path $(OBSERVER_DIR)/Cargo.toml --all-targets -- -D warnings
	@observer_tree=$$($(CARGO) tree --locked --manifest-path $(OBSERVER_DIR)/Cargo.toml -e normal,build --prefix none); if grep -Eq '^(ga4gh-lib|ga4gh-cli|confido) ' <<< "$$observer_tree"; then echo 'Observer example depends on the SDK or Verifier' >&2; exit 1; fi
	CARGO_TARGET_DIR=$(abspath target) python3 $(OBSERVER_DIR)/package.py --debug $(OBSERVER_PACKAGE)
	$(CARGO) clippy --locked -p ga4gh-lib --features observer-protocol-tests --test observer_protocol -- -D warnings
	GA4GH_OBSERVER_MANIFEST=$(OBSERVER_PACKAGE)/manifest.json $(CARGO) test --locked -p ga4gh-lib --features observer-protocol-tests --test observer_protocol

.PHONY: workflow-extension
workflow-extension: extension-package-tests ## Package and test the workflow provider independently of the CLI
	python3 -B -m unittest discover -s extensions/workflow -p 'test_package.py'
	$(CARGO) fmt --manifest-path extensions/workflow/Cargo.toml --all --check
	CARGO_TARGET_DIR=$(abspath target) $(CARGO) clippy --locked -p ga4gh-workflow-extension --features native-extension-tests --all-targets -- -D warnings
	CARGO_TARGET_DIR=$(abspath target) $(CARGO) build --locked -p ga4gh-workflow-extension
	GA4GH_WORKFLOW_LIB_DIR=$(abspath target/debug) CARGO_TARGET_DIR=$(abspath target) $(CARGO) test --locked -p ga4gh-workflow-extension --features native-extension-tests --test native_prepare
	CARGO_TARGET_DIR=$(abspath target) $(CARGO) test --locked -p ga4gh-workflow-extension --lib --test prepare_contract
	CARGO_TARGET_DIR=$(abspath target) python3 extensions/workflow/package.py --debug target/workflow-package
	cmp extensions/workflow/README.md target/workflow-package/README.md
	$(MAKE) workflow-rust-binding
	$(CARGO) clippy --locked -p ga4gh-cli --features workflow-extension-tests --test workflow -- -D warnings
	GA4GH_WORKFLOW_MANIFEST=$(abspath target/workflow-package/manifest.json) $(CARGO) test --locked -p ga4gh-cli --features workflow-extension-tests --test workflow
	$(CARGO) test --locked -p ga4gh-lib --features workflow-contracts --lib --test result_reuse --test workflow_contracts

.PHONY: workflow-rust-binding workflow-bindings
workflow-rust-binding:
	$(CARGO) clippy --locked -p ga4gh-workflow --features native-extension-tests --all-targets -- -D warnings
	@features=$$($(CARGO) tree --locked --manifest-path extensions/workflow/Cargo.toml -p ga4gh-workflow -e normal,build -i ga4gh-lib --depth 0 --format '{f}') && case ",$$features," in *,workflow-contracts,*) echo 'Typed binding enables workflow implementation' >&2; exit 1;; esac
	GA4GH_WORKFLOW_MANIFEST=$(abspath target/workflow-package/manifest.json) GA4GH_WORKFLOW_PARITY=$(abspath target/workflow-parity.json) CARGO_TARGET_DIR=$(abspath target) $(CARGO) test --locked -p ga4gh-workflow --features native-extension-tests

workflow-bindings: ## Compare installed Rust and Python clients against the same native artifact
	CARGO_TARGET_DIR=$(abspath target) python3 extensions/workflow/package.py --debug target/workflow-package
	$(MAKE) workflow-rust-binding
	GA4GH_WORKFLOW_MANIFEST=$(abspath target/workflow-package/manifest.json) GA4GH_WORKFLOW_PARITY=$(abspath target/workflow-parity.json) $(PYTHON) -m pytest -q extensions/workflow/bindings/python/tests

CONFIDO_TARGET := $(abspath target)
CONFIDO_ENV = GA4GH_CLI=$(CONFIDO_TARGET)/debug/ga4gh-cli GA4GH_CONFIDO_MANIFEST=$(CONFIDO_TARGET)/confido-package/manifest.json GA4GH_CONFIDO_PARITY=$(CONFIDO_TARGET)/confido-parity.json GA4GH_CONFIDO_FIXTURES=$(CONFIDO_TARGET)/confido-fixtures

.PHONY: confido-extension confido-python
confido-extension: extension-package-tests ## Package and test the Confido appraisal method through the existing loader
	@confido_sdk_tree=$$($(CARGO) tree --locked -p ga4gh-lib -e normal,build --prefix none); if grep -Eq '^confido v' <<< "$$confido_sdk_tree"; then echo 'Base SDK links the Verifier' >&2; exit 1; fi
	$(PYTHON) -B -m unittest discover -s extensions/confido -p 'test_package.py'
	$(CARGO) fmt --manifest-path extensions/confido/Cargo.toml --all --check
	$(CARGO) clippy --locked -p ga4gh-confido-extension --features native-extension-tests --all-targets -- -D warnings
	CARGO_PROFILE_DEV_DEBUG=0 CARGO_TARGET_DIR=$(CONFIDO_TARGET) $(PYTHON) extensions/confido/package.py --debug $(CONFIDO_TARGET)/confido-package
	$(CARGO) build --locked -p ga4gh-cli
	CARGO_TARGET_DIR=$(CONFIDO_TARGET) $(PYTHON) extensions/confido/fixtures.py $(CONFIDO_TARGET)/confido-fixtures
	$(CONFIDO_ENV) CARGO_TARGET_DIR=$(CONFIDO_TARGET) $(CARGO) test --locked -p ga4gh-confido-extension --features native-extension-tests

confido-python: ## Replay the Rust cases through the existing Python SDK (run confido-extension first)
	$(CONFIDO_ENV) $(PYTHON) extensions/confido/tests/test_appraise.py
	$(CONFIDO_ENV) GA4GH_SESSION_BINDING_PYTHON="$(PYTHON)" CARGO_TARGET_DIR=$(CONFIDO_TARGET) \
		$(CARGO) test --locked -p ga4gh-confido-extension --features native-extension-tests \
		--test entry_points installed_python_required_binding_contract -- --ignored

coverage: ## Measure the coverage of the Rust and Python tests (see docs/development.md)
	mkdir -p $(COVERAGE_DIR) $(COVERAGE_WHEELS)
	rm -f $(COVERAGE_WHEELS)/ga4gh_sdk-*.whl
	rm -rf $(COVERAGE_SITE)
	@# The environment of `show-env` instruments every build in this line, the
	@# extension module that maturin builds included, and points `clean` and
	@# the report to their target directory and measurements
	$(COVERAGE_ENV) && \
	$(CARGO) llvm-cov clean --workspace && \
	$(CARGO) test --workspace --locked && \
	(cd python && $(COVERAGE_PYTHON) -m maturin build --locked --profile dev \
		--interpreter $(COVERAGE_PYTHON) --out $(abspath $(COVERAGE_WHEELS))) && \
	$(COVERAGE_PYTHON) -m pip install --no-deps --target $(COVERAGE_SITE) \
		$(COVERAGE_WHEELS)/ga4gh_sdk-*.whl && \
	(cd python && PYTHONPATH=$(abspath $(COVERAGE_SITE)) $(COVERAGE_PYTHON) -m pytest) && \
	$(CARGO) llvm-cov report --ignore-filename-regex '$(COVERAGE_IGNORE)' \
		--lcov --output-path $(COVERAGE_DIR)/lcov.info && \
	$(CARGO) llvm-cov report --ignore-filename-regex '$(COVERAGE_IGNORE)' \
		--summary-only | tee $(COVERAGE_DIR)/summary.txt
	$(COVERAGE_PYTHON) utils/lcov_filter.py $(COVERAGE_DIR)/lcov.info | tee $(COVERAGE_DIR)/lines.txt

clean-coverage: ## Remove coverage data and reports
	$(COVERAGE_ENV) && $(CARGO) llvm-cov clean --workspace
	rm -rf $(COVERAGE_DIR)
	rm -f $(COVERAGE_WHEELS)/ga4gh_sdk-*.whl
	rm -rf $(COVERAGE_SITE)

downstream: ## Check, lint and test the downstream example crate
	cp Cargo.lock $(DOWNSTREAM_DIR)/Cargo.lock
	@# Adds the example to the copied lockfile; then every other package must
	@# have a version and source from the root lockfile
	$(CARGO) metadata --manifest-path $(DOWNSTREAM_DIR)/Cargo.toml \
		--format-version 1 > /dev/null
	$(PYTHON) utils/dependencies/check.py --consumer $(DOWNSTREAM_DIR)
	$(CARGO) fmt --manifest-path $(DOWNSTREAM_DIR)/Cargo.toml --check
	$(CARGO) clippy --manifest-path $(DOWNSTREAM_DIR)/Cargo.toml --all-targets \
		--locked -- -D warnings
	$(CARGO) build --manifest-path $(DOWNSTREAM_DIR)/Cargo.toml --locked --example native-provider
	$(CARGO) test --manifest-path $(DOWNSTREAM_DIR)/Cargo.toml --locked

docs: ## Build the API documentation (target/doc)
	$(CARGO) doc --workspace --no-deps --locked --features ga4gh-lib/workflow-contracts

# As Read the Docs (`.readthedocs.yaml`) and the CI `docs` job build it.
# Any unsuppressed rustdoc warning fails it.
site-rustdoc: ## Build the Rust API reference for the documentation site
	RUSTDOCFLAGS="$${RUSTDOCFLAGS:-} -D warnings" \
		$(CARGO) doc --no-deps --locked -p ga4gh-lib -p ga4gh-cli --features ga4gh-lib/workflow-contracts

site: site-rustdoc ## Build the documentation site in site/, strictly (needs MkDocs)
	$(MKDOCS) build --strict
	@# The hook must keep the theme's files (styles and scripts)
	@ls site/assets/javascripts/bundle.*.min.js > /dev/null

models: ## Regenerate the OpenAPI models (see docs/autogenerate_OAI_models.md)
	bash ./utils/build_models_wrapper.sh

pre-commit: ## Run all pre-commit hooks on all files
	$(PRE_COMMIT) run --all-files

.PHONY: dependency-check dependency-update

dependency-check: ## Check workspace ownership, locks and generated build constraints
	$(PYTHON) utils/dependencies/check.py
	$(CARGO) metadata --locked --format-version 1 > /dev/null
	$(UV) lock --check
	$(PYTHON) utils/dependencies/manage.py constraints --check
	$(PYTHON) -m unittest discover -s utils/dependencies -p 'test_*.py'

dependency-update: ## Deliberately update both ecosystems; review the diff and run checks
	$(CARGO) update
	$(UV) lock --upgrade
	$(PYTHON) utils/dependencies/manage.py constraints
