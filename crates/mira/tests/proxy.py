"""Exercise the reference app behind a local TLS-terminating HTTP proxy."""

from contextlib import closing, contextmanager
from http.client import HTTPConnection, HTTPSConnection
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import os
from pathlib import Path
import socket
import ssl
import subprocess
import sys
import tempfile
from threading import Thread
import time

from https import SETTINGS as TLS_SETTINGS, create_certificates


SETTINGS = (*TLS_SETTINGS, "MIRA_PROXY_BIND", "MIRA_PUBLIC_ORIGIN", "MIRA_TRUSTED_PROXIES")


def request(connection, target="/healthz", headers=(), method="GET"):
    with closing(connection):
        connection.putrequest(method, target, skip_host=True)
        connection.putheader("Host", "request-host.example")
        for name, value in headers:
            connection.putheader(name, value)
        connection.endheaders()
        response = connection.getresponse()
        return response.status, response.getheader("Location"), response.read()


def http(port, source_address=None):
    return HTTPConnection("127.0.0.1", port, timeout=2, source_address=source_address)


@contextmanager
def backend(binary, env):
    with socket.socket() as sock:
        sock.bind(("127.0.0.1", 0))
        port = sock.getsockname()[1]
    with subprocess.Popen([binary], env=env | {"MIRA_PROXY_BIND": f"127.0.0.1:{port}"}) as app:
        try:
            deadline = time.monotonic() + 5
            while True:
                assert app.poll() is None, f"Backend exited with {app.returncode}"
                try:
                    request(http(port))
                    break
                except ConnectionRefusedError:
                    assert time.monotonic() < deadline, "Backend did not open the port"
                    time.sleep(0.05)
            yield port
        finally:
            app.terminate()


@contextmanager
def proxy(port, origin, tls=None, listen_port=0, *, source_address=None, check_host=False):
    authority = origin.removeprefix("https://")

    class Proxy(BaseHTTPRequestHandler):
        def forward(self):
            if check_host and self.headers.get_all("Host") != [authority]:
                self.send_error(400)
                return
            # The edge supplies its own values even when the client sends them.
            headers = {
                name: self.headers[name]
                for name in ("Content-Type", "Cookie", "Origin")
                if name in self.headers
            }
            headers.update({
                "X-Forwarded-Host": authority,
                "X-Forwarded-Proto": "https" if tls else "http",
            })
            payload = self.rfile.read(int(self.headers.get("Content-Length", "0")))
            with closing(http(port, source_address)) as connection:
                connection.request(self.command, self.path, body=payload, headers=headers)
                response = connection.getresponse()
                body = response.read()
                self.send_response(response.status)
                for name, value in response.getheaders():
                    if name.lower() in (
                        "cache-control", "content-type", "location", "set-cookie",
                        "content-security-policy", "x-content-type-options", "referrer-policy",
                        "retry-after",
                    ):
                        self.send_header(name, value)
            length = response.getheader("Content-Length") if self.command == "HEAD" else None
            self.send_header("Content-Length", length if length is not None else str(len(body)))
            self.end_headers()
            self.wfile.write(body)

        do_GET = do_HEAD = do_POST = do_PUT = do_DELETE = forward

        def log_message(self, *args):
            pass

    listener = ThreadingHTTPServer(("127.0.0.1", listen_port), Proxy, bind_and_activate=False)
    with listener:
        listener.server_bind()
        listener.server_activate()
        if tls:
            listener.socket = tls.wrap_socket(listener.socket, server_side=True)
        worker = Thread(target=listener.serve_forever)
        worker.start()
        try:
            yield listener.server_port
        finally:
            listener.shutdown()
            worker.join()


def assert_invalid_config(binary, env):
    with socket.socket() as sock:
        sock.bind(("127.0.0.1", 0))
        sock.listen()
        base = env | {"MIRA_PROXY_BIND": f"127.0.0.1:{sock.getsockname()[1]}"}
        for changes, expected in (
            ({"MIRA_PUBLIC_ORIGIN": "http://app.example"}, "MIRA_PUBLIC_ORIGIN"),
            ({"MIRA_PUBLIC_ORIGIN": "https://app.example/path"}, "MIRA_PUBLIC_ORIGIN"),
            ({"MIRA_TRUSTED_PROXIES": ""}, "MIRA_TRUSTED_PROXIES"),
            ({"MIRA_TRUSTED_PROXIES": "127.0.0.0/8"}, "MIRA_TRUSTED_PROXIES"),
            ({"MIRA_HTTP_MODE": "loopback"}, "proxy settings require"),
            ({"MIRA_TLS_KEY": "/unused.pem"}, "TLS termination at the reverse proxy"),
        ):
            result = subprocess.run(
                [binary], env=base | changes, capture_output=True, text=True, timeout=5,
            )
            assert result.returncode and expected in result.stderr, (changes, result)


