import csv
from pathlib import Path

from .models import Planet


def load_planets(path: Path) -> list[Planet]:
    with path.open(encoding="utf-8", newline="") as stream:
        return [
            Planet(row["name"], float(row["radius"]))
            for row in csv.DictReader(stream)
        ]
