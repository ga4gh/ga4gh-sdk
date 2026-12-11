"""The Python API uses the Rust C ABI loader and owns native resources safely."""
from concurrent.futures import ThreadPoolExecutor
from http.server import BaseHTTPRequestHandler, HTTPServer
import gc
import hashlib
import json
import os
from pathlib import Path
import shlex
import subprocess
import sys
import sysconfig
import threading
import time

import pytest
from ga4gh_sdk import ExtensionError, ExtensionManager

ROOT = Path(__file__).resolve().parents[2]


def compile_fixture(directory, name, version="1.0.0", *, observer=False):
    suffix = ".dll" if os.name == "nt" else ".dylib" if sys.platform == "darwin" else ".so"
    library = directory / f"{name}-{version}{suffix}"
    definitions = {
        "PLUGIN_NAME": name,
        "PLUGIN_VERSION": version,
        "TARGET_TRIPLE": ExtensionManager.host_target(),
    }
    if observer:
        definitions["OBSERVER_ECHO_FIXTURE"] = "1"
    compiler = shlex.split(os.environ.get("CC") or sysconfig.get_config_var("CC") or "cc")
    if os.name == "nt":
        command = ["cl", "/LD", f"/Fe:{library}", f"/I{ROOT / 'extension-abi/include'}"]
        command += [f"/D{k}={json.dumps(v)}" for k, v in definitions.items()]
    else:
        command = compiler + ["-dynamiclib" if sys.platform == "darwin" else "-shared", "-fPIC", "-o", str(library), "-I", str(ROOT / "extension-abi/include")]
        command += [f"-D{k}={json.dumps(v)}" for k, v in definitions.items()]
    subprocess.run(command + [str(ROOT / "lib/tests/fixtures/native-extension/extension.c")], cwd=directory, check=True, capture_output=True)
    return library


def install(manager, directory, name, library, version="1.0.0", *, capabilities=None):
    manifest = directory / f"{name}-{version}.json"
    digest = hashlib.sha512(library.read_bytes()).hexdigest()
    manifest.write_text(json.dumps({
        "manifest_version": 1, "name": name, "version": version,
        "target": manager.host_target(), "abi_version": 1, "digest": digest,
        "capabilities": capabilities or {"test": [1, 2]}, "path": str(library),
    }))
    manager.install(str(manifest))
    return digest


def wait(path):
    deadline = time.monotonic() + 10
    while not path.exists():
        assert time.monotonic() < deadline, f"Timed out waiting for {path}"
        time.sleep(0.002)


def test_instances_handles_errors_and_restart(tmp_path):
    registry = tmp_path / "registry.json"
    root = tmp_path / "artifacts"
    manager = ExtensionManager(str(registry), str(root))
    assert not registry.exists()
    library = compile_fixture(tmp_path, "python-fixture")
    first_digest = install(manager, tmp_path, "python-fixture", library)
    manager.enable("python-fixture")
    resolved = manager.resolve("python-fixture", capabilities={"test": [1, 2, 3]})
    assert resolved.artifact()["digest"] == first_digest
    assert resolved.capabilities() == {"test": 2}
    module = manager.load(resolved)
    assert module.descriptor()["name"] == "python-fixture"
    first = manager.create_instance(resolved, b"first")
    second = manager.create_instance(resolved, b"second")
    assert first.capabilities() == {"test": 2}
    assert first.invoke("test", "configuration", b"") == b"first"
    with pytest.raises(ExtensionError):
        first.invoke("test", "configuration", b"", max_output_bytes=4)
    assert first.invoke("test", "configuration", b"", max_output_bytes=5) == b"first"
    assert second.invoke("test", "configuration", b"") == b"second"
    with pytest.raises(ExtensionError) as failure:
        first.invoke("test", "fail", b"SECRET")
    assert failure.value.kind == "InvocationFailed"
    assert failure.value.status == 8
    assert failure.value.private_payload == b"SECRET"
    assert "SECRET" not in str(failure.value) + repr(failure.value)
    # Same C fault fixture and status used by the Rust boundary regression.
    with pytest.raises(ExtensionError) as technical:
        first.invoke("test", "technical_failure", b"PRIVATE_BACKEND_FAILURE")
    assert technical.value.kind == "InvocationFailed"
    assert technical.value.status == 3
    assert technical.value.private_payload == b"PRIVATE_BACKEND_FAILURE"
    assert "PRIVATE_BACKEND_FAILURE" not in str(technical.value) + repr(technical.value)
    with pytest.raises(ExtensionError) as failure:
        manager.create_instance(resolved, b"fail SECRET_CONFIG")
    assert failure.value.kind == "InitializationFailed"
    assert "SECRET_CONFIG" not in str(failure.value) + repr(failure.value)
    dropped = tmp_path / "destroyed"
    first.invoke("test", "set_drop_path", str(dropped).encode())
    method = first.method("test", "echo")
    # GIL release permits both native calls and their progress markers to coexist.
    prefixes = [tmp_path / "one", tmp_path / "two"]
    with ThreadPoolExecutor(max_workers=2) as pool:
        futures = [pool.submit(instance.invoke, "test", "wait", str(prefix).encode()) for instance, prefix in zip([first, second], prefixes)]
        for prefix in prefixes:
            wait(prefix.with_suffix(".entered"))
        stale = ExtensionManager(str(registry), str(root))
        manager.disable("python-fixture")
        with pytest.raises(ExtensionError) as failure:
            stale.create_instance(resolved, b"late")
        assert failure.value.kind == "Disabled"
        for prefix in prefixes:
            prefix.with_suffix(".release").touch()
        for future in futures:
            future.result(timeout=10)
    manager.enable("python-fixture")
    new_library = compile_fixture(tmp_path, "python-fixture", "2.0.0")
    new_digest = install(manager, tmp_path, "python-fixture", new_library, "2.0.0")
    updated = manager.resolve("python-fixture", capabilities={"test": [1]})
    with pytest.raises(ExtensionError) as failure:
        manager.create_instance(updated, b"new")
    assert failure.value.kind == "RestartRequired"
    assert failure.value.current["digest"] == first_digest
    assert failure.value.requested["digest"] == new_digest
    manager.select("python-fixture", first_digest)
    assert manager.resolve("python-fixture").artifact()["digest"] == first_digest
    manager.remove("python-fixture")
    assert manager.list() == []
    assert any(root.rglob("library*"))
    with pytest.raises(ExtensionError) as failure:
        stale.create_instance(resolved, b"removed")
    assert failure.value.kind == "Missing"
    del first, second, module, manager, stale
    gc.collect()
    assert not dropped.exists()
    assert method.call(b"still live") == b"still live"
    del method
    gc.collect()
    assert dropped.read_text() == "destroyed"


