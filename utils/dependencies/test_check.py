"""Observable policy violations and independent-consumer resolution checks."""

from pathlib import Path
import tempfile
import unittest

import check


class DependencyPolicyTests(unittest.TestCase):
    def setUp(self):
        self.temporary = tempfile.TemporaryDirectory()
        self.addCleanup(self.temporary.cleanup)
        self.root = Path(self.temporary.name)
        self.files = set()
        self.write("Cargo.toml", '[workspace]\nmembers=["member"]\nexclude=["examples/consumer"]\n[workspace.dependencies]\nserde="1"\n')
        self.write("pyproject.toml", '[tool.uv.workspace]\nmembers=["python"]\n')
        self.write("docs/dependency-management.md", "examples/consumer is independent")
        self.write("member/Cargo.toml", '[dependencies]\nserde.workspace=true\n')
        self.write("python/pyproject.toml", '[project]\nname="example"\n')

    def write(self, name, content):
        path = self.root / name
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(content)
        self.files.add(name)

    def errors(self):
        return "\n".join(check.check(self.root, self.files))

    def test_inherited_requirements_and_documented_consumer_pass(self):
        self.write("examples/consumer/Cargo.toml", '[workspace]\n[dependencies]\nserde="1"\n')
        self.assertEqual(self.errors(), "")
        self.write("Cargo.toml", (self.root / "Cargo.toml").read_text().replace('serde="1"', 'serde="1.0.220"'))
        self.assertEqual(self.errors(), "")

    def test_new_private_workspace_and_lock_are_rejected(self):
        self.write("extensions/new/Cargo.toml", "[workspace]\n")
        self.write("extensions/new/Cargo.lock", "")
        errors = self.errors()
        self.assertIn("register the crate", errors)
        self.assertIn("remove the private [workspace]", errors)
        self.assertIn("use the workspace lock", errors)

    def test_target_dependency_cannot_bypass_inheritance(self):
        self.write("member/Cargo.toml", '[target.\'cfg(windows)\'.dependencies]\nserde="1"\n')
        self.assertIn("inherit target.cfg(windows).dependencies.serde", self.errors())

    def test_python_tool_groups_and_secondary_locks_are_rejected(self):
        self.write("python/pyproject.toml", '[dependency-groups]\ntest=["pytest"]\n')
        self.write("python/uv.lock", "")
        self.assertIn("keep tool groups", self.errors())
        self.assertIn("use the workspace lock", self.errors())

    def test_unregistered_python_package_is_rejected(self):
        self.write("other/pyproject.toml", '[project]\nname="other"\n')
        self.assertIn("register the package", self.errors())

    def test_workflow_cannot_copy_the_selected_maturin_version(self):
        self.write(".github/workflows/wheels.yml", "maturin-version: v1.16.0\n")
        self.assertIn("derive maturin-version", self.errors())

    def test_consumer_must_use_the_root_dependency_versions(self):
        self.write("Cargo.lock", '[[package]]\nname="serde"\nversion="1.0.220"\nsource="registry+test"\n')
        self.write("examples/consumer/Cargo.toml", '[package]\nname="consumer"\n')
        self.write("examples/consumer/Cargo.lock", (self.root / "Cargo.lock").read_text() + '[[package]]\nname="consumer"\nversion="0.1.0"\n')
        directory = self.root / "examples/consumer"
        self.assertEqual(check.check_consumer(self.root, directory), [])
        self.write("examples/consumer/Cargo.lock", (directory / "Cargo.lock").read_text().replace('1.0.220', '1.0.221'))
        self.assertTrue(check.check_consumer(self.root, directory))


if __name__ == "__main__":
    unittest.main()
