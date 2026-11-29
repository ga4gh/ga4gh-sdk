"""Shared packager contracts; run make extension-package-tests."""

import copy
import hashlib
import io
import json
import os
from pathlib import Path
import subprocess
import tempfile
import unittest
from unittest.mock import patch

from extension_package import main, package_native_extension, publish


class PackageTest(unittest.TestCase):
    def setUp(self):
        temporary = tempfile.TemporaryDirectory()
        self.addCleanup(temporary.cleanup)
        self.root = Path(temporary.name).resolve()
        self.project = self.root / "provider"
        self.project.mkdir()
        (self.project / "Cargo.toml").write_text("[package]\nname='selected-provider'\n")
        self.readme = self.project / "README.md"
        self.readme.write_bytes(b"Install this provider.")
        self.artifact = self.root / "selected_native.so"
        self.artifact.write_bytes(b"native library bytes")
        self.descriptor = self.root / "descriptor.json"
        self.descriptor.write_text(json.dumps({
            "name": "selected-provider", "version": "1.0.0", "abi_version": 1,
            "target": "test-target", "capabilities": {"example": [1]},
            "capability_metadata": {"example": {"1": {"opaque": "unchanged"}}},
        }))
        self.destination = self.root / "output directory; not a command"
        self.build = {
            "reason": "compiler-artifact", "package_id": "selected-package-id",
            "manifest_path": str(self.project / "Cargo.toml"),
            "target": {"name": "selected_native", "crate_types": ["cdylib"]},
            "filenames": [str(self.artifact), str(self.root / "selected_native.rlib")],
        }
        self.script = {
            "reason": "build-script-executed", "package_id": "selected-package-id",
            "out_dir": str(self.root),
        }

    def package(self, messages, **options):
        output = "\n".join(json.dumps(message) for message in messages)
        with patch("extension_package.subprocess.check_output", return_value=output):
            return package_native_extension(
                project_dir=self.project, cargo_package="selected-provider",
                library_target="selected_native", destination=self.destination,
                **options,
            )

    def test_destination_and_cargo_environment_do_not_enter_build_command(self):
        for options, profile in [(["--debug"], []), ([], ["--release"])]:
            with self.subTest(options=options), \
                    patch.dict(os.environ, {"CARGO": "other-build-tool", "CARGO_TARGET_DIR": "custom-target"}), \
                    patch("sys.argv", ["package.py", str(self.destination), *options]), \
                    patch("extension_package.subprocess.check_output", side_effect=OSError) as build:
                with self.assertRaises(OSError):
                    main(project_dir=self.project, cargo_package="selected-provider",
                         library_target="selected_native")
                build.assert_called_once_with([
                    "cargo", "build", "--locked", "--package", "selected-provider",
                    "--lib", "--message-format=json-render-diagnostics", *profile,
                ], cwd=self.project, text=True, encoding="utf-8", shell=False)
                # No env override is passed: Cargo inherits target settings.
                self.assertFalse(self.destination.exists())

    def test_cli_preserves_provider_destination_output_conventions(self):
        output = "\n".join(json.dumps(message) for message in [self.build, self.script])
        previous_cwd = Path.cwd()
        try:
            os.chdir(self.root)
            for resolved in [False, True]:
                with self.subTest(resolved=resolved), \
                        patch("sys.argv", ["package.py", "relative output", "--debug"]), \
                        patch("extension_package.subprocess.check_output", return_value=output), \
                        patch("builtins.print") as printed:
                    main(project_dir=self.project, cargo_package="selected-provider",
                         library_target="selected_native", resolve_destination=resolved)
                    destination = self.root / "relative output" if resolved else Path("relative output")
                    printed.assert_called_once_with(destination / "manifest.json")
        finally:
            os.chdir(previous_cwd)

    def test_matching_project_target_and_crate_type_select_the_library_and_descriptor(self):
        dependency = copy.deepcopy(self.build)
        dependency.update(package_id="dependency", manifest_path=str(self.root / "dependency/Cargo.toml"))
        binary = copy.deepcopy(self.build)
        binary["target"]["crate_types"] = ["bin"]
        other_target = copy.deepcopy(self.build)
        other_target["target"]["name"] = "different_target"
        wrong_script = dict(self.script, package_id="dependency", out_dir="not-the-provider")
        manifest_path = self.package([
            dependency, wrong_script, binary, other_target, self.build, self.script,
        ])
        manifest = json.loads(manifest_path.read_text())
        original = json.loads(self.descriptor.read_text())
        self.assertEqual(manifest, dict(
            original, manifest_version=1,
            path=f"selected_native-{hashlib.sha512(self.artifact.read_bytes()).hexdigest()}.so",
            digest=hashlib.sha512(self.artifact.read_bytes()).hexdigest(),
        ))
        self.assertEqual((self.destination / manifest["path"]).read_bytes(), self.artifact.read_bytes())
        self.assertFalse(Path(manifest["path"]).is_absolute())
        self.assertEqual((self.destination / "README.md").read_bytes(), self.readme.read_bytes())

    def test_custom_readme_and_all_native_suffixes(self):
        custom = self.project / "INSTALL.md"
        custom.write_bytes(b"Custom instructions.")
        for suffix in [".so", ".dylib", ".dll"]:
            with self.subTest(suffix=suffix):
                artifact = self.artifact.with_suffix(suffix)
                artifact.write_bytes(b"native library bytes")
                build = dict(self.build, filenames=[str(artifact)])
                manifest = json.loads(self.package([build, self.script], readme="INSTALL.md").read_text())
                self.assertTrue(manifest["path"].endswith(suffix))
                self.assertEqual((self.destination / "README.md").read_bytes(), custom.read_bytes())

    def test_missing_or_ambiguous_artifacts_do_not_publish(self):
        cases = [
            ([self.script], "compiler artifact"),
            ([self.build, self.build, self.script], "compiler artifact"),
            ([self.build], "build-script descriptor"),
            ([self.build, self.script, self.script], "build-script descriptor"),
            ([dict(self.build, filenames=["only.rlib"]), self.script], "native library"),
            ([dict(self.build, filenames=["one.so", "two.dll"]), self.script], "native library"),
        ]
        for messages, error in cases:
            with self.subTest(error=error), self.assertRaisesRegex(ValueError, error):
                self.package(messages)
            self.assertFalse(self.destination.exists())

    def test_failed_build_preserves_previous_package(self):
        manifest_path = publish(self.destination, self.artifact, self.descriptor, self.readme)
        previous = manifest_path.read_bytes()
        manifest = json.loads(previous)
        library = self.destination / manifest["path"]
        with patch("extension_package.subprocess.check_output", side_effect=subprocess.CalledProcessError(7, ["cargo"])):
            with self.assertRaises(subprocess.CalledProcessError):
                package_native_extension(
                    project_dir=self.project, cargo_package="selected-provider",
                    library_target="selected_native", destination=self.destination,
                )
        self.assertEqual(manifest_path.read_bytes(), previous)
        self.assertEqual(library.read_bytes(), b"native library bytes")

    def test_interrupted_rebuild_preserves_published_artifact(self):
        self.artifact.write_bytes(b"first")
        self.readme.write_bytes(b"first instructions")
        manifest_path = publish(self.destination, self.artifact, self.descriptor, self.readme)
        previous = json.loads(manifest_path.read_text())
        self.artifact.write_bytes(b"second")
        self.readme.write_bytes(b"second instructions")
        replace = Path.replace

        def interrupt(source, target):
            if target == manifest_path:
                raise OSError("interrupted before manifest publication")
            return replace(source, target)

        with patch.object(Path, "replace", interrupt), self.assertRaises(OSError):
            publish(self.destination, self.artifact, self.descriptor, self.readme)
        self.assertEqual(json.loads(manifest_path.read_text()), previous)
        # Preserve the existing manifest-last contract: README is a convenience
        # copy and is not a transactionally selected/versioned package member.
        self.assertEqual((self.destination / "README.md").read_bytes(), b"second instructions")
        publish(self.destination, self.artifact, self.descriptor, self.readme)
        current = json.loads(manifest_path.read_text())
        for record, expected in [(previous, b"first"), (current, b"second")]:
            self.assertEqual((self.destination / record["path"]).read_bytes(), expected)
            self.assertEqual(record["digest"], hashlib.sha512(expected).hexdigest())

    def test_oversized_and_growing_artifacts_leave_previous_package_selected(self):
        manifest_path = publish(self.destination, self.artifact, self.descriptor, self.readme)
        previous = manifest_path.read_bytes()
        old_library = self.destination / json.loads(previous)["path"]
        with patch("extension_package.MAX_ARTIFACT_BYTES", 4):
            self.artifact.write_bytes(b"large")
            with self.assertRaisesRegex(ValueError, "installation size limit"):
                publish(self.destination, self.artifact, self.descriptor, self.readme)
            self.artifact.write_bytes(b"ok")
            original_open = Path.open

            def growing_source(path, mode="r", *args, **kwargs):
                if path == self.artifact and mode == "rb":
                    return io.BytesIO(b"grew beyond the stat size")
                return original_open(path, mode, *args, **kwargs)

            with patch.object(Path, "open", growing_source):
                with self.assertRaisesRegex(ValueError, "installation size limit"):
                    publish(self.destination, self.artifact, self.descriptor, self.readme)
        self.assertEqual(manifest_path.read_bytes(), previous)
        self.assertEqual(old_library.read_bytes(), b"native library bytes")

    def test_invalid_descriptor_preserves_previous_manifest(self):
        manifest_path = publish(self.destination, self.artifact, self.descriptor, self.readme)
        previous = manifest_path.read_bytes()
        self.descriptor.write_text("[]")
        with self.assertRaisesRegex(ValueError, "JSON object"):
            publish(self.destination, self.artifact, self.descriptor, self.readme)
        self.assertEqual(manifest_path.read_bytes(), previous)


if __name__ == "__main__":
    unittest.main()