def test_management_never_executes_library(tmp_path):
    manager = ExtensionManager(str(tmp_path / "registry.json"), str(tmp_path / "artifacts"))
    not_executable = tmp_path / "not-a-library"
    not_executable.write_bytes(b"not executable")
    digest = install(manager, tmp_path, "metadata-only", not_executable)
    manager.enable("metadata-only")
    manager.select("metadata-only", digest)
    assert manager.list()[0]["selected"] == digest
    manager.disable("metadata-only")
    manager.remove("metadata-only")
    assert manager.list() == []


def test_installation_sources_and_resource_errors_are_redacted(tmp_path):
    body = b"metadata only"

    class Handler(BaseHTTPRequestHandler):
        def do_GET(self):
            assert self.path == "/artifact?token=PRIVATE_TOKEN"
            self.send_response(200)
            self.send_header("Content-Length", str(len(body)))
            self.end_headers()
            self.wfile.write(body)

        def log_message(self, *args):
            pass

    registry = tmp_path / "registry.json"
    manager = ExtensionManager(str(registry), str(tmp_path / "artifacts"))
    manifest = tmp_path / "manifest.json"
    metadata = {
        "manifest_version": 1, "name": "python-source", "version": "1.0.0",
        "target": manager.host_target(), "abi_version": 1,
        "digest": hashlib.sha512(body).hexdigest(), "capabilities": {},
    }
    with HTTPServer(("127.0.0.1", 0), Handler) as server:
        metadata["path"] = f"http://127.0.0.1:{server.server_port}/artifact?token=PRIVATE_TOKEN"
        manifest.write_text(json.dumps(metadata))
        with ThreadPoolExecutor(max_workers=1) as pool:
            future = pool.submit(server.serve_forever)
            try:
                manager.install(str(manifest))
            finally:
                server.shutdown()
            future.result(timeout=5)
    installed = manager.list()
    assert "PRIVATE_TOKEN" not in json.dumps(installed) + registry.read_text()
    artifact = installed[0]["artifacts"][0]
    assert artifact["manifest"]["path"] == Path(artifact["library_path"]).name
    source = tmp_path / "too-large"
    with source.open("wb") as stream:
        stream.truncate(512 * 1024 * 1024 + 1)
    metadata["path"] = str(source)
    manifest.write_text(json.dumps(metadata))
    with pytest.raises(ExtensionError) as failure:
        manager.install(str(manifest))
    assert failure.value.kind == "ArtifactTooLarge"
    assert manager.list() == installed


