"""Exercise the example launcher without reading local credentials."""

import os
import subprocess
import sys
from unittest.mock import patch

import pytest

from python.mira_tools.examples import run
from python.mira_tools.paths import EXAMPLES


def initialize(folder, app):
    directory = EXAMPLES / app if app in run.PACKAGES else EXAMPLES / "auth" / app
    path = folder / ".env"
    template = directory / ".env.example"
    path.with_name(template.name).write_bytes(template.read_bytes())
    with patch.object(run.tempfile, "mkdtemp", return_value=str(folder)):
        run.initialize(path)
    return path


def test_independent_initializations_generate_private_totp_keys(tmp_path):
    keys = []
    for index in range(2):
        folder = tmp_path / str(index)
        folder.mkdir()
        path = initialize(folder, "bookstore")
        values = dict(line.split("=", 1) for line in path.read_text().splitlines() if "=" in line)
        keys.append(bytes.fromhex(values[run.TOTP]))
        assert len(keys[-1]) == 32
        for name in ("MIRA_MIGRATION_PASSWORD", "MIRA_DB_PASSWORD", *run.SEED):
            assert values[name] == ""
    assert keys[0] != keys[1]


@pytest.mark.parametrize("app", run.EXTRA)
def test_templates_and_steps(tmp_path, app):
    path = initialize(tmp_path, app)
    before = path.read_text()
    with pytest.raises(SystemExit):
        run.initialize(path)
    assert path.read_text() == before
    with pytest.raises(SystemExit, match="MIRA_MIGRATION_PASSWORD"):
        run.settings(path, app, "migrate")
    for key in ("MIRA_MIGRATION_PASSWORD", "MIRA_DB_PASSWORD", *run.SEED):
        before = before.replace(key + "=\n", key + "=literal=$()#\n")
    path.write_text(before)
    for action, keys in run.steps(app).items():
        values = run.settings(path, app, action)
        assert set(values) == set(keys)
        for key in (run.JWT, run.TOTP):
            if key in values:
                assert len(bytes.fromhex(values[key])) == 32
    assert run.settings(path, app, "serve")["MIRA_DB_PASSWORD"] == "literal=$()#"


@pytest.mark.parametrize("bad", ["PATH=synthetic-marker", "synthetic-marker", "MIRA_DB_PASSWORD=synthetic-marker"])
def test_rejects_malformed_inputs_without_echoing_contents(tmp_path, bad):
    path = tmp_path / ".env"
    path.write_text("MIRA_DB_PASSWORD=private\n" + bad)
    path.chmod(0o600)
    with pytest.raises(SystemExit) as error:
        run.settings(path, "jwt", "serve")
    assert "synthetic-marker" not in str(error.value)


def test_no_migration_secrets_in_server_or_build(monkeypatch):
    def build(app, env):
        assert not any(k.startswith(("MIRA_", "SURREAL_")) for k in env)
        return "example"

    monkeypatch.setenv("MIRA_MIGRATION_PASSWORD", "inherited")
    monkeypatch.setenv("SURREAL_PASS", "operator")
    monkeypatch.setattr(sys, "argv", ["run.py", "bookstore", "serve"])
    monkeypatch.setattr(run, "build", build)
    with (
        patch.object(run, "settings", return_value={"MIRA_DB_PASSWORD": "service"}),
        patch.object(os, "execve") as execute,
    ):
        run.main()
    env = execute.call_args.args[2]
    assert env["MIRA_DB_PASSWORD"] == "service"
    assert "MIRA_MIGRATION_PASSWORD" not in env
    assert "SURREAL_PASS" not in env


@pytest.mark.parametrize(("args", "status"), [(["--help"], 0), (["jwt", "seed"], 2)])
def test_compatibility_launcher_from_another_directory(tmp_path, args, status):
    result = subprocess.run(
        [sys.executable, EXAMPLES / "run.py", *args], cwd=tmp_path,
        capture_output=True, text=True, timeout=10,
    )
    assert result.returncode == status
    assert "jwt" in result.stdout + result.stderr
