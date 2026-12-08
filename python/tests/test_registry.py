"""The Service Registry bindings: services, service types, errors and subclasses."""

import json
import subprocess
import sys
from pathlib import Path
from urllib.parse import quote

import pytest

from examples.registry_list import printable
from ga4gh_sdk import Configuration, ExternalService, ServiceRegistry, Transport

from .mock_server import REGISTRY_INFO, REGISTRY_SERVICE, REGISTRY_TES, REGISTRY_TYPES


@pytest.fixture
def registry_config(server):
    return Configuration(f"{server.root}/registry")


@pytest.fixture
def registry(registry_config):
    return ServiceRegistry(registry_config)


def authorization(server):
    headers = {name.lower(): value for name, value in server.last()["headers"].items()}
    return headers.get("authorization")


# The client


def test_client_sends_no_request_until_called(server, registry_config):
    before = server.paths()
    registry = ServiceRegistry(registry_config)
    assert server.paths() == before
    assert registry.config.get_base_path() == f"{server.root}/registry"
    assert isinstance(registry.transport, Transport)


def test_config_and_transport_keep_the_credentials(server, registry_config):
    registry_config.set_bearer_access_token("test-bearer")
    registry = ServiceRegistry(registry_config)
    registry.transport.get("services")
    assert (server.last()["path"], authorization(server)) == ("/registry/services", "Bearer test-bearer")
    ServiceRegistry(registry.config).list_service_types()
    assert authorization(server) == "Bearer test-bearer"


@pytest.mark.parametrize("suffix", ["", "/"])
def test_list_services_below_the_api_root(server, suffix):
    services = ServiceRegistry(Configuration(f"{server.root}/registry{suffix}")).list_services()
    request = server.last()
    assert (request["method"], request["path"], request["raw_query"]) == ("GET", "/registry/services", "")
    assert [type(service) for service in services] == [ExternalService, ExternalService]
    assert [service.to_dict() for service in services] == [REGISTRY_SERVICE, REGISTRY_TES]


def test_reads_send_no_token_unless_configured(server, registry_config, registry):
    registry.list_services()
    assert authorization(server) is None

    registry_config.set_bearer_access_token("test-bearer")
    authorized = ServiceRegistry(registry_config)
    for call in (
        authorized.list_services,
        authorized.list_service_types,
        authorized.service_info,
        lambda: authorized.get_service(REGISTRY_SERVICE["id"]),
    ):
        call()
        assert authorization(server) == "Bearer test-bearer"


# Services


def test_service_fields_of_the_spec(server, registry):
    service = registry.get_service(REGISTRY_SERVICE["id"])
    assert server.last()["path"] == "/registry/services/org.ga4gh.myservice"
    assert isinstance(service, ExternalService)
    assert (service.id, service.name, service.version, service.url) == (
        "org.ga4gh.myservice",
        "My project",
        "1.0.0",
        "https://api.example.com/v1",
    )
    assert service.type == {"group": "org.ga4gh", "artifact": "beacon", "version": "1.0.0"}
    assert service.artifact == "beacon"
    assert service.organization == {"name": "My organization", "url": "https://example.com"}
    assert (service.description, service.contact_url, service.documentation_url) == (
        "This service provides...",
        "mailto:support@example.com",
        "https://docs.myservice.example.com",
    )
    assert (service.created_at, service.updated_at, service.environment) == (
        "2019-06-04T12:58:19Z",
        "2019-06-04T12:58:19Z",
        "test",
    )
    assert service.to_dict() == REGISTRY_SERVICE
    assert json.loads(service.json()) == REGISTRY_SERVICE
    assert repr(service) == "ExternalService(id='org.ga4gh.myservice', artifact='beacon', url='https://api.example.com/v1')"


def test_service_keeps_unknown_fields_and_leaves_out_optional_ones(server, registry):
    service = registry.get_service(REGISTRY_TES["id"])
    assert server.last()["path"] == f"/registry/services/{quote(REGISTRY_TES['id'], safe='')}"
    assert service.id == REGISTRY_TES["id"]
    assert service.to_dict() == REGISTRY_TES
    assert service.to_dict()["x-sync"] == {"state": "synced"}
    assert service.type["x-flavour"] == "k8s"
    assert service.organization["logo"] == "https://example.org/logo.png"
    assert (service.description, service.contact_url, service.environment) == (None, None, None)
    # `to_dict()` gives a new `dict` each time.
    service.to_dict()["x-sync"]["state"] = "changed"
    assert service.to_dict()["x-sync"] == {"state": "synced"}


@pytest.mark.parametrize(
    "artifact, ids",
    [
        ("tes", [REGISTRY_TES["id"]]),
        ("TES", [REGISTRY_TES["id"]]),
        ("Beacon", [REGISTRY_SERVICE["id"]]),
        ("wes", []),
        (None, [REGISTRY_SERVICE["id"], REGISTRY_TES["id"]]),
    ],
)
def test_list_services_by_artifact_ignores_case(server, registry, artifact, ids):
    services = registry.list_services(artifact=artifact)
    # The filter is applied to the listed services; nothing is added to the request.
    assert (server.last()["path"], server.last()["raw_query"]) == ("/registry/services", "")
    assert [service.id for service in services] == ids