def main(binary):
    with tempfile.TemporaryDirectory(prefix="mira-proxy-") as directory:
        path = Path(directory)
        create_certificates(path)
        tls = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
        tls.load_cert_chain(path / "leaf-chain.pem", path / "leaf.key")
        client_tls = ssl.create_default_context(cafile=path / "root.pem")
        with socket.socket() as sock:
            sock.bind(("127.0.0.1", 0))
            public_port = sock.getsockname()[1]
        authority = f"127.0.0.1:{public_port}"
        origin = f"https://{authority}"
        env = {k: v for k, v in os.environ.items() if k not in SETTINGS and not k.startswith("MIRA_ACME_")}
        env.update(MIRA_HTTP_MODE="proxy", MIRA_PUBLIC_ORIGIN=origin, MIRA_TRUSTED_PROXIES="127.0.0.1")
        assert_invalid_config(binary, env)

        supported = (("X-Forwarded-Proto", "https"), ("X-Forwarded-Host", authority))
        with backend(binary, env) as port:
            for headers in (
                (),
                supported + (("X-Forwarded-Proto", "http"),),
                supported + (("X-Forwarded-Host", "other.example"),),
                (("X-Forwarded-Proto", "https,http"), supported[1]),
                (supported[0], ("X-Forwarded-Host", f"{authority},other.example")),
                (supported[0], ("X-Forwarded-Host", "other.example")),
                (("Forwarded", f'proto=https;host="{authority}"'),),
            ):
                assert request(http(port), "/healthz?q=1", headers)[:2] == (308, origin + "/healthz?q=1")
            with proxy(port, origin, tls, listen_port=public_port) as edge, proxy(port, origin) as plain_edge:
                assert request(http(plain_edge), "/healthz?q=1", supported)[:2] == (
                    308, origin + "/healthz?q=1",
                )
                client = HTTPSConnection("127.0.0.1", edge, context=client_tls, timeout=2)
                spoofed = (("X-Forwarded-Proto", "http"), ("X-Forwarded-Host", "other.example"))
                assert request(client, "/healthz?q=1", spoofed) == (200, None, b"ok")

        with backend(binary, env | {"MIRA_TRUSTED_PROXIES": "192.0.2.1"}) as port:
            spoofed = supported + (
                ("Forwarded", "for=192.0.2.1;proto=https;host=other.example"),
                ("X-Forwarded-For", "192.0.2.1"),
                ("X-Real-IP", "192.0.2.1"),
            )
            for headers in ((), spoofed):
                assert request(http(port), "http://other.example/healthz?q=1", headers)[:2] == (
                    308, origin + "/healthz?q=1",
                )
            assert request(http(port), "//other.example/path", spoofed, method="POST")[:2] == (
                308, origin + "//other.example/path",
            )
    print("Reverse-proxy TLS, canonical redirects, and forwarded-header denial checks passed")


def auth_main(binary):
    """Run against a disposable DB with the synthetic users from admin_http.py."""
    root = Path(__file__).resolve().parents[3]
    tests = root / "examples/reference-app/tests"
    with tempfile.TemporaryDirectory(prefix="mira-proxy-auth-") as directory:
        path = Path(directory)
        create_certificates(path)
        tls = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
        tls.load_cert_chain(path / "leaf-chain.pem", path / "leaf.key")
        with socket.socket() as sock:
            sock.bind(("127.0.0.1", 0))
            public_port = sock.getsockname()[1]
        origin = f"https://127.0.0.1:{public_port}"
        env = {k: v for k, v in os.environ.items() if k not in SETTINGS and not k.startswith("MIRA_ACME_")}
        env.update(MIRA_HTTP_MODE="proxy", MIRA_PUBLIC_ORIGIN=origin, MIRA_TRUSTED_PROXIES="127.0.0.2")
        with backend(binary, env) as port, proxy(
            port, origin, tls, listen_port=public_port, source_address=("127.0.0.2", 0), check_host=True,
        ):
            subprocess.run(
                [sys.executable, "-B", tests / "admin_http.py"],
                env=env | {
                    "MIRA_TEST_AUTH_ORIGIN": origin,
                    "MIRA_TEST_TLS_CA": str(path / "root.pem"),
                    "MIRA_TEST_PROXY_BACKEND_PORT": str(port),
                },
                check=True,
                timeout=90,
            )
    print("Reverse-proxy Secure cookies and admin forwarding trust passed")


if __name__ == "__main__":
    (auth_main if sys.argv[2:] == ["--auth"] else main)(Path(sys.argv[1]).resolve())
