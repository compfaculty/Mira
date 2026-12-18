"""Test policy parsing and Cargo failure propagation without executing Cargo."""

from subprocess import CompletedProcess
from unittest.mock import patch

import pytest

from python.mira_tools.checks import check_non_ai_dependencies as checker


@pytest.mark.parametrize("feature", ["surrealdb", "totp"])
def test_reference_graphs_are_enforced(feature, capsys):
    def cargo(command, **kwargs):
        output = "mira v0.1.0\n"
        if f"mira-reference-app/{feature}" in command:
            assert "--locked" in command
            assert "normal,build" in command
            output += "rap-client v0.2.0\n"
        return CompletedProcess(command, 0, output)

    with patch.object(checker.subprocess, "run", side_effect=cargo):
        assert checker.main() == 1
    assert "rap-client" in capsys.readouterr().err


def test_cargo_failure_stops_at_first_profile(capsys):
    with patch.object(checker.subprocess, "run", return_value=CompletedProcess([], 7, "", "failed")) as run:
        assert checker.main() == 7
        run.assert_called_once()
    assert capsys.readouterr().err == "failed"


@pytest.mark.parametrize(("graph", "expected"), [
    ("mira v0.1.0\nrap-client v0.2.0\ninfinity-agent-core v1.0.0", {"rap-client", "infinity-agent-core"}),
    ("mira v0.1.0\nserde v1.0.0\nrap-protocol v0.2.0", {"rap-protocol"}),
    ("mira v0.1.0\nserde v1.0.0\nserde v1.0.0", set()),
])
def test_dependency_graph(graph, expected):
    assert checker.prohibited_names(graph) == expected


@pytest.mark.parametrize("name", sorted(checker.PROHIBITED))
def test_prohibited_names(name):
    assert checker.prohibited_names(f"{name} v1.0.0") == {name}


@pytest.mark.parametrize("output", ["", "  \n\t", "not a cargo row"])
def test_empty_and_malformed_fail_closed(output):
    with pytest.raises(ValueError):
        checker.prohibited_names(output)
