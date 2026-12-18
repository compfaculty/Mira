"""Compatibility entry point for tutorials launched from any directory."""

import os
from pathlib import Path
import sys

if __name__ == "__main__":
    os.chdir(Path(__file__).resolve().parents[1])
    os.execv(sys.executable, [sys.executable, "-B", "-m", "python.mira_tools.examples.run", *sys.argv[1:]])
