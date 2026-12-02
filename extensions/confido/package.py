"""Package the provider with the pinned Confido C ABI module embedded."""
import argparse
import os
from pathlib import Path
import platform
import subprocess
import sys
import tempfile
import tomllib

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "utils"))
from extension_package import package_native_extension


def source_dependency():
    """Read the shared source selection, without maintaining a second pin."""
    return tomllib.loads((ROOT / "Cargo.toml").read_text())["workspace"]["dependencies"]["confido-core"]


def native_source(selected=None):
    """Prepare a clean exact revision; caller overrides must satisfy the same pin."""
    dependency = source_dependency()
    target = Path(os.environ.get("CARGO_TARGET_DIR", ROOT / "target"))
    source = Path(selected).resolve() if selected else target.resolve() / ("confido-source-" + dependency["rev"])
    if not selected and not source.exists():
        source.parent.mkdir(parents=True, exist_ok=True)
        # Publish only a completed checkout; interruptions leave no poisoned cache.
        with tempfile.TemporaryDirectory(dir=source.parent) as temporary:
            stage = Path(temporary) / "source"
            subprocess.run(["git", "init", "-q", str(stage)], check=True, shell=False)
            subprocess.run(["git", "-C", str(stage), "fetch", "--depth=1", dependency["git"], dependency["rev"]], check=True, shell=False)
            subprocess.run(["git", "-C", str(stage), "checkout", "--detach", "FETCH_HEAD"], check=True, shell=False)
            stage.rename(source)
    revision = subprocess.check_output(["git", "-C", str(source), "rev-parse", "HEAD"], text=True).strip()
    dirty = subprocess.check_output(["git", "-C", str(source), "status", "--porcelain"], text=True)
    if revision != dependency["rev"] or dirty:
        raise ValueError("Confido source must be clean and match the root Cargo dependency revision")
    return source


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("destination", type=Path)
    parser.add_argument("--debug", action="store_true")
    parser.add_argument("--confido-source", type=Path, help="clean checkout at the pinned revision (otherwise fetched into target)")
    args = parser.parse_args()
    if platform.system() != "Linux" or platform.machine() != "x86_64":
        parser.error("native composition currently requires Linux x86_64/glibc")
    source = native_source(args.confido_source)
    # Both compiler paths are authoring tools; runtime invocation never spawns
    # them. Confido's builder verifies its pinned embedded Veraison checkout.
    # Authoring only: current interpreter and a tracked script in the clean
    # pinned checkout above. argv is passed literally; no shell or peer data.
    subprocess.run(  # nosemgrep: python.lang.security.audit.dangerous-subprocess-use-audit
        [sys.executable, str(source / "scripts/build_native.py")],  # nosemgrep: python.lang.security.audit.dangerous-subprocess-use-tainted-env-args
        cwd=source, check=True, shell=False,
    )
    notices = source / ".artifacts/native/native-notices.zip"
    # Reuse the pinned owner's attribution collector in an isolated authoring
    # process; the output path is an argv value, never interpolated Python code.
    # The code is constant and imports the pinned owner's collector. The
    # destination is a literal argv value, never shell or interpolated code.
    subprocess.run(  # nosemgrep: python.lang.security.audit.dangerous-subprocess-use-audit
        [sys.executable, "-c",  # nosemgrep: python.lang.security.audit.dangerous-subprocess-use-tainted-env-args
         "from pathlib import Path; import sys; from release_manifest import native_notices; native_notices(Path(sys.argv[1]))",
         str(notices)],
        cwd=source / "scripts", check=True, shell=False,
    )
    dependency = source_dependency()
    os.environ.update(CONFIDO_NATIVE_LIBRARY=str(source / ".artifacts/native/libconfido.so"),
                      CONFIDO_NATIVE_NOTICES=str(notices),
                      CONFIDO_NATIVE_CATALOG=str(source / "contracts/capabilities.json"),
                      CONFIDO_SOURCE_REVISION=dependency["rev"])
    print(package_native_extension(
        project_dir=ROOT / "extensions/confido", cargo_package="ga4gh-confido-extension",
        library_target="ga4gh_confido_extension", destination=args.destination.resolve(), debug=args.debug,
    ))


if __name__ == "__main__":
    main()
