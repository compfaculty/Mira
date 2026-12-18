"""Exercise a generated TOTP app in ACME mode with a disposable database.

Run without external network access. The separate acme.py fixture tests
issuance and renewal. This fixture supplies a synthetic cached certificate.
"""

from contextlib import closing
from http.client import HTTPConnection
import json
import os
from pathlib import Path
import socket
import ssl
import sys
import tempfile
from unittest.mock import patch

from python.mira_tools.integration.server.acme import HOST, ROOT, assert_handshake_closed, live_certificate, running, wait_for
from python.mira_tools.integration.server.https import SETTINGS, create_certificates


ORIGIN = f"https://{HOST}"


def assert_http_boundary(port, status, cookie=None):
    headers = {
        "Origin": ORIGIN,
        "Forwarded": f"proto=https;host={HOST}",
        "X-Forwarded-Host": HOST,
        "X-Forwarded-Proto": "https",
    }
    if cookie is not None:
        headers["Cookie"] = cookie
    with closing(HTTPConnection("127.0.0.1", port, timeout=2)) as connection:
        for host in (HOST, "untrusted.test"):
            for method, target in (("GET", "/admin?q=1"), ("HEAD", "/admin"), ("POST", "/login")):
                connection.request(method, target, headers={**headers, "Host": host})
                response = connection.getresponse()
                assert response.status == status, (host, method, target, response.status)
                assert response.getheader("Location") == (ORIGIN + target if status == 308 else None)
                assert response.getheader("Set-Cookie") is None
                assert response.read() == b""


def verify_admin(https_port, http_port, ca):
    resolve = socket.getaddrinfo

    def local_https(host, port, *args, **kwargs):
        if (host, port) == ("127.0.0.1", http_port):
            return resolve(host, port, *args, **kwargs)
        assert (host, port) == (HOST, 443), (host, port)
        return resolve("127.0.0.1", https_port, *args, **kwargs)

    with patch.dict(os.environ, MIRA_TEST_AUTH_ORIGIN=ORIGIN, MIRA_TEST_TLS_CA=str(ca), no_proxy=HOST):
        from python.mira_tools.integration.reference.admin_http import verify

        # Model public TCP 443 forwarding to an unprivileged listener. URL,
        # Host, Origin, SNI, and certificate verification still use HOST.
        with patch("socket.getaddrinfo", side_effect=local_https):
            verify(lambda cookie: assert_http_boundary(http_port, 308, cookie))


def app_environment(state, ca, http_port, https_port):
    other_modes = (*SETTINGS, "MIRA_PROXY_BIND", "MIRA_PUBLIC_ORIGIN", "MIRA_TRUSTED_PROXIES")
    env = {k: v for k, v in os.environ.items() if k not in other_modes and not k.startswith("MIRA_ACME_")}
    env.update(
        MIRA_HTTP_MODE="acme",
        MIRA_ACME_ACCEPT_TOS="1",
        MIRA_TLS_SERVER_NAME=HOST.upper(),
        MIRA_TLS_CA=str(ca),
        MIRA_ACME_STATE_DIR=str(state),
        MIRA_ACME_HTTP_BIND=f"127.0.0.1:{http_port}",
        MIRA_HTTPS_BIND=f"127.0.0.1:{https_port}",
    )
    return env


def main(binary):
    with tempfile.TemporaryDirectory(prefix="mira-acme-auth-") as directory:
        path = Path(directory)
        create_certificates(path, subject_alt_name=f"DNS:{HOST}")
        ca = path / "root.pem"
        state = path / "state"
        state.mkdir(mode=0o700)
        with socket.socket() as plain, socket.socket() as tls:
            plain.bind(("127.0.0.1", 0))
            tls.bind(("127.0.0.1", 0))
            http_port, https_port = plain.getsockname()[1], tls.getsockname()[1]
        env = app_environment(state, ca, http_port, https_port)
        with running([binary], path, path / "cold.log", env) as app:
            def cold_http():
                assert app.poll() is None, f"ACME app exited with {app.returncode}"
                assert_http_boundary(http_port, 404)
                return True

            wait_for("challenge-only HTTP before issuance", cold_http)
            assert_handshake_closed(https_port)

        record = state / "certificate.json"
        with os.fdopen(os.open(record, os.O_WRONLY | os.O_CREAT | os.O_EXCL, 0o600), "w") as output:
            json.dump({"chain": (path / "leaf-chain.pem").read_text(),
                       "key": (path / "leaf.key").read_text()}, output)
        with running([binary], path, path / "cached.log", env):
            context = ssl.create_default_context(cafile=ca)
            wait_for("cached ACME certificate", lambda: live_certificate(https_port, context))
            verify_admin(https_port, http_port, ca)
    print("ACME Secure cookies, canonical public origin, and HTTP listener isolation passed")


if __name__ == "__main__":
    main(Path(sys.argv[1]).resolve())
