"""Generated constraints and tool selections have one lockfile owner."""

from pathlib import Path
import io
import subprocess
import tarfile
import tempfile
import tomllib
import unittest
from unittest.mock import patch

import manage


class ConstraintTests(unittest.TestCase):
    def test_interrupted_staging_preserves_the_previous_constraints(self):
        with tempfile.TemporaryDirectory() as temporary:
            output = Path(temporary) / "constraints.txt"
            output.write_text("previous pins\n")
            write = Path.write_text

            def interrupted(path, text, **kwargs):
                write(path, text[:3], **kwargs)
                raise OSError("interrupted write")

            with patch.object(manage, "CONSTRAINTS", output), patch.object(manage, "export", return_value="new pins\n"):
                with patch.object(Path, "write_text", interrupted):
                    with self.assertRaises(OSError):
                        manage.constraints()
                self.assertEqual(output.read_text(), "previous pins\n")
                self.assertEqual(list(output.parent.iterdir()), [output])

    def test_unknown_group_is_rejected_before_running_a_command(self):
        with patch.object(manage.subprocess, "check_output") as command:
            with self.assertRaisesRegex(ValueError, "dependency groups"):
                manage.export(["--unexpected-option; echo injected"])
            command.assert_not_called()

    def test_failed_publication_preserves_the_previous_constraints(self):
        with tempfile.TemporaryDirectory() as temporary:
            output = Path(temporary) / "constraints.txt"
            output.write_text("previous pins\n")
            with patch.object(manage, "CONSTRAINTS", output), patch.object(manage, "export", return_value="new pins\n"):
                with patch.object(Path, "replace", side_effect=OSError("interrupted publication")):
                    with self.assertRaises(OSError):
                        manage.constraints()
                self.assertEqual(output.read_text(), "previous pins\n")
                self.assertEqual(list(output.parent.iterdir()), [output])

    def test_backend_update_requires_export_regeneration(self):
        with tempfile.TemporaryDirectory() as temporary:
            output = Path(temporary) / "constraints.txt"
            with patch.object(manage, "CONSTRAINTS", output):
                with patch.object(manage, "export", return_value="maturin==1.16.0\n"):
                    manage.constraints()
                    manage.constraints(check=True)
                with patch.object(manage, "export", return_value="maturin==1.17.0\n"):
                    with self.assertRaisesRegex(ValueError, "Stale build constraints"):
                        manage.constraints(check=True)
                    manage.constraints()
                    manage.constraints(check=True)


class SourceArchiveTests(unittest.TestCase):
    def test_reduced_workspace_lock_preserves_inputs_and_rejects_new_versions(self):
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            common = 'version = 4\n[[package]]\nname="member"\nversion="0.1.0"\n[[package]]\nname="unused"\nversion="0.1.0"\n'
            (root / "Cargo.lock").write_text(common)
            archive = root / "sdk.tar.gz"

            def write_source(version):
                files = {
                    "sdk/Cargo.toml": '[workspace]\nresolver="2"\nmembers=["member"]\n',
                    "sdk/pyproject.toml": '[tool.maturin]\nmanifest-path="member/Cargo.toml"\n',
                    "sdk/Cargo.lock": common,
                    "sdk/member/Cargo.toml": '[package]\nname="member"\nversion="' + version + '"\nedition="2021"\n',
                    "sdk/member/src/lib.rs": "// exact source bytes\n",
                }
                with tarfile.open(archive, "w:gz") as output:
                    for name, text in files.items():
                        data = text.encode()
                        info = tarfile.TarInfo(name)
                        info.size = len(data)
                        output.addfile(info, io.BytesIO(data))
                return files

            with patch.object(manage, "ROOT", root):
                files = write_source("0.1.0")
                manage.normalize_sdist(archive)
                with tarfile.open(archive) as result:
                    for name, text in files.items():
                        actual = result.extractfile(name).read().decode()
                        if name.endswith("Cargo.lock"):
                            self.assertNotIn("unused", actual)
                            self.assertEqual(
                                [(p["name"], p["version"]) for p in tomllib.loads(actual)["package"]],
                                [("member", "0.1.0")],
                            )
                        else:
                            self.assertEqual(actual, text)
                extracted = root / "final-archive"
                extracted.mkdir()
                with tarfile.open(archive) as result:
                    result.extractall(extracted, filter="data")
                subprocess.run(
                    ["cargo", "metadata", "--offline", "--locked", "--format-version", "1",
                     "--manifest-path", str(extracted / "sdk/member/Cargo.toml")],
                    check=True, stdout=subprocess.DEVNULL,
                )
                write_source("0.2.0")
                before = archive.read_bytes()
                with self.assertRaisesRegex(ValueError, "outside the root lock"):
                    manage.normalize_sdist(archive)
                self.assertEqual(archive.read_bytes(), before)


if __name__ == "__main__":
    unittest.main()
