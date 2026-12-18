"""Run cargo-deny for the approved private workspace only."""

import argparse
import json
from pathlib import Path
import subprocess
import tempfile

ROOT = Path(__file__).resolve().parents[1]
MEMBERS = {
    "mira": "crates/mira",
    "mira-admin": "crates/mira-admin",
    "mira-cli": "crates/mira-cli",
    "mira-execution": "crates/mira-execution",
    "mira-auth-cookbook": "examples/auth",
    "mira-example-auth": "examples/auth-service",
    "mira-example-bookstore": "examples/bookstore",
    "mira-example-rest-api": "examples/rest-api",
    "mira-example-support": "examples/support",
    "mira-reference-app": "examples/reference-app",
}


def private_policy(graph: dict, policy: str) -> str:
    # cargo-deny treats every publish=[] package as private, regardless of source.
    members = set(graph["workspace_members"])
    checked = set()
    for package in graph["packages"]:
        ident = package["id"]
        if ident not in members:
            if package["publish"] == [] or package["source"] is None:
                raise ValueError(f"unreviewed private or path dependency: {ident}")
            continue
        directory = MEMBERS.get(package["name"])
        manifest = Path(package["manifest_path"])
        if (
            directory is None
            or manifest.resolve() != ROOT / directory / "Cargo.toml"
            or package["source"] is not None
            or package["publish"] != []
        ):
            raise ValueError(f"unexpected workspace member or publication setting: {ident}")
        checked.add(ident)
    if not members or checked != members:
        raise ValueError("incomplete workspace metadata")
    return policy + "\n[licenses.private]\nignore = true\n"


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--offline", action="store_true")
    flags = ["--offline"] if parser.parse_args().offline else []
    metadata = subprocess.check_output(
        ["cargo", "metadata", "--format-version", "1", "--locked", "--all-features", *flags],
        cwd=ROOT,
    )
    policy = private_policy(json.loads(metadata), (ROOT / "deny.toml").read_text())
    with tempfile.TemporaryDirectory() as directory:
        config = Path(directory) / "deny.toml"
        config.write_text(policy)
        # Scan exactly the graph that passed the private-package check.
        graph = Path(directory) / "metadata.json"
        graph.write_bytes(metadata)
        return subprocess.run(
            ["cargo", "deny", "--locked", *flags, "--config", str(config),
             "--metadata-path", str(graph), "check", "all"],
            cwd=ROOT,
        ).returncode


if __name__ == "__main__":
    raise SystemExit(main())
