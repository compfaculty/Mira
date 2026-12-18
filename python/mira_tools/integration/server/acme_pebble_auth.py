"""Generate a TOTP app, obtain a live HTTP-01 certificate, and verify auth."""

import argparse
from contextlib import contextmanager
import json
import os
from pathlib import Path
import secrets
import shutil
import signal
import socket
import ssl
import subprocess
import tempfile
from unittest.mock import patch

from python.mira_tools.integration.server.acme import HOST, ROOT, assert_handshake_closed, connect, get_health, pebble_fixture, running, wait_for
from python.mira_tools.integration.server.acme_auth import app_environment, assert_http_boundary, verify_admin


APP = "scaffold-auth"
DB = "127.0.0.1:8000"
SERVICE_PASSWORD = "synthetic-service"
ALICE_PASSWORD = "synthetic-alice"
BOB_PASSWORD = "synthetic-bob"


def build_app(path, ca):
    source = path / "source"
    source.mkdir()
    for name in ("Cargo.toml", "Cargo.lock", "rust-toolchain.toml"):
        shutil.copyfile(ROOT / name, source / name)
    for name in ("crates", "examples"):
        shutil.copytree(ROOT / name, source / name)

    # Compile the CA settings into this disposable copy. The production
    # binary has no option to override its ACME directory or API trust.
    mira = source / "crates/mira"
    config = mira / "src/server/acme.rs"
    text = config.read_text()
    settings = {
        "Identifier, LetsEncrypt,": "Identifier,",
        "directory: LetsEncrypt::Staging.url().to_owned(),":
            'directory: env!("MIRA_PEBBLE_TEST_DIRECTORY").to_owned(),',
        "api_roots: tls::public_roots(),":
            'api_roots: tls::trust_roots(env!("MIRA_PEBBLE_TEST_API_CA").as_ref(), "Pebble API CA")?,',
    }
    for original, replacement in settings.items():
        if text.count(original) != 1:
            raise RuntimeError("Update the Pebble fixture overlay for ACME configuration")
        text = text.replace(original, replacement)
    config.write_text(text)

    target = path / "target"
    build = ["cargo", "build", "--locked", "--offline", "--target-dir", target, "-j", "2"]
    subprocess.run([*build, "-p", "mira-cli"], cwd=source, check=True, timeout=300)
    subprocess.run(
        [target / "debug/mira", "new", APP, "--mira-path", mira], cwd=path, check=True, timeout=10,
    )
    project = path / APP
    subprocess.run(["cargo", "generate-lockfile", "--offline"], cwd=project, check=True, timeout=60)
    subprocess.run(
        [*build, "--features", "totp,acme"], cwd=project, check=True, timeout=300,
        env=os.environ | {"MIRA_PEBBLE_TEST_DIRECTORY": ca.directory, "MIRA_PEBBLE_TEST_API_CA": str(ca.api_ca)},
    )
    return target / "debug" / APP


