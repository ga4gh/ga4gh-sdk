"""Export private SDK fixtures using the pinned Confido appraisal test helpers."""
import argparse
import json
import os
from pathlib import Path
import subprocess
import tempfile
from package import native_source


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("destination", type=Path)
    parser.add_argument("--confido-source", type=Path)
    args = parser.parse_args()
    source = native_source(args.confido_source)
    destination = args.destination.resolve()
    destination.mkdir(mode=0o700, parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory() as directory:
        overlay = Path(directory) / "overlay.json"
        overlay.write_text(json.dumps({"Replace":{
            str(source / "verifier/ga4gh_consumers_test.go"):str(Path(__file__).resolve().parent / "tests/fixtures_test.go")
        }}))
        env = dict(os.environ, CONFIDO_GA4GH_FIXTURES=str(destination))
        subprocess.run(["go", "test", "-mod=readonly", "-count=1", "-overlay", str(overlay),
                        "-run", "^TestGA4GHFixtures$", "./verifier"], cwd=source, env=env, check=True, shell=False)


if __name__ == "__main__":
    main()
