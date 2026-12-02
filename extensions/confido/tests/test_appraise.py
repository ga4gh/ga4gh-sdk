"""The existing Python SDK invokes the same native method as Rust."""
import base64
import json
import os
from pathlib import Path
import tempfile
import threading
import unittest
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

from ga4gh_sdk import Configuration, ExtensionError, ExtensionManager, ServiceInfo

CAPABILITY = "ga4gh.attestation.verifier"


class ConfidoIntegration(unittest.TestCase):
    def test_service_info_observer_stores_evidence_and_replaces_missing_status(self):
        evidence = {"sdk_marker": [1, 2]}
        document = {"id":"peer-id", "name":"service", "version":"1",
                    "type":{"group":"g","artifact":"tes","version":"1"},
                    "organization":{"name":"o","url":"https://o.example"}, "evidence":evidence}

        class Handler(BaseHTTPRequestHandler):
            def do_GET(self):
                body = json.dumps(document).encode()
                self.send_response(200)
                self.send_header("Content-Length", str(len(body)))
                self.end_headers()
                self.wfile.write(body)

            def log_message(self, *args):
                pass

        server = ThreadingHTTPServer(("127.0.0.1", 0), Handler)
        thread = threading.Thread(target=server.serve_forever)
        thread.start()
        try:
            with tempfile.TemporaryDirectory() as directory:
                root = Path(directory)
                reader = observer = None
                try:
                    manager = ExtensionManager(str(root / "registry.json"), str(root / "installed"))
                    manager.install(os.environ["GA4GH_CONFIDO_MANIFEST"])
                    manager.enable("confido")
                    capability = "ga4gh.service-info.observer"
                    resolved = manager.resolve("confido", capabilities={capability:[1]})
                    observer = manager.create_instance(resolved, b"{}")
                    endpoint = f"http://127.0.0.1:{server.server_port}"
                    reader = ServiceInfo(Configuration(endpoint)).with_observers([observer])
                    reader.get_service_info()
                    record, = reader.extension_records()
                    self.assertEqual(record["endpoint"], endpoint + "/service-info")
                    self.assertIsNone(record["error"])
                    self.assertEqual(json.loads(record["result"])["status"], "not_appraised")
                    self.assertEqual(json.loads(record["artifacts"][0]["content"]), evidence)
                    path = Path(record["artifacts"][0]["temporary_path"])
                    self.assertEqual(path.read_text(), record["artifacts"][0]["content"])
                    del document["evidence"]
                    reader.get_service_info()
                    latest, = reader.extension_records()
                    self.assertEqual(json.loads(latest["result"])["status"], "missing_evidence")
                    self.assertEqual(latest["artifacts"], [])
                    self.assertFalse(path.exists())
                    self.assertEqual(json.loads(record["artifacts"][0]["content"]), evidence)
                finally:
                    # Release the module before TemporaryDirectory removes its
                    # installed DLL, including when an assertion raises.
                    reader = observer = None
        finally:
            server.shutdown()
            thread.join()
            server.server_close()

    def test_real_service_info_appraisal_retains_exact_source(self):
        import hashlib
        fixtures = Path(os.environ["GA4GH_CONFIDO_FIXTURES"])
        for name in ["measured", "strict-negative"]:
            source = (fixtures / name / "wire.json").read_text()
            configuration = (fixtures / name / "configuration.json").read_bytes()
            body = ('{"id":"peer","name":"service","version":"1",'
                    '"type":{"group":"g","artifact":"tes","version":"1"},'
                    '"organization":{"name":"o","url":"https://o.example"},'
                    '"evidence":' + source + ',"policy":"PEER_POLICY"}').encode()

            class Handler(BaseHTTPRequestHandler):
                def do_GET(self):
                    self.send_response(200)
                    self.send_header("Content-Length", str(len(body)))
                    self.end_headers()
                    self.wfile.write(body)

                def log_message(self, *args):
                    pass

            server = ThreadingHTTPServer(("127.0.0.1", 0), Handler)
            thread = threading.Thread(target=server.serve_forever)
            thread.start()
            try:
                with tempfile.TemporaryDirectory() as directory:
                    root = Path(directory)
                    manager = ExtensionManager(str(root / "registry.json"), str(root / "installed"))
                    manager.install(os.environ["GA4GH_CONFIDO_MANIFEST"])
                    manager.enable("confido")
                    resolved = manager.resolve("confido", capabilities={"ga4gh.service-info.observer":[1]})
                    observer = manager.create_instance(resolved, configuration)
                    reader = ServiceInfo(Configuration(f"http://127.0.0.1:{server.server_port}")).with_observers([observer])
                    reader.get_service_info()
                    record, = reader.extension_records()
                    self.assertIsNone(record["error"])
                    result = json.loads(record["result"])
                    self.assertEqual(result["source_sha256"], hashlib.sha256(source.encode()).hexdigest())
                    claims = result["ear"]["claims"]["submods"]["SEVSNP"]
                    self.assertEqual(claims["ear.status"], "contraindicated" if name.endswith("negative") else "affirming")
                    self.assertEqual(record["artifacts"][0]["content"], source)
                    reader = observer = None
            finally:
                server.shutdown()
                thread.join()
                server.server_close()

    def test_native_appraisal_and_rust_parity(self):
        import hashlib
        import zipfile
        import io
        cases = json.loads(Path(os.environ["GA4GH_CONFIDO_PARITY"]).read_bytes())
        fixtures = Path(os.environ["GA4GH_CONFIDO_FIXTURES"])
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            manager = ExtensionManager(str(root / "registry.json"), str(root / "installed"))
            manager.install(os.environ["GA4GH_CONFIDO_MANIFEST"])
            manager.enable("confido")
            resolved = manager.resolve("confido", capabilities={CAPABILITY: [2]})
            for case in cases:
                fixture = fixtures / case["name"]
                configuration = json.loads((fixture / "configuration.json").read_bytes())
                request = (fixture / "request.json").read_bytes()
                instance = manager.create_instance(resolved, json.dumps(configuration).encode())
                result = json.loads(instance.invoke(CAPABILITY, "appraise", request, max_output_bytes=1 << 20))
                claims = result["claims"]["submods"]["SEVSNP"]
                self.assertEqual(claims["ear.status"], case["status"])
                association = claims["ear.veraison.annotated-evidence"]["confido-native-v4"]
                self.assertEqual(association, case["association"])
                self.assertEqual(association["request_sha256"], hashlib.sha256(request).hexdigest())
                admission = {"request_base64": base64.b64encode(request).decode(), "token":result["token"]}
                self.assertEqual(json.loads(instance.invoke(CAPABILITY, "admit", json.dumps(admission).encode())), result)
                if case["name"] == "measured":
                    # Admission's envelope must fit base64 expansion without
                    # relaxing the native request's original 16 MiB bound.
                    large_request = request.ljust(16 << 20, b" ")
                    large_result = json.loads(instance.invoke(CAPABILITY, "appraise", large_request))
                    envelope = json.dumps({"request_base64":base64.b64encode(large_request).decode(),
                                           "token":large_result["token"]}).encode()
                    self.assertGreater(len(envelope), 16 << 20)
                    self.assertEqual(json.loads(instance.invoke(CAPABILITY, "admit", envelope)), large_result)
                # Caller keys/expectations are independently configured. No private
                # native signing configuration is needed for result admission.
                del configuration["appraisal"]["native"]
                configuration["appraisal"]["selection"]["verifier_key"] = [0] * 32
                admission_only = manager.create_instance(resolved, json.dumps(configuration).encode())
                with self.assertRaises(ExtensionError) as error:
                    admission_only.invoke(CAPABILITY, "admit", json.dumps(admission).encode())
                self.assertEqual(error.exception.status, 5)
                instance = admission_only = None
            instance = manager.create_instance(resolved, b"{}")
            notices = json.loads(instance.invoke(CAPABILITY, "notices", b"", max_output_bytes=16 << 20))
            with zipfile.ZipFile(io.BytesIO(base64.b64decode(notices["archive_base64"]))) as archive:
                self.assertGreater(len(archive.namelist()), 5)
            with self.assertRaises(ExtensionError) as error:
                instance.invoke(CAPABILITY, "verify_bound", b"{}")
            self.assertEqual(error.exception.status, 2)
            instance = None


if __name__ == "__main__":
    unittest.main()
