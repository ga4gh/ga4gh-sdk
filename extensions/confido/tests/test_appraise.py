"""The existing Python SDK invokes the same native method as Rust."""
import base64
from concurrent.futures import ThreadPoolExecutor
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
        envelope = json.loads(Path(__file__).with_name("synthetic.json").read_bytes())
        evidence = json.loads(base64.b64decode(envelope["inputs"]["report"]))
        document = {"id":"peer-id", "name":"service", "version":"1",
                    "type":{"group":"g","artifact":"tes","version":"1"},
                    "organization":{"name":"o","url":"https://o.example"}, "attestation":evidence}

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
                    observer = manager.create_instance(resolved, Path(__file__).with_name("observer-configuration.json").read_bytes())
                    endpoint = f"http://127.0.0.1:{server.server_port}"
                    reader = ServiceInfo(Configuration(endpoint)).with_observers([observer])
                    reader.get_service_info()
                    record, = reader.extension_records()
                    self.assertEqual(record["endpoint"], endpoint + "/service-info")
                    self.assertIsNone(record["error"])
                    self.assertEqual(json.loads(record["result"])["status"], "verified")
                    self.assertEqual(json.loads(record["artifacts"][0]["content"]), evidence)
                    path = Path(record["artifacts"][0]["temporary_path"])
                    self.assertEqual(path.read_text(), record["artifacts"][0]["content"])
                    del document["attestation"]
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

    def test_native_appraisal_and_rust_parity(self):
        cases = json.loads(Path(os.environ["GA4GH_CONFIDO_PARITY"]).read_bytes())
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            instance = method = None
            try:
                manager = ExtensionManager(str(root / "registry.json"), str(root / "installed"))
                manager.install(os.environ["GA4GH_CONFIDO_MANIFEST"])
                manager.enable("confido")
                resolved = manager.resolve("confido", capabilities={CAPABILITY: [1]})
                instance = manager.create_instance(resolved, b"{}")
                with self.assertRaises(ExtensionError):
                    manager.resolve("confido", capabilities={CAPABILITY: [2]})

                def check(case):
                    if "configuration" in case:
                        with self.assertRaises(ExtensionError) as error:
                            manager.create_instance(resolved, base64.b64decode(case["configuration"]))
                        self.assertEqual(error.exception.kind, "InitializationFailed")
                        self.assertEqual(error.exception.status, case["error_status"])
                        self.assertNotIn("PRIVATE_BAD_CONFIGURATION", str(error.exception) + repr(error.exception))
                        return
                    if "error_status" in case:
                        with self.assertRaises(ExtensionError) as error:
                            instance.invoke(CAPABILITY, "appraise", base64.b64decode(case["input"]))
                        self.assertEqual(error.exception.status, case["error_status"])
                        return
                    result = json.loads(instance.invoke(CAPABILITY, "appraise",
                        base64.b64decode(case["input"]), max_output_bytes=1 << 20))
                    self.assertEqual(result, case["result"])

                with ThreadPoolExecutor(max_workers=3) as pool:
                    list(pool.map(check, cases))
                with self.assertRaises(ExtensionError) as error:
                    instance.invoke(CAPABILITY, "appraise", b"PRIVATE_BAD_INPUT")
                self.assertEqual(error.exception.status, 1)
                self.assertNotIn("PRIVATE_BAD_INPUT", str(error.exception) + repr(error.exception))
                with self.assertRaises(ExtensionError) as error:
                    instance.invoke(CAPABILITY, "verify_bound", base64.b64decode(cases[0]["input"]))
                self.assertEqual(error.exception.status, 2)
                method = instance.method(CAPABILITY, "appraise")
                manager.disable("confido")
                with self.assertRaises(ExtensionError):
                    manager.create_instance(resolved, b"{}")
                del manager, instance
                self.assertEqual(json.loads(method.call(base64.b64decode(cases[0]["input"]))), cases[0]["result"])

            finally:
                # A bound method pins the instance/module after manager deletion.
                method = instance = None


if __name__ == "__main__":
    unittest.main()
