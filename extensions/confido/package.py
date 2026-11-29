"""Build a native Confido adapter and publish a relocatable installation manifest."""
import argparse
import hashlib
import json
from pathlib import Path
import shutil
import subprocess
import tempfile


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("destination", type=Path)
    parser.add_argument("--debug", action="store_true")
    args = parser.parse_args()
    package = Path(__file__).resolve().parent
    # argv contains only literal build flags; destination and service data never
    # enter the command. No shell interprets metacharacters.
    if args.debug:
        output = subprocess.check_output(
            ["cargo", "build", "--locked", "-p", "ga4gh-confido-extension", "--message-format=json-render-diagnostics"],
            cwd=package, text=True, shell=False,
        )
    else:
        output = subprocess.check_output(
            ["cargo", "build", "--locked", "-p", "ga4gh-confido-extension", "--release", "--message-format=json-render-diagnostics"],
            cwd=package, text=True, shell=False,
        )
    messages = [json.loads(line) for line in output.splitlines()]
    build = next(m for m in messages if m["reason"] == "compiler-artifact" and m["target"]["name"] == "ga4gh_confido_extension")
    artifact = next(Path(p) for p in build["filenames"] if Path(p).suffix in {".so", ".dylib", ".dll"})
    descriptor = next(Path(m["out_dir"]) / "descriptor.json" for m in messages
                      if m["reason"] == "build-script-executed" and m["package_id"] == build["package_id"])
    destination = args.destination.resolve()
    destination.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(dir=destination) as temporary:
        stage = Path(temporary)
        library = stage / artifact.name
        digest = hashlib.sha512()
        with artifact.open("rb") as source, library.open("wb") as target:
            for chunk in iter(lambda: source.read(1 << 20), b""):
                target.write(chunk)
                digest.update(chunk)
        name = f"{artifact.stem}-{digest.hexdigest()}{artifact.suffix}"
        manifest = dict(json.loads(descriptor.read_text()), manifest_version=1,
                        path=name, digest=digest.hexdigest())
        (stage / "manifest.json").write_text(json.dumps(manifest, indent=2) + "\n")
        shutil.copyfile(package / "README.md", stage / "README.md")
        library.replace(destination / name)
        (stage / "README.md").replace(destination / "README.md")
        (stage / "manifest.json").replace(destination / "manifest.json")
    print(destination / "manifest.json")


if __name__ == "__main__":
    main()
