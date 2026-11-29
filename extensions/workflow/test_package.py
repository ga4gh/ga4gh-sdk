"""The provider wrapper selects workflow; shared packaging tests live in utils."""

from pathlib import Path
import runpy
import sys
import unittest
from unittest.mock import patch

sys.path.insert(0, str(Path(__file__).resolve().parents[2] / "utils"))


class WorkflowPackageTest(unittest.TestCase):
    def test_wrapper_selects_workflow(self):
        script = Path(__file__).resolve().with_name("package.py")
        with patch("extension_package.main") as main:
            runpy.run_path(str(script), run_name="__main__")
        self.assertEqual(main.call_args.kwargs["project_dir"], script.parent)
        self.assertEqual(main.call_args.kwargs["cargo_package"], "ga4gh-workflow-extension")
        self.assertEqual(main.call_args.kwargs["library_target"], "ga4gh_workflow_extension")
        main.assert_called_once()
