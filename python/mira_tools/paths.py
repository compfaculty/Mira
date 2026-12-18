"""Repository locations independent of the caller's working directory."""

from pathlib import Path

ROOT: Path = Path(__file__).resolve().parents[2]
EXAMPLES: Path = ROOT / "examples"
