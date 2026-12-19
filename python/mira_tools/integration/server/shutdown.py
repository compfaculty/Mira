"""Verify signal-driven HTTP draining and forced closure using real sockets."""

from contextlib import ExitStack, closing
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

from python.mira_tools.integration.server.acme import HOST, ROOT, reserve_ports, running, wait_for
from python.mira_tools.integration.server.https import SETTINGS, create_certificates


DEADLINE = 10


def fixture_binary():
    result = subprocess.run(
        [
            "cargo", "test", "--no-run", "--lib", "-p", "mira",
            "--features", "acme", "--locked", "--offline", "--message-format=json",
        ],
        cwd=ROOT, capture_output=True, text=True, check=True, timeout=180,
    )
    for line in result.stdout.splitlines():
        message = json.loads(line)
        if message.get("executable") and message["target"]["name"] == "mira":
            return message["executable"]
    raise AssertionError("Cargo did not emit the Mira test binary")


def start_upload(client, headers):
    # Hyper only sends 100 Continue once the handler polls the request body.
    client.sendall(
        b"POST /upload HTTP/1.1\r\n" + headers + b"Content-Length: 2\r\n"
        b"Expect: 100-continue\r\n\r\n",
    )
    with client.makefile("rb", buffering=0) as stream:
        assert stream.readline() == b"HTTP/1.1 100 Continue\r\n"
        assert stream.readline() == b"\r\n"


def expect_response(client, body):
    with http.client.HTTPResponse(client) as response:
        response.begin()
        assert (response.status, response.read()) == (200, body)


def verify_shutdown(binary, path, env, port, tls=None, *, stalled, http_port=None):
    proxy = env.get("MIRA_HTTP_MODE") == "proxy"
    headers = b"Host: 127.0.0.1\r\n"
    if proxy:
        headers += b"X-Forwarded-Proto: https\r\nX-Forwarded-Host: mira.test\r\n"

    def connect():
        client = socket.create_connection(("127.0.0.1", port), timeout=3)
        if tls is None:
            return client
        with client:
            return tls.wrap_socket(client, server_hostname=HOST)

    def listener_closed(port):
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

        with ExitStack() as clients:
            active = clients.enter_context(closing(wait_for("server to start", ready)))
            idle = clients.enter_context(closing(connect()))
            idle.sendall(b"GET /healthz HTTP/1.1\r\n" + headers + b"\r\n")
            expect_response(idle, b"ok")
            if http_port is not None:
                challenge = clients.enter_context(socket.create_connection(("127.0.0.1", http_port), timeout=3))
                challenge.sendall(b"GET /.well-known/acme-challenge/unknown HTTP/1.1\r\n"
                                  b"Host: mira.test\r\n\r\n")
                with http.client.HTTPResponse(challenge) as response:
                    response.begin()
                    assert response.status == 404
                    response.read()

            start_upload(active, headers)
            started = time.monotonic()
            app.send_signal(signal.SIGTERM if stalled else signal.SIGINT)
            wait_for("listener to close", lambda: listener_closed(port), seconds=3)
            assert idle.recv(1) == b"", "idle keep-alive survived shutdown"
            if http_port is not None:
                wait_for("ACME HTTP listener to close", lambda: listener_closed(http_port), seconds=3)
                assert challenge.recv(1) == b"", "ACME HTTP keep-alive survived shutdown"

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
        create_certificates(path, subject_alt_name=f"DNS:{HOST}")
        env = {
            name: value for name, value in os.environ.items()
            if name not in (*SETTINGS, "MIRA_PUBLIC_ORIGIN", "MIRA_TRUSTED_PROXIES")
            and not name.startswith(("MIRA_ACME_", "MIRA_PROXY_"))
        }
        tls_port, proxy_port, acme_port, http_port, loopback_port = reserve_ports()
        loopback_env = env | {"MIRA_TEST_LOOPBACK_PORT": str(loopback_port)}
        tls = ssl.create_default_context(cafile=path / "root.pem")
        tls_env = env | {
            "MIRA_HTTP_MODE": "https",
            "MIRA_TLS_CERT": str(path / "leaf-chain.pem"),
            "MIRA_TLS_KEY": str(path / "leaf.key"),
            "MIRA_TLS_CA": str(path / "root.pem"),
            "MIRA_TLS_SERVER_NAME": HOST,
            "MIRA_HTTPS_BIND": f"127.0.0.1:{tls_port}",
        }
        proxy_env = env | {
            "MIRA_HTTP_MODE": "proxy",
            "MIRA_PROXY_BIND": f"127.0.0.1:{proxy_port}",
            "MIRA_PUBLIC_ORIGIN": f"https://{HOST}",
            "MIRA_TRUSTED_PROXIES": "127.0.0.1",
        }
        state = path / "state"
        state.mkdir(mode=0o700)
        certificate = state / "certificate.json"
        certificate.touch(mode=0o600)
        certificate.write_text(json.dumps({
            "chain": (path / "leaf-chain.pem").read_text(),
            "key": (path / "leaf.key").read_text(),
        }))
        acme_env = env | {
            "MIRA_HTTP_MODE": "acme",
            "MIRA_HTTPS_BIND": f"127.0.0.1:{acme_port}",
            "MIRA_ACME_HTTP_BIND": f"127.0.0.1:{http_port}",
            "MIRA_TLS_SERVER_NAME": HOST,
            "MIRA_TLS_CA": str(path / "root.pem"),
            "MIRA_ACME_STATE_DIR": str(state),
            "MIRA_ACME_ACCEPT_TOS": "1",
        }
        for stalled in (False, True):
            verify_shutdown(binary, path, loopback_env, loopback_port, stalled=stalled)
            verify_shutdown(binary, path, tls_env, tls_port, tls, stalled=stalled)
            verify_shutdown(binary, path, proxy_env, proxy_port, stalled=stalled)
            verify_shutdown(binary, path, acme_env, acme_port, tls, stalled=stalled, http_port=http_port)
    print("All four modes drained on SIGINT and enforced the deadline on SIGTERM")


if __name__ == "__main__":
    main()
