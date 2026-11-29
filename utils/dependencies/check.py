"""Check workspace ownership and inherited declarations without building packages."""

import argparse
from pathlib import Path
import re
import subprocess
import sys
import tomllib

ROOT = Path(__file__).resolve().parents[2]


def read(path):
    return tomllib.loads(path.read_text(encoding="utf-8"))


def dependency_tables(manifest):
    for key in ("dependencies", "dev-dependencies", "build-dependencies"):
        yield key, manifest.get(key, {})
    for target, table in manifest.get("target", {}).items():
        for key, value in dependency_tables(table):
            yield f"target.{target}.{key}", value


def check(root, files):
    cargo = read(root / "Cargo.toml")["workspace"]
    python = read(root / "pyproject.toml")
    uv = python["tool"]["uv"]["workspace"]
    exceptions = set(cargo.get("exclude", []))
    cargo_members = {p.relative_to(root).as_posix() for pattern in cargo["members"] for p in root.glob(pattern)}
    python_members = {p.relative_to(root).as_posix() for pattern in uv["members"] for p in root.glob(pattern)}
    errors = []
    guide = (root / "docs/dependency-management.md").read_text()
    for path in exceptions:
        if path not in guide:
            errors.append(f"{path}: document the independent-consumer exception")
    for name in files:
        path = Path(name)
        parent = path.parent.as_posix()
        if name == "Cargo.toml" or name == "pyproject.toml":
            continue
        if path.name == "Cargo.toml":
            if parent in exceptions:
                continue
            if parent not in cargo_members:
                errors.append(f"{name}: register the crate in the root Cargo workspace")
            manifest = read(root / path)
            if "workspace" in manifest:
                errors.append(f"{name}: remove the private [workspace]")
            for table, dependencies in dependency_tables(manifest):
                for dependency, spec in dependencies.items():
                    if not isinstance(spec, dict) or spec.get("workspace") is not True:
                        errors.append(f"{name}: inherit {table}.{dependency} from workspace.dependencies")
                    elif any(key in spec for key in ("version", "path", "git", "rev", "branch", "tag", "package")):
                        errors.append(f"{name}: keep {dependency}'s version/source in workspace.dependencies")
                    elif dependency not in cargo.get("dependencies", {}):
                        errors.append(f"{name}: missing workspace.dependencies.{dependency}")
        elif path.name == "pyproject.toml":
            if parent not in python_members:
                errors.append(f"{name}: register the package in the root uv workspace")
            manifest = read(root / path)
            if "dependency-groups" in manifest or "workspace" in manifest.get("tool", {}).get("uv", {}):
                errors.append(f"{name}: keep tool groups/workspace configuration in root pyproject.toml")
        elif path.name in ("Cargo.lock", "uv.lock") and parent != ".":
            errors.append(f"{name}: use the workspace lock; consumer locks are generated, not tracked")
        elif name.startswith(".github/workflows/") or name == ".readthedocs.yaml":
            text = (root / path).read_text()
            if re.search(r"maturin-version:\s*v?\d", text):
                errors.append(f"{name}: derive maturin-version from the shared Python setup output")
            tools = {
                re.split(r"[<>=!~\[; ]", spec)[0]
                for group in python.get("dependency-groups", {}).values()
                for spec in group if isinstance(spec, str)
            }
            for line in text.splitlines():
                if "pip install" in line and any(re.search(re.escape(tool) + r"\s*==", line) for tool in tools):
                    errors.append(f"{name}: install locked tool groups instead of copied pip pins")
    return errors


def unexpected_packages(root_lock, selected_lock):
    def packages(path):
        return {(p["name"], p["version"], p.get("source", ""), p.get("checksum", "")) for p in read(path)["package"]}
    return packages(selected_lock) - packages(root_lock)


def check_consumer(root, directory):
    name = read(directory / "Cargo.toml")["package"]["name"]
    unexpected = {p for p in unexpected_packages(root / "Cargo.lock", directory / "Cargo.lock") if p[0] != name}
    return [f"{directory}: dependency not in root lock: {p}" for p in sorted(unexpected)]


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--consumer", type=Path)
    args = parser.parse_args()
    if args.consumer:
        errors = check_consumer(ROOT, args.consumer)
    else:
        # Include newly added, non-ignored manifests as well as tracked files.
        output = subprocess.check_output(
            ["git", "ls-files", "-z", "--cached", "--others", "--exclude-standard"], cwd=ROOT,
        ).decode()
        files = {name for name in output.split("\0") if name and (ROOT / name).is_file()}
        errors = check(ROOT, files)
    if errors:
        parser.exit(1, "\n".join(errors) + "\nSee docs/dependency-management.md\n")
    print("Dependency ownership: OK")


if __name__ == "__main__":
    main()
