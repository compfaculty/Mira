"""Exercise the example launcher without reading local credentials."""

import os
from pathlib import Path
import sys
import tempfile
import unittest
from unittest.mock import patch

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import run


class Launcher(unittest.TestCase):
    def test_independent_initializations_generate_private_totp_keys(self):
        keys = []
        for _ in range(2):
            with tempfile.TemporaryDirectory() as folder:
                path = Path(folder) / ".env"
                template = run.HERE / "bookstore" / ".env.example"
                path.with_name(template.name).write_bytes(template.read_bytes())
                with patch.object(run.tempfile, "mkdtemp", return_value=folder):
                    run.initialize(path)
                values = dict(
                    line.split("=", 1)
                    for line in path.read_text().splitlines()
                    if "=" in line
                )
                keys.append(bytes.fromhex(values[run.TOTP]))
                self.assertEqual(len(keys[-1]), 32)
                for name in (
                    "MIRA_MIGRATION_PASSWORD",
                    "MIRA_DEMO_PASSWORD",
                    "MIRA_STAFF_PASSWORD",
                    "MIRA_DB_PASSWORD",
                ):
                    self.assertEqual(values[name], "")
        self.assertNotEqual(*keys)

    def test_templates_and_steps(self):
        for app in run.EXTRA:
            directory = (
                run.HERE / app if app in run.PACKAGES else run.HERE / "auth" / app
            )
            with self.subTest(app=app), tempfile.TemporaryDirectory() as folder:
                path = Path(folder) / ".env"
                template = directory / ".env.example"
                path.with_name(template.name).write_bytes(template.read_bytes())
                with patch.object(run.tempfile, "mkdtemp", return_value=folder):
                    run.initialize(path)
                before = path.read_text()
                with self.assertRaises(SystemExit):
                    run.initialize(path)
                self.assertEqual(path.read_text(), before)
                with self.assertRaisesRegex(SystemExit, "MIRA_MIGRATION_PASSWORD"):
                    run.settings(path, app, "migrate")
                for key in ("MIRA_MIGRATION_PASSWORD", "MIRA_DB_PASSWORD", *run.SEED):
                    before = before.replace(key + "=\n", key + "=literal=$()#\n")
                path.write_text(before)
                for action, keys in run.steps(app).items():
                    values = run.settings(path, app, action)
                    self.assertEqual(set(values), set(keys))
                    for key in (run.JWT, run.TOTP):
                        if key in values:
                            self.assertEqual(len(bytes.fromhex(values[key])), 32)
                self.assertEqual(
                    run.settings(path, app, "serve")["MIRA_DB_PASSWORD"], "literal=$()#"
                )

    def test_rejects_malformed_inputs_without_echoing_contents(self):
        with tempfile.TemporaryDirectory() as folder:
            path = Path(folder) / ".env"
            for bad in ("PATH=private", "private", "MIRA_DB_PASSWORD=private"):
                path.write_text("MIRA_DB_PASSWORD=private\n" + bad)
                path.chmod(0o600)
                with self.assertRaises(SystemExit) as error:
                    run.settings(path, "jwt", "serve")
                self.assertNotIn("private", str(error.exception))

    def test_no_migration_secrets_in_server_or_build(self):
        with (
            patch.dict(
                os.environ,
                {"MIRA_MIGRATION_PASSWORD": "inherited", "SURREAL_PASS": "operator"},
            ),
            patch.object(sys, "argv", ["run.py", "bookstore", "serve"]),
            patch.object(run, "settings", return_value={"MIRA_DB_PASSWORD": "service"}),
            patch.object(
                run, "build", side_effect=lambda app, env: self.check_build(env)
            ),
            patch.object(os, "execve") as execute,
        ):
            run.main()
            env = execute.call_args.args[2]
            self.assertEqual(env["MIRA_DB_PASSWORD"], "service")
            self.assertNotIn("MIRA_MIGRATION_PASSWORD", env)
            self.assertNotIn("SURREAL_PASS", env)

    def check_build(self, env):
        self.assertFalse(any(k.startswith(("MIRA_", "SURREAL_")) for k in env))
        return "example"


if __name__ == "__main__":
    unittest.main()
