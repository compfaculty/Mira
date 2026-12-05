"""Run HTTP-01, renewal, and expiry against disposable Pebble v2.10.3."""

from contextlib import contextmanager
from dataclasses import dataclass
import http.client
import json
import os
from pathlib import Path
import signal
import socket
import ssl
import stat
import subprocess
import sys
import tempfile
import time
from urllib.request import HTTPSHandler, ProxyHandler, build_opener


ROOT = Path(__file__).resolve().parents[3]
HOST = "mira.test"
NET_ERRORS = (OSError, http.client.HTTPException)


@dataclass(frozen=True)
class Pebble:
    process: subprocess.Popen
    directory: str
    api_ca: Path
    issuer: Path
    http_port: int
    https_port: int


def fixture_binary():
    result = subprocess.run(
        [
            "cargo", "test", "--no-run", "--lib", "-p", "mira", "--features", "acme",
            "--locked", "--offline", "--message-format=json",
        ],
        cwd=ROOT, capture_output=True, text=True, timeout=180,
    )
    assert result.returncode == 0, result.stderr
    for line in result.stdout.splitlines():
        message = json.loads(line)
        if message.get("executable") and message["target"]["name"] == "mira":
            return message["executable"]
    raise AssertionError("Cargo did not emit the Mira test binary")


def reserve_ports():
    sockets = [socket.socket() for _ in range(5)]
    try:
        for sock in sockets:
            sock.bind(("127.0.0.1", 0))
        return [sock.getsockname()[1] for sock in sockets]
    finally:
        for sock in sockets:
            sock.close()


def write_api_certificate(path):
    def openssl(*arguments):
        subprocess.run(
            ["openssl", *arguments], cwd=path, check=True, timeout=15,
            stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL,
        )

    openssl(
        "req", "-new", "-x509", "-newkey", "ec", "-pkeyopt", "ec_paramgen_curve:P-256",
        "-nodes", "-subj", "/CN=Mira Pebble API Test Root", "-days", "1",
        "-addext", "basicConstraints=critical,CA:TRUE",
        "-addext", "keyUsage=critical,keyCertSign", "-addext", "subjectKeyIdentifier=hash",
        "-keyout", "api-ca.key", "-out", "api-ca.pem",
    )
    openssl(
        "req", "-new", "-newkey", "ec", "-pkeyopt", "ec_paramgen_curve:P-256", "-nodes",
        "-subj", "/CN=Mira Pebble API", "-keyout", "api.key", "-out", "api.csr",
    )
    (path / "api.ext").write_text(
        "basicConstraints=critical,CA:FALSE\nkeyUsage=critical,digitalSignature\n"
        "extendedKeyUsage=serverAuth\nsubjectAltName=IP:127.0.0.1\n"
        "authorityKeyIdentifier=keyid:always\n",
    )
    openssl(
        "x509", "-req", "-in", "api.csr", "-CA", "api-ca.pem", "-CAkey", "api-ca.key",
        "-set_serial", "2", "-days", "1", "-extfile", "api.ext", "-out", "api.pem",
    )


@contextmanager
def running(command, path, log, env=None):
    with log.open("wb") as output, subprocess.Popen(
        command, cwd=path, env=env, stdout=output, stderr=subprocess.STDOUT,
    ) as process:
        try:
            yield process
        except Exception:
            print(log.read_text(errors="replace"), file=sys.stderr)
            raise
        finally:
            if process.poll() is None:
                process.kill()


def wait_for(description, predicate, seconds=12):
    deadline = time.monotonic() + seconds
    while time.monotonic() < deadline:
        try:
            result = predicate()
            if result:
                return result
        except NET_ERRORS:
            pass
        time.sleep(0.15)
    raise AssertionError(f"Timed out waiting for {description}")