@pytest.mark.parametrize("non_utf8", [False, pytest.param(True, marks=pytest.mark.skipif(os.name == "nt" or sys.platform == "darwin", reason="Filesystem must allow non-UTF-8 byte names"))])
def test_observer_snapshots_preserve_json_and_filesystem_paths(tmp_path, non_utf8):
    capability = "ga4gh.service-info.observer"
    name = "python-observer-raw"
    library = compile_fixture(tmp_path, name, observer=True)
    manager = ExtensionManager(str(tmp_path / "registry.json"), str(tmp_path / "artifacts"))
    install(manager, tmp_path, name, library, capabilities={"test":[1, 2], capability:[1]})
    body = b'{"id":"i","name":"n","version":"1","type":{"group":"g","artifact":"a","version":"1"},"organization":{"name":"o","url":"https://o.example"},"large":18446744073709551616012345,"decimal":1.2300,"small":1e-400}'

    class Handler(BaseHTTPRequestHandler):
        def do_GET(self):
            self.send_response(200)
            self.send_header("Content-Length", str(len(body)))
            self.end_headers()
            self.wfile.write(body)

        def log_message(self, *args):
            pass

    server = HTTPServer(("127.0.0.1", 0), Handler)
    thread = threading.Thread(target=server.serve_forever, daemon=True)
    thread.start()
    temporary = os.fsencode(tmp_path) + os.sep.encode() + (b"temp-\xff" if non_utf8 else b"temp")
    os.mkdir(temporary)
    directory = os.fsdecode(temporary)
    # Supply TMPDIR at process creation: no global environment mutation while
    # the SDK's native runtime/background threads are running.
    environment = dict(os.environ, TMPDIR=directory, TMP=directory, TEMP=directory)
    script = r"""
from decimal import Decimal
import json
import os
from pathlib import Path
import sys
from ga4gh_sdk import Configuration, ExtensionManager, ServiceInfo
root, endpoint, body, expected_temp = sys.argv[1:]
manager = ExtensionManager(str(Path(root) / "registry.json"), str(Path(root) / "artifacts"))
manager.enable("python-observer-raw")
capability = "ga4gh.service-info.observer"
resolved = manager.resolve("python-observer-raw", capabilities={capability:[1]})
observer = manager.create_instance(resolved, b"{}")
try:
    ServiceInfo(Configuration(endpoint)).with_observers([observer] * 17)
except ValueError as error:
    assert "maximum 16" in str(error)
else:
    raise AssertionError("Excess observer instances were accepted")
reader = ServiceInfo(Configuration(endpoint)).with_observers([observer])
reader.get_service_info()
record, = reader.extension_records()
assert record["error"] is None
assert record["result"] == body
parsed = json.loads(record["result"], parse_float=Decimal)
assert parsed["large"] == 18446744073709551616012345
assert parsed["small"] == Decimal("1e-400")
assert parsed["decimal"].as_tuple().exponent == -4
artifact, = record["artifacts"]
assert isinstance(artifact["temporary_path"], str)
assert os.fsencode(artifact["temporary_path"]).startswith(os.fsencode(expected_temp) + os.sep.encode())
assert Path(artifact["temporary_path"]).read_bytes() == body.encode()
assert artifact["content"] == body
"""
    try:
        subprocess.run([sys.executable, "-c", script, str(tmp_path),
                        f"http://127.0.0.1:{server.server_port}", body.decode(), directory],
                       env=environment, check=True, capture_output=True, text=True)
    finally:
        server.shutdown()
        thread.join()
        server.server_close()


def test_extension_manager_and_method_errors(tmp_path):
    with pytest.raises(ExtensionError):
        ExtensionManager(str(tmp_path), str(tmp_path / "artifacts"))
    manager = ExtensionManager(str(tmp_path / "registry.json"), str(tmp_path / "artifacts"))
    for call in (
        lambda: manager.enable("missing"),
        lambda: manager.disable("missing"),
        lambda: manager.remove("missing"),
        lambda: manager.select("missing", "0" * 128),
        lambda: manager.resolve("missing"),
    ):
        with pytest.raises(ExtensionError) as failure:
            call()
        assert failure.value.kind == "Missing"

    library = compile_fixture(tmp_path, "python-err-fixture")
    install(manager, tmp_path, "python-err-fixture", library)
    manager.enable("python-err-fixture")
    resolved = manager.resolve("python-err-fixture", capabilities={"test": [1, 2]})
    instance = manager.create_instance(resolved, b"cfg")
    with pytest.raises(ExtensionError):
        instance.method("missing", "op")
    failing_method = instance.method("test", "fail")
    with pytest.raises(ExtensionError) as failure:
        failing_method.call(b"SECRET")
    assert failure.value.kind == "InvocationFailed"
    assert failure.value.private_payload == b"SECRET"

    artifact_dir = tmp_path / "artifacts"
    for item in artifact_dir.rglob("library*"):
        item.unlink()
    with pytest.raises(ExtensionError):
        manager.load(resolved)


