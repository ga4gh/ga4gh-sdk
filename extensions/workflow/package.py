"""Build a native workflow provider and a relocatable manifest without loading it."""

from pathlib import Path
import sys

sys.path.insert(0, str(Path(__file__).resolve().parents[2] / "utils"))
from extension_package import main


if __name__ == "__main__":
    main(project_dir=Path(__file__).resolve().parent,
         cargo_package="ga4gh-workflow-extension",
         library_target="ga4gh_workflow_extension", description=__doc__,
         resolve_destination=False)