@contextmanager
def database(surreal, binary, path):
    # The generated app uses this fixed loopback port.
    with socket.socket() as probe:
        probe.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
        probe.bind(("127.0.0.1", 8000))

    root_password = secrets.token_hex(24)
    env = {k: v for k, v in os.environ.items() if not k.startswith("SURREAL_")}
    env.update(SURREAL_TELEMETRY_PROVIDER="none")
    server = [
        surreal, "start", "--bind", DB, "--user", "fixture_root", "--pass", root_password,
        "--deny-net", "--deny-http=mcp", "--deny-experimental=surrealism",
        "--deny-funcs=string::html::sanitize", f"surrealkv://{path / 'database'}?sync=every",
    ]
    sql = [
        surreal, "sql", "--endpoint", f"ws://{DB}", "--user", "fixture_root", "--pass", root_password,
        "--ns", APP, "--db", APP, "--json", "--hide-welcome", "--log", "none",
    ]

    def execute_sql(query):
        return subprocess.run(sql, input=query + "\n", capture_output=True, text=True, env=env, timeout=10)

    def provision(query):
        result = execute_sql(query)
        assert result.returncode == 0, result.stderr

    with running(server, path, path / "surreal.log", env) as process:
        def ready():
            assert process.poll() is None, f"Fixture database exited with {process.returncode}"
            with socket.create_connection(("127.0.0.1", 8000), timeout=0.8):
                pass
            result = execute_sql("RETURN true;")
            return result.returncode == 0 and result.stdout.strip() == "[true]"

        wait_for("disposable SurrealDB", ready)
        provision(
            f"DEFINE NAMESPACE IF NOT EXISTS `{APP}`; DEFINE DATABASE IF NOT EXISTS `{APP}`; "
            "DEFINE USER fixture_migrator ON DATABASE PASSWORD 'synthetic-migrator' ROLES OWNER;"
        )
        subprocess.run([binary, "migrate"], cwd=path, check=True, timeout=20, env=env | {
            "MIRA_REFERENCE_MIGRATION_USER": "fixture_migrator",
            "MIRA_REFERENCE_MIGRATION_PASSWORD": "synthetic-migrator",
        })
        provision(
            f"CREATE ONLY mira_service:reference SET password_hash = crypto::argon2::generate('{SERVICE_PASSWORD}'); "
            f"CREATE ONLY mira_user SET username = 'alice', is_admin = true,"
            f" password_hash = crypto::argon2::generate('{ALICE_PASSWORD}'); "
            f"CREATE ONLY mira_user SET username = 'bob',"
            f" password_hash = crypto::argon2::generate('{BOB_PASSWORD}');"
        )
        yield


def verify_live_auth(binary, ca, path):
    state = path / "state"
    state.mkdir(mode=0o700)
    certificate = state / "certificate.json"
    env = app_environment(state, ca.issuer, ca.http_port, ca.https_port)
    env.update(MIRA_REFERENCE_DB_PASSWORD=SERVICE_PASSWORD, MIRA_REFERENCE_TOTP_KEY=secrets.token_hex(32))
    ca.process.send_signal(signal.SIGSTOP)
    with running([binary], path, path / "app.log", env) as app:
        def cold_http():
            assert app.poll() is None, f"ACME app exited with {app.returncode}"
            assert_http_boundary(ca.http_port, 404)
            return True

        wait_for("challenge-only HTTP before issuance", cold_http)
        assert_handshake_closed(ca.https_port)
        assert not certificate.exists()
        ca.process.send_signal(signal.SIGCONT)

        tls = ssl.create_default_context(cafile=ca.issuer)

        def served_leaf():
            assert app.poll() is None, f"ACME app exited with {app.returncode}"
            with connect(ca.https_port, tls) as connection:
                assert get_health(connection) == (200, b"ok")
                return connection.getpeercert(binary_form=True)

        leaf = wait_for("Pebble leaf served by the generated app", served_leaf, seconds=30)
        chain = json.loads(certificate.read_text())["chain"]
        leaf_pem, separator, _ = chain.partition("-----END CERTIFICATE-----")
        assert ssl.PEM_cert_to_DER_cert(leaf_pem + separator) == leaf
        ca_log = (path / "pebble.log").read_text()
        challenge_url = f"http://{HOST}:{ca.http_port}/.well-known/acme-challenge/"
        assert f"Attempting to validate w/ HTTP: {challenge_url}" in ca_log
        assert "set VALID by completed challenge" in ca_log and "Issued certificate serial" in ca_log
        assert_http_boundary(ca.http_port, 308)
        with patch.dict(os.environ, MIRA_TEST_ALICE_PASSWORD=ALICE_PASSWORD, MIRA_TEST_BOB_PASSWORD=BOB_PASSWORD):
            verify_admin(ca.https_port, ca.http_port, ca.issuer)


def main(pebble, dns_fixture, surreal):
    with tempfile.TemporaryDirectory(prefix="mira-pebble-auth-") as directory:
        path = Path(directory)
        with pebble_fixture(pebble, dns_fixture, path, validity=86400) as ca:
            binary = build_app(path, ca)
            with database(surreal, binary, path):
                verify_live_auth(binary, ca, path)
    print("Live Pebble HTTP-01 issuance, Secure cookies, and admin denial checks passed")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("pebble", type=Path)
    parser.add_argument("dns_fixture", type=Path)
    parser.add_argument("surreal", type=Path)
    args = parser.parse_args()
    main(args.pebble.resolve(), args.dns_fixture.resolve(), args.surreal.resolve())
