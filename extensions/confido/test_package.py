"""Native authoring checks: the root source pin and packaged module are coupled."""
import contextlib
import io
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest
from unittest.mock import patch

sys.path.insert(0, str(Path(__file__).resolve().parent))
import package


class ConfidoPackageTest(unittest.TestCase):
    def test_wrapper_embeds_owner_outputs_and_uses_shared_packager(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            with (patch.object(sys, "argv", ["package.py", str(root / "package")]),
                  patch.object(package, "native_source", return_value=root),
                  patch.object(package.platform, "system", return_value="Linux"),
                  patch.object(package.platform, "machine", return_value="x86_64"),
                  patch.object(package.subprocess, "run") as run,
                  patch.object(package, "package_native_extension", return_value=root / "manifest.json") as pack,
                  patch.dict(os.environ), contextlib.redirect_stdout(io.StringIO())):
                package.main()
                self.assertEqual(os.environ["CONFIDO_NATIVE_LIBRARY"], str(root / ".artifacts/native/libconfido.so"))
                self.assertEqual(os.environ["CONFIDO_NATIVE_NOTICES"], str(root / ".artifacts/native/native-notices.zip"))
                self.assertEqual(pack.call_args.kwargs["cargo_package"], "ga4gh-confido-extension")
                self.assertEqual(pack.call_args.kwargs["library_target"], "ga4gh_confido_extension")
                self.assertEqual(len(run.call_args_list), 2)

    def test_source_override_rejects_different_revision_and_dirty_checkout(self):
        for revision, dirty in [("0" * 40, ""), (package.source_dependency()["rev"], " M file")]:
            with patch.object(package.subprocess, "check_output", side_effect=[revision, dirty]):
                with self.assertRaises(ValueError):
                    package.native_source("/unused-confido")

    def test_interrupted_fetch_never_publishes_cache(self):
        with tempfile.TemporaryDirectory() as directory, patch.dict(os.environ, CARGO_TARGET_DIR=directory):
            with patch.object(package.subprocess, "run", side_effect=subprocess.CalledProcessError(1, "git")):
                with self.assertRaises(subprocess.CalledProcessError):
                    package.native_source()
            self.assertEqual(list(Path(directory).iterdir()), [])

    def test_help_from_outside_checkout_needs_no_native_tools(self):
        script = Path(__file__).resolve().with_name("package.py")
        with tempfile.TemporaryDirectory() as caller:
            # Fixed current interpreter/repository script; literal help, no shell.
            result = subprocess.run(  # nosemgrep: python.lang.security.audit.dangerous-subprocess-use-audit
                [sys.executable, "-I", "-S", str(script), "--help"], cwd=caller,
                capture_output=True, text=True, shell=False, check=True,
            )
        self.assertIn("--confido-source", result.stdout)
        self.assertIn("destination", result.stdout)
