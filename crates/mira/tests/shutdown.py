"""Verify signal-driven HTTP draining and forced closure using real sockets."""

from contextlib import closing
import http.client
import json
import os
from pathlib import Path
import signal
import socket
import ssl
import subprocess
import tempfile
import time

from acme import ROOT, running, wait_for
from https import SETTINGS, create_certificates


DEADLINE = 10


def fixture_binary():
    result = subprocess.run(
        [
            "cargo", "test", "--no-run", "--lib", "-p", "mira",
            "--locked", "--offline", "--message-format=json",
        ],
        cwd=ROOT, capture_output=True, text=True, check=True, timeout=180,
    )
    for line in result.stdout.splitlines():
        message = json.loads(line)
        if message.get("executable") and message["target"]["name"] == "mira":
            return message["executable"]
    raise AssertionError("Cargo did not emit the Mira test binary")


def start_upload(client):
    # Hyper only sends 100 Continue once the handler polls the request body.
    client.sendall(
        b"POST /upload HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Length: 2\r\n"
        b"Expect: 100-continue\r\n\r\n",
    )
    with client.makefile("rb", buffering=0) as stream:
        assert stream.readline() == b"HTTP/1.1 100 Continue\r\n"
        assert stream.readline() == b"\r\n"


def expect_response(client, body):
    with http.client.HTTPResponse(client) as response:
        response.begin()
        assert (response.status, response.read()) == (200, body)


def verify_shutdown(binary, path, env, port, tls, *, stalled):
    def connect():
        client = socket.create_connection(("127.0.0.1", port), timeout=3)
        if tls is None:
            return client
        with client:
            return tls.wrap_socket(client, server_hostname="127.0.0.1")

    def listener_closed():
        try:
            with socket.create_connection(("127.0.0.1", port), timeout=0.5):
                return False
        except ConnectionRefusedError:
            return True

    command = [binary, "--ignored", "--exact", "--nocapture", "server::tests::shutdown_fixture"]
    with running(command, path, path / "shutdown.log", env) as app:
        def ready():
            assert app.poll() is None, f"Fixture exited with {app.returncode}"
            return connect()

        with closing(wait_for("server to start", ready)) as active, closing(connect()) as idle:
            idle.sendall(b"GET /healthz HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n")
            expect_response(idle, b"ok")
            start_upload(active)
            started = time.monotonic()
            app.send_signal(signal.SIGTERM if stalled else signal.SIGINT)
            wait_for("listener to close", listener_closed, seconds=3)
            assert idle.recv(1) == b"", "idle keep-alive survived shutdown"

            if stalled:
                remaining = DEADLINE + 3 - (time.monotonic() - started)
                assert app.wait(timeout=max(remaining, 0)) == 0
                elapsed = time.monotonic() - started
                assert DEADLINE - 0.5 <= elapsed <= DEADLINE + 3, elapsed
                try:
                    assert active.recv(1) == b"", "stalled request received a response"
                except ConnectionResetError:
                    pass
            else:
                active.sendall(b"ok")
                expect_response(active, b"ok")
                assert active.recv(1) == b""
                assert app.wait(timeout=3) == 0


def main():
    binary = fixture_binary()
    with tempfile.TemporaryDirectory(prefix="mira-shutdown-") as directory:
        path = Path(directory)
        create_certificates(path)
        env = {
            name: value for name, value in os.environ.items()
            if name not in (*SETTINGS, "MIRA_PUBLIC_ORIGIN", "MIRA_TRUSTED_PROXIES")
            and not name.startswith(("MIRA_ACME_", "MIRA_PROXY_"))
        }
        with socket.socket() as probe:
            probe.bind(("127.0.0.1", 0))
            tls_port = probe.getsockname()[1]
        tls = ssl.create_default_context(cafile=path / "root.pem")
        tls_env = env | {
            "MIRA_HTTP_MODE": "https",
            "MIRA_TLS_CERT": str(path / "leaf-chain.pem"),
            "MIRA_TLS_KEY": str(path / "leaf.key"),
            "MIRA_TLS_CA": str(path / "root.pem"),
            "MIRA_TLS_SERVER_NAME": "127.0.0.1",
            "MIRA_HTTPS_BIND": f"127.0.0.1:{tls_port}",
        }
        for test_env, port, context in ((env, 3000, None), (tls_env, tls_port, tls)):
            verify_shutdown(binary, path, test_env, port, context, stalled=False)
            verify_shutdown(binary, path, test_env, port, context, stalled=True)
    print("Loopback and supplied TLS both drained on SIGINT and enforced the deadline on SIGTERM")


if __name__ == "__main__":
    main()
