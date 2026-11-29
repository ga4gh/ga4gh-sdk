"""Install/export repository Python tools from the native uv workspace."""

import argparse
import gzip
import importlib.util
import io
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tarfile
import tempfile
import tomllib

from check import unexpected_packages

ROOT = Path(__file__).resolve().parents[2]
CONSTRAINTS = ROOT / "utils/dependencies/build-constraints.txt"


def tool_version(name):
    """Read a selected tool version, without another handwritten pin."""
    if name == "uv":
        requirement = tomllib.loads((ROOT / "pyproject.toml").read_text())["tool"]["uv"]["required-version"]
        if not requirement.startswith("=="):
            raise ValueError("tool.uv.required-version must select one exact version")
        return requirement[2:]
    packages = tomllib.loads((ROOT / "uv.lock").read_text())["package"]
    versions = {p["version"] for p in packages if p["name"] == name}
    if len(versions) != 1:
        raise ValueError(f"Expected one locked version of {name}; found {sorted(versions)}")
    return versions.pop()


def uv_command():
    if importlib.util.find_spec("uv"):
        return [sys.executable, "-m", "uv"]
    executable = shutil.which("uv")
    if executable:
        return [executable]
    raise ValueError("Install uv as described in docs/dependency-management.md")


def export(groups, *, hashes=True):
    declared = tomllib.loads((ROOT / "pyproject.toml").read_text())["dependency-groups"]
    if any(group not in declared for group in groups):
        raise ValueError("Select dependency groups declared in root pyproject.toml")
    command = uv_command() + ["export", "--locked", "--no-header", "--no-emit-workspace"]
    for group in groups:
        command += ["--only-group", group]
    if not hashes:
        command.append("--no-hashes")
    # Trusted local interpreter/uv executable; validated group names are argv
    # values, never shell text. No service or extension response reaches this call.
    return subprocess.check_output(  # nosemgrep: python.lang.security.audit.dangerous-subprocess-use-audit
        command, cwd=ROOT, text=True, shell=False,
    )


def constraints(*, check=False):
    """Export the build group for frontends' isolated backend environments."""
    expected = (
        "# Generated from pyproject.toml + uv.lock; do not edit.\n"
        "# Regenerate: python utils/dependencies/manage.py constraints\n"
        + export(["build"], hashes=False)
    )
    if check:
        if not CONSTRAINTS.is_file() or CONSTRAINTS.read_text() != expected:
            raise ValueError("Stale build constraints; run python utils/dependencies/manage.py constraints")
    else:
        with tempfile.TemporaryDirectory(dir=CONSTRAINTS.parent) as temporary:
            staged = Path(temporary) / CONSTRAINTS.name
            staged.write_text(expected, encoding="utf-8")
            if CONSTRAINTS.exists():
                shutil.copymode(CONSTRAINTS, staged)
            staged.replace(CONSTRAINTS)


def setup(groups):
    """Install locked tools into the selected interpreter; never install members."""
    # Fixed interpreter/pip invocation; the requirement comes from trusted
    # repository configuration and stays one argv element, with shell disabled.
    subprocess.run(  # nosemgrep: python.lang.security.audit.dangerous-subprocess-use-audit
        [sys.executable, "-m", "pip", "install", "uv==" + tool_version("uv")],
        check=True, shell=False,
    )
    requirements = export(groups)
    with tempfile.TemporaryDirectory() as temporary:
        path = Path(temporary) / "requirements.txt"
        path.write_text(requirements)
        # Fixed uv pip operation and locally generated hashed requirements;
        # neither requirement contents nor paths are evaluated by a shell.
        subprocess.run(  # nosemgrep: python.lang.security.audit.dangerous-subprocess-use-audit
            uv_command() + ["pip", "install", "--python", sys.executable,
                            "--require-hashes", "--requirement", str(path)],
            cwd=ROOT, check=True, shell=False,
        )
    if "GITHUB_OUTPUT" in os.environ:
        with open(os.environ["GITHUB_OUTPUT"], "a", encoding="utf-8") as output:
            output.write("maturin-version=v" + tool_version("maturin") + "\n")


def normalize_sdist(path):
    """Derive a portable lock for Maturin's reduced workspace, without upgrades.

    Maturin currently removes workspace members without pruning the copied lock:
    https://github.com/PyO3/maturin/issues/1442. Keep its packaging, change only
    the generated archive's lock, and reject new versions/sources/checksums.
    """
    path = path.resolve()
    with tempfile.TemporaryDirectory() as temporary:
        directory = Path(temporary)
        with tarfile.open(path) as archive:
            archive.extractall(directory, filter="data")
        roots = list(directory.iterdir())
        if len(roots) != 1 or not roots[0].is_dir():
            raise ValueError("Expected one source distribution root directory")
        source = roots[0]
        project = tomllib.loads((source / "pyproject.toml").read_text())
        manifest = source / project["tool"]["maturin"].get("manifest-path", "Cargo.toml")
        subprocess.run(
            ["cargo", "metadata", "--offline", "--format-version", "1",
             "--manifest-path", str(manifest)], check=True, stdout=subprocess.DEVNULL,
        )
        lock = source / "Cargo.lock"
        unexpected = unexpected_packages(ROOT / "Cargo.lock", lock)
        if unexpected:
            raise ValueError(f"sdist resolved dependencies outside the root lock: {sorted(unexpected)}")
        subprocess.run(
            ["cargo", "metadata", "--offline", "--locked", "--format-version", "1",
             "--manifest-path", str(manifest)], check=True, stdout=subprocess.DEVNULL,
        )
        replacement = lock.read_bytes()
        name = lock.relative_to(directory).as_posix()
        # Preserve every original entry and its metadata; publish only on success.
        with tempfile.NamedTemporaryFile(dir=path.parent, delete=False) as output:
            staged = Path(output.name)
        try:
            with tarfile.open(path) as original, staged.open("wb") as output:
                with gzip.GzipFile(fileobj=output, mode="wb", filename="", mtime=0) as compressed:
                    with tarfile.open(fileobj=compressed, mode="w") as archive:
                        for member in original:
                            if member.name == name:
                                member.size = len(replacement)
                                archive.addfile(member, io.BytesIO(replacement))
                            else:
                                archive.addfile(member, original.extractfile(member) if member.isfile() else None)
            staged.replace(path)
        finally:
            staged.unlink(missing_ok=True)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    commands = parser.add_subparsers(dest="command", required=True)
    commands.add_parser("tool").add_argument("name")
    commands.add_parser("constraints").add_argument("--check", action="store_true")
    commands.add_parser("setup").add_argument("--group", action="append", required=True)
    commands.add_parser("normalize-sdist").add_argument("archive", type=Path)
    args = parser.parse_args()
    try:
        if args.command == "tool":
            print(tool_version(args.name))
        elif args.command == "constraints":
            constraints(check=args.check)
        elif args.command == "normalize-sdist":
            normalize_sdist(args.archive)
        else:
            setup(args.group)
    except (ValueError, subprocess.CalledProcessError) as error:
        parser.exit(1, f"Dependency tooling: {error}\n")


if __name__ == "__main__":
    main()
