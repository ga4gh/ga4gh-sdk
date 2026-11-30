"""The provider wrapper selects confido; shared packaging tests live in utils."""

from pathlib import Path
import runpy
import subprocess
import tempfile
import sys
import unittest
from unittest.mock import patch

sys.path.insert(0, str(Path(__file__).resolve().parents[2] / "utils"))


class ConfidoPackageTest(unittest.TestCase):
    def test_wrapper_selects_confido(self):
        script = Path(__file__).resolve().with_name("package.py")
        with patch("extension_package.main") as main:
            runpy.run_path(str(script), run_name="__main__")
        self.assertEqual(main.call_args.kwargs["project_dir"], script.parent)
        self.assertEqual(main.call_args.kwargs["cargo_package"], "ga4gh-confido-extension")
        self.assertEqual(main.call_args.kwargs["library_target"], "ga4gh_confido_extension")
        main.assert_called_once()

    def test_wrapper_imports_helper_from_outside_the_checkout(self):
        script = Path(__file__).resolve().with_name("package.py")
        with tempfile.TemporaryDirectory() as caller:
            # Fixed repository script/current interpreter, isolated imports,
            # literal help flag and no shell or external/service inputs.
            result = subprocess.run(  # nosemgrep: python.lang.security.audit.dangerous-subprocess-use-audit
                [sys.executable, "-I", "-S", str(script), "--help"], cwd=caller,
                capture_output=True, text=True, shell=False, check=True,
            )
        self.assertIn("--debug", result.stdout)
        self.assertIn("destination", result.stdout)