def test_service_info_observer_errors_in_extension_records(tmp_path):
    from ga4gh_sdk import Configuration, ServiceInfo

    capability = "ga4gh.service-info.observer"
    echo_lib = compile_fixture(tmp_path, "python-observer-err", observer=True)
    bad_source = tmp_path / "bad_observer.c"
    bad_source.write_text(
        f"""
#include "ga4gh_extension.h"
#include <stdlib.h>
#include <string.h>
#ifdef _WIN32
#define EXPORT __declspec(dllexport)
#else
#define EXPORT __attribute__((visibility("default")))
#endif
static const char descriptor[] = "{{\\"name\\":\\"bad-observer\\",\\"version\\":\\"1.0.0\\",\\"target\\":\\"{ExtensionManager.host_target()}\\",\\"abi_version\\":1,\\"capabilities\\":{{\\"ga4gh.service-info.observer\\":[1]}}}}";
static int32_t create_inst(Ga4ghBytes c, void **h, Ga4ghOwnedBytes *e) {{
    (void)c;
    *e = (Ga4ghOwnedBytes){{NULL, 0}};
    *h = malloc(1);
    return 0;
}}
static int32_t inv(void *h, Ga4ghBytes cap, uint32_t r, Ga4ghBytes op, Ga4ghBytes i, Ga4ghOwnedBytes *o) {{
    (void)h; (void)cap; (void)r; (void)op; (void)i;
    const char *msg = "not-json";
    o->len = strlen(msg);
    o->data = malloc(o->len);
    memcpy(o->data, msg, o->len);
    return 0;
}}
static void dest(void *h) {{ free(h); }}
static void free_b(void *h, Ga4ghOwnedBytes b) {{ (void)h; free(b.data); }}
static const Ga4ghExtensionApiV1 api = {{
    {{1, sizeof(Ga4ghExtensionApiV1)}},
    {{(const uint8_t *)descriptor, sizeof(descriptor) - 1}},
    create_inst, inv, dest, free_b
}};
EXPORT const Ga4ghExtensionApiV1 *ga4gh_extension_get_api_v1(void) {{ return &api; }}
""".strip()
    )
    suffix = ".dll" if os.name == "nt" else ".dylib" if sys.platform == "darwin" else ".so"
    bad_lib = tmp_path / f"bad-observer-1.0.0{suffix}"
    compiler = shlex.split(os.environ.get("CC") or sysconfig.get_config_var("CC") or "cc")
    if os.name == "nt":
        cmd = ["cl", "/LD", f"/Fe:{bad_lib}", f"/I{ROOT / 'extension-abi/include'}", str(bad_source)]
    else:
        cmd = compiler + ["-dynamiclib" if sys.platform == "darwin" else "-shared", "-fPIC", "-o", str(bad_lib), "-I", str(ROOT / "extension-abi/include"), str(bad_source)]
    subprocess.run(cmd, cwd=tmp_path, check=True, capture_output=True)

    manager = ExtensionManager(str(tmp_path / "registry.json"), str(tmp_path / "artifacts"))
    install(manager, tmp_path, "python-observer-err", echo_lib, capabilities={"test": [1, 2], capability: [1]})
    install(manager, tmp_path, "bad-observer", bad_lib, capabilities={capability: [1]})
    manager.enable("python-observer-err")
    manager.enable("bad-observer")
    ext_obs = manager.create_instance(manager.resolve("python-observer-err", capabilities={capability: [1]}), b"empty-error")
    bad_obs = manager.create_instance(manager.resolve("bad-observer", capabilities={capability: [1]}), b"{}")

    body = b'{"id":"i","name":"n","version":"1","type":{"group":"g","artifact":"a","version":"1"},"organization":{"name":"o","url":"https://o.example"}}'

    class Handler(BaseHTTPRequestHandler):
        def do_GET(self):
            self.send_response(200)
            self.send_header("Content-Length", str(len(body)))
            self.end_headers()
            self.wfile.write(body)

        def log_message(self, *args):
            pass

    with HTTPServer(("127.0.0.1", 0), Handler) as server:
        with ThreadPoolExecutor(max_workers=1) as pool:
            future = pool.submit(server.serve_forever)
            try:
                reader = ServiceInfo(Configuration(f"http://127.0.0.1:{server.server_port}")).with_observers([ext_obs, bad_obs])
                reader.get_service_info()
            finally:
                server.shutdown()
            future.result(timeout=5)
    records = {record["provider"]: record for record in reader.extension_records()}
    assert records["python-observer-err"]["result"] is None
    assert records["python-observer-err"]["error"] == {"kind": "InvocationFailed", "status": 3}
    assert records["bad-observer"]["result"] is None
    assert records["bad-observer"]["error"] == {"kind": "ObserverFailure"}
