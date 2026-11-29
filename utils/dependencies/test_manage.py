"""Generated constraints and tool selections have one lockfile owner."""

from pathlib import Path
import io
import tarfile
import tempfile
import unittest
from unittest.mock import patch

import manage


class ConstraintTests(unittest.TestCase):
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
                        else:
                            self.assertEqual(actual, text)
                write_source("0.2.0")
                before = archive.read_bytes()
                with self.assertRaisesRegex(ValueError, "outside the root lock"):
                    manage.normalize_sdist(archive)
                self.assertEqual(archive.read_bytes(), before)


if __name__ == "__main__":
    unittest.main()
