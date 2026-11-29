"""The existing Python SDK invokes the same native method as Rust."""
import base64
from concurrent.futures import ThreadPoolExecutor
import json
import os
from pathlib import Path
import tempfile
import unittest

from ga4gh_sdk import ExtensionError, ExtensionManager

CAPABILITY = "ga4gh.attestation.verifier"


class ConfidoIntegration(unittest.TestCase):
    def test_native_appraisal_and_rust_parity(self):
        cases = json.loads(Path(os.environ["GA4GH_CONFIDO_PARITY"]).read_bytes())
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            manager = ExtensionManager(str(root / "registry.json"), str(root / "installed"))
            manager.install(os.environ["GA4GH_CONFIDO_MANIFEST"])
            manager.enable("confido")
            resolved = manager.resolve("confido", capabilities={CAPABILITY: [1]})
            instance = manager.create_instance(resolved, b"{}")
            with self.assertRaises(ExtensionError):
                manager.resolve("confido", capabilities={CAPABILITY: [2]})

            def check(case):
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


if __name__ == "__main__":
    unittest.main()
