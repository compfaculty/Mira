"""Check shared login budgets against a fresh, migrated disposable database."""

from concurrent.futures import ThreadPoolExecutor
from contextlib import contextmanager
from http.client import HTTPSConnection
import json
import os
from pathlib import Path
import ssl
import sys
import tempfile
from threading import Barrier
import time

sys.path.insert(0, str(Path(__file__).resolve().parents[3] / "crates/mira/tests"))
from acme import reserve_ports, running, wait_for
from https import SETTINGS, create_certificates


def request(port, tls, path, username=None, password=None, *, forwarded=None):
    origin = f"https://127.0.0.1:{port}"
    connection = HTTPSConnection("127.0.0.1", port, context=tls, timeout=5)
    try:
        if username is None:
            connection.request("GET", path)
        else:
            headers = {"Content-Type": "application/json", "Origin": origin}
            if forwarded is not None:
                headers["X-Forwarded-For"] = forwarded
            payload = json.dumps({"username": username, "password": password})
            connection.request("POST", path, payload, headers)
        with connection.getresponse() as response:
            response.read()
            return response.status, response.headers
    finally:
        connection.close()


def assert_throttled(result):
    status, headers = result
    assert status == 429, status
    assert headers["Retry-After"] == "12"
    assert headers["Cache-Control"] == "no-store"
    assert headers.get("Set-Cookie") is None


@contextmanager
def app(binary, path, env, port, tls):
    settings = env | {"MIRA_HTTPS_BIND": f"127.0.0.1:{port}"}
    with running([binary], path, path / f"app-{port}.log", settings) as process:
        wait_for("app readiness", lambda: request(port, tls, "/readyz")[0] == 200)
        yield
        process.terminate()
        assert process.wait(timeout=3) == 0


def verify(binary, path, env, tls, *, mode):
    first, second, *_ = reserve_ports()
    alice_password = os.environ["MIRA_TEST_ALICE_PASSWORD"]
    unknown = "absent-login-limit-fixture-user"

    def login(port, username, password, **kwargs):
        return request(port, tls, "/login", username, password, **kwargs)

    with app(binary, path, env, first, tls):
        if mode == "global":
            assert_throttled(login(first, "unused-global-fixture-user", "invalid"))
            return
        if mode == "unavailable":
            status, headers = login(first, "alice", alice_password)
            assert status == 503, status
            assert headers["Cache-Control"] == "no-store"
            assert headers.get("Set-Cookie") is None
            return

        with app(binary, path, env, second, tls):
            barrier = Barrier(6, timeout=5)

            def attempt(index):
                barrier.wait()
                return login((first, second)[index % 2], unknown, "invalid",
                             forwarded=f"192.0.2.{index + 1}")

            with ThreadPoolExecutor(max_workers=6) as workers:
                results = list(workers.map(attempt, range(6)))
            finished = time.monotonic()
            statuses = sorted(status for status, _ in results)
            assert statuses == [401] * 5 + [429], statuses
            assert_throttled(next(result for result in results if result[0] == 429))

    # Both processes are gone. The new process must see the same budget.
    with app(binary, path, env, first, tls):
        assert_throttled(login(first, unknown, "invalid", forwarded="192.0.2.100"))
        assert login(first, "alice", alice_password)[0] == 204
        time.sleep(max(0, finished + 12 - time.monotonic()))
        assert login(first, unknown, "invalid")[0] == 401


def main(binary, mode="shared"):
    assert mode in ("shared", "global", "unavailable"), mode
    with tempfile.TemporaryDirectory(prefix="mira-login-rate-") as directory:
        path = Path(directory)
        create_certificates(path)
        env = {
            name: value for name, value in os.environ.items()
            if name not in (*SETTINGS, "MIRA_PUBLIC_ORIGIN", "MIRA_TRUSTED_PROXIES")
            and not name.startswith(("MIRA_ACME_", "MIRA_PROXY_"))
        }
        env.update(
            MIRA_HTTP_MODE="https",
            MIRA_TLS_SERVER_NAME="127.0.0.1",
            MIRA_TLS_CERT=str(path / "leaf-chain.pem"),
            MIRA_TLS_KEY=str(path / "leaf.key"),
            MIRA_TLS_CA=str(path / "root.pem"),
        )
        tls = ssl.create_default_context(cafile=path / "root.pem")
        verify(Path(binary).resolve(), path, env, tls, mode=mode)
    print(f"HTTPS login rate limiting ({mode}) passed")


if __name__ == "__main__":
    main(*sys.argv[1:])
