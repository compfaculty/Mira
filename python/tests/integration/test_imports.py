"""Validate standalone harness imports without launching live checks."""

import subprocess
import sys

import pytest

from python.mira_tools.paths import ROOT


@pytest.mark.parametrize("module", sorted(
    ".".join(path.relative_to(ROOT).with_suffix("").parts)
    for path in (ROOT / "python/mira_tools").rglob("*.py")
    if path.name != "__init__.py"
))
def test_import_without_dev_dependencies(module):
    subprocess.run(
        [sys.executable, "-BS", "-c", f"import {module}"],
        cwd=ROOT, env={}, check=True, timeout=10,
    )
