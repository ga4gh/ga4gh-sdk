"""Package the standalone observer using the SDK authoring helper."""
import sys
from pathlib import Path

_ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(_ROOT / "utils"))
from extension_package import main  # noqa: E402

if __name__ == "__main__":
    main(project_dir=Path(__file__).resolve().parent,
         cargo_package="example-service-info-observer",
         library_target="example_service_info_observer", description=__doc__)