def test_empty_artifact_raises_value_error_before_a_request(server, registry):
    before = server.paths()
    with pytest.raises(ValueError, match="artifact must not be empty"):
        registry.list_services(artifact="")
    assert server.paths() == before


@pytest.mark.parametrize("service_id, message", [("", "must not be empty"), (".", 'must not be "\\."'), ("..", 'must not be "\\.\\."')])
def test_invalid_service_ids_raise_value_error_before_a_request(server, registry, service_id, message):
    before = server.paths()
    with pytest.raises(ValueError, match=f"service ID {message}"):
        registry.get_service(service_id)
    assert server.paths() == before


# Service types and the registry's service info


def test_list_service_types_keeps_unknown_fields(server, registry):
    assert registry.list_service_types() == REGISTRY_TYPES
    assert server.last()["path"] == "/registry/services/types"


def test_service_info_of_the_registry(server, registry):
    assert registry.service_info() == REGISTRY_INFO
    assert server.last()["path"] == "/registry/service-info"


# Errors


def test_unknown_service_raises_runtime_error_with_status(registry):
    with pytest.raises(RuntimeError, match=r"^Failed to get service: Request failed with status: 404 Not Found$"):
        registry.get_service("unknown")


def test_server_error_raises_runtime_error_with_status(server):
    with pytest.raises(RuntimeError, match=r"^Failed to list services: Request failed with status: 500 Internal Server Error$"):
        ServiceRegistry(Configuration(f"{server.root}/registry-down")).list_services()


def test_wrong_api_root_raises_runtime_error(server):
    with pytest.raises(RuntimeError, match="404"):
        ServiceRegistry(Configuration(f"{server.root}/api")).list_service_types()


def test_unreachable_registry_raises_runtime_error():
    with pytest.raises(RuntimeError, match="^Failed to list services: "):
        ServiceRegistry(Configuration("http://127.0.0.1:1/registry")).list_services()


@pytest.mark.parametrize(
    "call, message",
    [
        (lambda registry: registry.list_services(), "Failed to list services: .*missing field `url`"),
        (lambda registry: registry.list_services(artifact="beacon"), "Failed to list services: .*missing field `url`"),
        (lambda registry: registry.get_service("org.ga4gh.myservice"), "Failed to get service: .*expected"),
        (lambda registry: registry.list_service_types(), "Failed to list service types: .*invalid type: map"),
        (lambda registry: registry.service_info(), "Failed to get service info: .*missing field"),
    ],
)
def test_responses_that_dont_fit_the_models_raise_runtime_error(server, call, message):
    with pytest.raises(RuntimeError, match=message):
        call(ServiceRegistry(Configuration(f"{server.root}/registry-bad")))


# Subclasses and the example


def test_subclass_init_can_take_further_arguments(registry_config):
    class Extended(ServiceRegistry):
        def __init__(self, *args, token, **kwargs):
            super().__init__()  # __new__ has already set up the base class
            self.token = token

    instance = Extended(registry_config, "extra", token="t")
    assert isinstance(instance, ServiceRegistry)
    assert instance.token == "t"
    assert [service.id for service in instance.list_services()] == [REGISTRY_SERVICE["id"], REGISTRY_TES["id"]]


def test_unexpected_arguments_raise_type_error(registry_config):
    plain_subclass = type("PlainServiceRegistry", (ServiceRegistry,), {})
    for target in (ServiceRegistry, plain_subclass):
        with pytest.raises(TypeError, match="unexpected"):
            target(registry_config, "extra")
        with pytest.raises(TypeError, match="unexpected"):
            target(registry_config, extra=1)


def test_subclass_calls_extra_endpoint(server, registry_config):
    class TypesRegistry(ServiceRegistry):
        def artifacts(self):
            return [item["artifact"] for item in json.loads(self.transport.get("services/types"))]

    assert TypesRegistry(registry_config).artifacts() == ["beacon", "tes"]
    assert server.last()["path"] == "/registry/services/types"


def test_result_class_can_be_subclassed():
    assert issubclass(type("MyExternalService", (ExternalService,), {}), ExternalService)


def test_checked_in_example_runs_against_mock(server):
    def run(*args):
        return subprocess.run(
            [sys.executable, "examples/registry_list.py", f"{server.root}/registry", *args],
            cwd=Path(__file__).resolve().parents[1],
            text=True,
            capture_output=True,
            timeout=20,
        )

    result = run()
    assert result.returncode == 0, result.stderr
    assert result.stdout.splitlines() == [
        "Types: org.ga4gh:beacon:1.0.0, org.ga4gh:tes:1.1.0",
        f"org.ga4gh.myservice beacon {REGISTRY_SERVICE['url']}",
        f"{REGISTRY_TES['id']} TES {REGISTRY_TES['url']}",
    ]
    result = run("--type", "tes")
    assert result.returncode == 0, result.stderr
    assert result.stdout.splitlines()[1:] == [f"{REGISTRY_TES['id']} TES {REGISTRY_TES['url']}"]


def test_example_escapes_terminal_control_characters():
    assert printable("a\x1b[2Kb\r\u202e") == "a\\x1b[2Kb\\r\\u202e"
    assert printable("org.exämple/tes 1") == "org.exämple/tes 1"