def plain_http(port, path, host=HOST):
    connection = http.client.HTTPConnection("127.0.0.1", port, timeout=0.8)
    try:
        connection.request("GET", path, headers={"Host": host, "X-Forwarded-Host": "other.test"})
        response = connection.getresponse()
        return response.status, response.getheader("Location"), response.read()
    finally:
        connection.close()


def connect(port, context):
    with socket.create_connection(("127.0.0.1", port), timeout=0.8) as socket_:
        return context.wrap_socket(socket_.dup(), server_hostname=HOST)


def get_health(socket_):
    socket_.sendall(f"GET /healthz HTTP/1.1\r\nHost: {HOST}\r\n\r\n".encode())
    with http.client.HTTPResponse(socket_) as response:
        response.begin()
        return response.status, response.read()


def live_certificate(port, context):
    with connect(port, context) as socket_:
        certificate = socket_.getpeercert()
        assert get_health(socket_) == (200, b"ok")
        return certificate["serialNumber"], ssl.cert_time_to_seconds(certificate["notAfter"])


def assert_handshake_closed(port):
    # The client must not reject expiry itself or the test could pass even
    # while Mira continues presenting the expired certificate.
    context = ssl.SSLContext(ssl.PROTOCOL_TLS_CLIENT)
    context.check_hostname = False
    context.verify_mode = ssl.CERT_NONE
    try:
        with connect(port, context):
            raise AssertionError("Mira completed TLS with no valid certificate")
    except (ConnectionResetError, ssl.SSLEOFError, ssl.SSLZeroReturnError):
        pass


def verify_lifecycle(binary, ca, path):
    http_port, https_port = ca.http_port, ca.https_port
    state = path / "state"
    state.mkdir(mode=0o700)
    env = os.environ | {
        "MIRA_FIXTURE_NAME": HOST,
        "MIRA_FIXTURE_DIRECTORY": ca.directory,
        "MIRA_FIXTURE_API_CA": str(ca.api_ca),
        "MIRA_FIXTURE_ISSUER": str(ca.issuer),
        "MIRA_FIXTURE_HTTP": f"127.0.0.1:{http_port}",
        "MIRA_FIXTURE_HTTPS": f"127.0.0.1:{https_port}",
        "MIRA_FIXTURE_STATE": str(state),
    }
    command = [binary, "--ignored", "--exact", "--nocapture", "server::acme::tests::fixture_server"]
    ctx = ssl.create_default_context(cafile=ca.issuer)
    ca.process.send_signal(signal.SIGSTOP)
    with running(command, path, path / "shutdown.log", env) as app:
        wait_for("challenge-only HTTP while the CA is paused", lambda: plain_http(http_port, "/healthz")[0] == 404)
        assert_handshake_closed(https_port)
        app.send_signal(signal.SIGTERM)
        assert app.wait(timeout=3) == 0
        assert not (state / "account.json").exists()

    with running(command, path, path / "initial.log", env):
        wait_for("challenge-only HTTP", lambda: plain_http(http_port, "/healthz")[0] == 404)
        assert plain_http(http_port, "/.well-known/acme-challenge/unknown")[0] == 404
        assert_handshake_closed(https_port)
        ca.process.send_signal(signal.SIGCONT)
        original = wait_for("first verified certificate", lambda: live_certificate(https_port, ctx))
        assert plain_http(http_port, "/healthz?q=1", host="untrusted.test")[:2] == (
            308, f"https://{HOST}/healthz?q=1",
        )
        for name in ("account.json", "certificate.json", "instance.lock"):
            assert stat.S_IMODE((state / name).stat().st_mode) == 0o600
        account = (state / "account.json").read_bytes()

    log = path / "restart.log"
    with running(command, path, log, env):
        restored = wait_for("cached certificate after restart", lambda: live_certificate(https_port, ctx))
        assert restored == original

        def replacement():
            cert = live_certificate(https_port, ctx)
            return cert if cert[0] != original[0] else None

        renewed = wait_for("renewal on the running server", replacement, seconds=40)
        assert renewed[1] > original[1]
        assert (state / "account.json").read_bytes() == account
        with connect(https_port, ctx) as keepalive:
            assert get_health(keepalive) == (200, b"ok")
            ca.process.send_signal(signal.SIGSTOP)
            wait_for(
                "a failed renewal while the certificate is still valid",
                lambda: "renewal failed" in log.read_text(),
                seconds=40,
            )
            assert time.time() < renewed[1], "renewal failure arrived after the certificate expired"
            assert live_certificate(https_port, ctx) == renewed
            wait_for("HTTP to stop redirecting at expiry", lambda: plain_http(http_port, "/healthz")[0] == 404)
            assert time.time() >= renewed[1]
            assert_handshake_closed(https_port)
            try:
                assert keepalive.recv(1) == b"", "existing TLS connection remained usable"
            except (ConnectionResetError, ssl.SSLEOFError):
                pass
        ca.process.send_signal(signal.SIGCONT)
        recovered = wait_for("issuance after expiry", lambda: live_certificate(https_port, ctx), seconds=25)
        assert recovered[0] not in (original[0], renewed[0]) and recovered[1] > renewed[1]
        assert plain_http(http_port, "/healthz")[0] == 308


