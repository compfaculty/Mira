"""Generate a standalone app, build it offline, and check it over loopback."""

import http.client
import os
import re
from pathlib import Path
import subprocess
import sys
import tempfile
import time
import tomllib


ROOT = Path(__file__).resolve().parents[3]


def generate(cli, parent, name, mira_path=ROOT / "crates/mira"):
    return subprocess.run(
        [cli, "new", name, "--mira-path", mira_path],
        cwd=parent,
        capture_output=True,
        text=True,
        timeout=10,
    )


def check_health(app):
    deadline = time.monotonic() + 10
    while time.monotonic() < deadline:
        assert app.poll() is None, f"App exited with {app.returncode}"
        connection = http.client.HTTPConnection("127.0.0.1", 3000, timeout=1)
        try:
            connection.request("GET", "/healthz")
            response = connection.getresponse()
            assert (response.status, response.read()) == (200, b"ok")
            return
        except ConnectionRefusedError:
            time.sleep(0.05)
        finally:
            connection.close()
    raise AssertionError("App did not serve /healthz within 10 seconds")


def check_tutorial(project: Path, target: Path) -> None:
    readme = (project / "README.md").read_text()
    guide = (ROOT / "docs/guides/first-route.md").read_text()
    assert guide in readme
    snippets = re.findall(r"^```rust\n(.*?)^```$", guide, re.MULTILINE | re.DOTALL)
    assert len(snippets) == 2
    main = project / "src/main.rs"
    source = main.read_text()
    original = ".serve_with_graceful_shutdown(mira::router())"
    assert source.count(original) == 1
    main.write_text(source.replace(original, ".serve_with_graceful_shutdown(app())")
                    + "\n" + "\n".join(snippets))
    result = subprocess.run(
        ["cargo", "test", "--locked", "--offline", "--target-dir", target],
        cwd=project, check=True, timeout=180, stdout=subprocess.PIPE, text=True,
    )
    assert "tests::public_routes" in result.stdout, result.stdout


def main(cli):
    with tempfile.TemporaryDirectory(prefix="mira-scaffold-") as directory:
        parent = Path(directory).resolve()
        name = "sample-app"
        project = parent / name
        for invalid in ("../escape", "/escaped", "upperCase", "2fast", "build"):
            result = generate(cli, parent, invalid)
            assert result.returncode != 0 and "project name" in result.stderr, result
        assert generate(cli, parent, name, parent / "missing").returncode != 0
        assert not list(parent.iterdir())

        if os.name == "posix":
            link = parent / "linked-app"
            target = parent / "link-target"
            link.symlink_to(target, target_is_directory=True)
            assert generate(cli, parent, link.name).returncode != 0
            assert link.is_symlink() and not target.exists()

        parent_manifest = parent / "Cargo.toml"
        workspace = "[workspace]\nresolver = \"3\"\nmembers = []\n"
        parent_manifest.write_text(workspace)
        result = generate(cli, parent, name, os.path.relpath(ROOT / "crates/mira", parent))
        assert result.returncode == 0, result.stderr
        manifest_path = project / "Cargo.toml"
        manifest = tomllib.loads(manifest_path.read_text())
        assert manifest["package"]["name"] == name
        assert Path(manifest["dependencies"]["mira"]["path"]) == ROOT / "crates/mira"
        assert "totp" in manifest["features"]
        reference = ROOT / "examples/reference-app"
        for relative in (
            "src/admin.rs", "src/admin/store.rs", "src/login_limit.rs",
            "src/sessions.rs", "src/totp.rs", "src/migrations.rs",
        ):
            assert (project / relative).read_bytes() == (reference / relative).read_bytes()
        migrations = sorted((reference / "migrations").glob("*.surql"))
        assert sorted(path.name for path in (project / "migrations").glob("*.surql")) == [
            path.name for path in migrations
        ]
        for migration in migrations:
            assert (project / "migrations" / migration.name).read_bytes() == migration.read_bytes()
        with manifest_path.open("a") as file:
            file.write("\n# User edit\n")
        assert generate(cli, parent, name).returncode != 0
        assert manifest_path.read_text().endswith("# User edit\n")

        target = parent / "target"
        subprocess.run(
            ["cargo", "generate-lockfile", "--offline"], cwd=project, check=True, timeout=60
        )
        subprocess.run(
            ["cargo", "build", "--locked", "--offline", "--target-dir", target],
            cwd=project,
            check=True,
            timeout=180,
        )
        for feature_args in ([], ["--features", "totp"]):
            tree = subprocess.check_output(
                ["cargo", "tree", "--locked", "--offline", "-e", "normal", *feature_args],
                cwd=project,
                text=True,
                timeout=30,
            )
            for crate in ("mira-admin v", "surrealdb v"):
                assert (crate in tree) == bool(feature_args), (crate, tree)
        binary = target / "debug" / (name + ".exe" if os.name == "nt" else name)
        result = subprocess.run(
            [binary, "migrate"], cwd=project, capture_output=True, text=True, timeout=10,
            env={**os.environ, "MIRA_HTTP_MODE": "invalid"},
        )
        assert result.returncode != 0 and "--features surrealdb" in result.stderr, result
        with subprocess.Popen([binary], cwd=project) as app:
            try:
                check_health(app)
            finally:
                app.kill()
        check_tutorial(project, target)
        assert parent_manifest.read_text() == workspace
        print("Scaffold validation, HTTP smoke and tutorial passed")


if __name__ == "__main__":
    main(Path(sys.argv[1]).resolve())
