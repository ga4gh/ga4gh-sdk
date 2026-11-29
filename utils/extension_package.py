"""Build and package native SDK providers without loading their libraries.

This repository authoring tool uses only the Python standard library. Providers
own their build-time descriptor; the helper supplies installation metadata.
"""

import argparse
import hashlib
import json
from pathlib import Path
import shutil
import subprocess
import tempfile

# SDK v1 installation policy; see lib/src/utils/extension.rs.
MAX_ARTIFACT_BYTES = 512 * 1024 * 1024


def _single(values, description):
    values = list(values)
    if len(values) != 1:
        raise ValueError(f"Expected one {description}; found {len(values)}")
    return values[0]


def publish(destination, artifact, descriptor, readme):
    """Stage a copied library and switch its relocatable manifest last.

    A failed preparation/publication leaves the previous manifest and its
    referenced library available. Old digest-qualified artifacts are retained.
    The caller keeps inputs stable and exclusively owns the destination. The
    README is a convenience copy, not part of the manifest/library commit point.
    The trusted build script supplies a valid v1 descriptor; semantic manifest
    and native API validation remain the manager's responsibility.
    """
    output_manifest = Path(destination) / "manifest.json"
    destination = Path(destination).resolve()
    artifact = Path(artifact)
    if artifact.stat().st_size > MAX_ARTIFACT_BYTES:
        raise ValueError("Native artifact exceeds the SDK installation size limit")
    metadata = json.loads(Path(descriptor).read_text(encoding="utf-8"))
    if not isinstance(metadata, dict):
        raise ValueError("The provider descriptor must be a JSON object")
    destination.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(dir=destination) as temporary:
        stage = Path(temporary)
        library = stage / artifact.name
        digest = hashlib.sha512()
        copied = 0
        with artifact.open("rb") as source, library.open("wb") as target:
            for chunk in iter(lambda: source.read(1 << 20), b""):
                copied += len(chunk)
                if copied > MAX_ARTIFACT_BYTES:
                    raise ValueError("Native artifact exceeds the SDK installation size limit")
                target.write(chunk)
                digest.update(chunk)
        hexdigest = digest.hexdigest()
        name = f"{artifact.stem}-{hexdigest}{artifact.suffix}"
        manifest = dict(metadata, manifest_version=1, path=name, digest=hexdigest)
        (stage / "manifest.json").write_text(
            json.dumps(manifest, indent=2) + "\n", encoding="utf-8"
        )
        shutil.copyfile(readme, stage / "README.md")
        library.replace(destination / name)
        (stage / "README.md").replace(destination / "README.md")
        (stage / "manifest.json").replace(destination / "manifest.json")
    return output_manifest


def package_native_extension(*, project_dir, cargo_package, library_target,
                             destination, debug=False, readme=None):
    """Build one provider's cdylib and publish its library/descriptor/README.

    project_dir contains the provider's Cargo.toml. Relative destinations are
    resolved from the caller's working directory; a custom relative README is
    resolved from project_dir. Cargo's target-directory/target environment is
    inherited, while the executable is always the literal cargo command.
    The caller exclusively owns the build outputs and destination for the call;
    use separate target/output trees or serialize builds/packaging externally.

    Raises ValueError on missing/ambiguous artifacts or a non-object descriptor;
    Cargo and filesystem failures propagate without switching the manifest.
    """
    project_dir = Path(project_dir).resolve()
    command = ["cargo", "build", "--locked", "--package", cargo_package,
               "--lib", "--message-format=json-render-diagnostics"]
    if not debug:
        command.append("--release")
    # Trusted authoring parameters only: fixed cargo/build, literal argv atoms,
    # shell=False, and no destination or service data in the command.
    output = subprocess.check_output(  # nosemgrep: python.lang.security.audit.dangerous-subprocess-use-audit
        command, cwd=project_dir, text=True, encoding="utf-8", shell=False,
    )
    messages = [json.loads(line) for line in output.splitlines()]
    manifest_path = (project_dir / "Cargo.toml").resolve()
    build = _single((
        message for message in messages
        if message.get("reason") == "compiler-artifact"
        and message["target"]["name"] == library_target
        and "cdylib" in message["target"]["crate_types"]
        and Path(message["manifest_path"]).resolve() == manifest_path
    ), "provider cdylib compiler artifact")
    artifact = _single((
        Path(name) for name in build["filenames"]
        if Path(name).suffix in {".dylib", ".dll", ".so"}
    ), "native library file")
    descriptor = _single((
        Path(message["out_dir"]) / "descriptor.json" for message in messages
        if message.get("reason") == "build-script-executed"
        and message["package_id"] == build["package_id"]
    ), "provider build-script descriptor")
    readme = project_dir / (readme if readme is not None else "README.md")
    return publish(destination, artifact, descriptor, readme)


def main(*, project_dir, cargo_package, library_target, description=None,
         resolve_destination=True):
    """Run the destination/--debug CLI shared by repository provider wrappers."""
    parser = argparse.ArgumentParser(description=description or __doc__)
    parser.add_argument("destination", type=Path)
    parser.add_argument("--debug", action="store_true")
    args = parser.parse_args()
    print(package_native_extension(
        project_dir=project_dir, cargo_package=cargo_package,
        library_target=library_target,
        destination=args.destination.resolve() if resolve_destination else args.destination,
        debug=args.debug,
    ))