@contextmanager
def pebble_fixture(pebble, dns_fixture, path, *, validity):
    write_api_certificate(path)
    api, mgmt, dns, http_port, https_port = reserve_ports()
    config = path / "pebble.json"
    config.write_text(json.dumps({"pebble": {
        "listenAddress": f"127.0.0.1:{api}", "managementListenAddress": f"127.0.0.1:{mgmt}",
        "certificate": str(path / "api.pem"), "privateKey": str(path / "api.key"),
        "httpPort": http_port, "tlsPort": https_port, "retryAfter": {"authz": 1, "order": 1},
        "profiles": {"default": {"description": "Mira fixture", "validityPeriod": validity}},
    }}))
    dns_command = [
        dns_fixture, "-dnsserver", f"127.0.0.1:{dns}", "-defaultIPv6", "",
        "-http01", "", "-https01", "", "-tlsalpn01", "", "-doh", "", "-management", "",
    ]
    ca_env = os.environ.copy()
    ca_env.pop("PEBBLE_VA_ALWAYS_VALID", None)
    ca_env.update(PEBBLE_VA_NOSLEEP="1", PEBBLE_WFE_NONCEREJECT="0", PEBBLE_AUTHZREUSE="0")
    ca_command = [pebble, "-config", config, "-dnsserver", f"127.0.0.1:{dns}"]
    with running(dns_command, path, path / "dns.log"), running(
        ca_command, path, path / "pebble.log", ca_env,
    ) as process:
        api_ca = path / "api-ca.pem"
        api_ctx = ssl.create_default_context(cafile=api_ca)
        client = build_opener(ProxyHandler({}), HTTPSHandler(context=api_ctx))

        def fetch_issuer():
            with client.open(f"https://127.0.0.1:{mgmt}/roots/0", timeout=0.8) as response:
                return response.read()

        issuer = path / "issuer.pem"
        issuer.write_bytes(wait_for("Pebble's root certificate", fetch_issuer))
        yield Pebble(process, f"https://127.0.0.1:{api}/dir", api_ca, issuer, http_port, https_port)


def main(pebble, dns_fixture):
    binary = fixture_binary()
    with tempfile.TemporaryDirectory(prefix="mira-acme-pebble-") as directory:
        path = Path(directory)
        with pebble_fixture(pebble, dns_fixture, path, validity=36) as ca:
            verify_lifecycle(binary, ca, path)
    print("Pebble shutdown during issuance, HTTP-01, cached restart, renewal, outage, expiry, and recovery passed")


if __name__ == "__main__":
    main(*(Path(argument).resolve() for argument in sys.argv[1:]))
