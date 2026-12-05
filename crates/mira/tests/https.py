"""Exercise supplied-certificate startup and TLS over IPv4 loopback."""

from contextlib import closing
import http.client
import os
from pathlib import Path
import socket
import ssl
import subprocess
import sys
import tempfile
import time


SETTINGS = (
    "MIRA_HTTP_MODE", "MIRA_TLS_CERT", "MIRA_TLS_KEY", "MIRA_TLS_CA",
    "MIRA_TLS_SERVER_NAME", "MIRA_HTTPS_BIND",
)


def create_certificates(directory, subject_alt_name="IP:127.0.0.1"):
    def openssl(*args):
        subprocess.run(
            ["openssl", *args], cwd=directory, check=True, stdout=subprocess.DEVNULL,
            timeout=15,
        )

    ca_extensions = "basicConstraints=critical,CA:TRUE"
    openssl(
        "req", "-new", "-x509", "-newkey", "ec", "-pkeyopt", "ec_paramgen_curve:P-256",
        "-nodes", "-subj", "/CN=Mira Test Root", "-days", "2", "-addext", ca_extensions,
        "-addext", "keyUsage=critical,keyCertSign", "-addext", "subjectKeyIdentifier=hash",
        "-keyout", "root.key", "-out", "root.pem",
    )
    for name in ("intermediate", "leaf"):
        openssl(
            "req", "-new", "-newkey", "ec", "-pkeyopt", "ec_paramgen_curve:P-256",
            "-nodes", "-subj", f"/CN=Mira Test {name}", "-keyout", f"{name}.key",
            "-out", f"{name}.csr",
        )
    (directory / "intermediate.ext").write_text(
        f"{ca_extensions},pathlen:0\nkeyUsage=critical,keyCertSign\n"
        "subjectKeyIdentifier=hash\nauthorityKeyIdentifier=keyid:always\n",
    )
    openssl(
        "x509", "-req", "-in", "intermediate.csr", "-CA", "root.pem", "-CAkey", "root.key",
        "-set_serial", "2", "-days", "1", "-extfile", "intermediate.ext",
        "-out", "intermediate.pem",
    )
    (directory / "serial").write_text("03\n")
    (directory / "index").touch()
    (directory / "ca.cnf").write_text(f"""[ca]
default_ca = issuer
[issuer]
new_certs_dir = .
database = index
unique_subject = no
serial = serial
default_md = sha256
default_days = 1
certificate = intermediate.pem
private_key = intermediate.key
policy = subject
x509_extensions = server
[subject]
commonName = supplied
[server]
basicConstraints = critical,CA:FALSE
keyUsage = critical,digitalSignature
authorityKeyIdentifier = keyid:always
extendedKeyUsage = serverAuth
subjectAltName = {subject_alt_name}
""")
    openssl(
        "ca", "-batch", "-notext", "-config", "ca.cnf", "-in", "leaf.csr", "-out", "leaf.pem",
    )
    for name, before, after in (
        ("expired", "20000101000000Z", "20000102000000Z"),
        ("future", "20990101000000Z", "20990102000000Z"),
    ):
        openssl(
            "ca", "-batch", "-notext", "-config", "ca.cnf", "-in", "leaf.csr",
            "-startdate", before, "-enddate", after, "-out", f"{name}.pem",
        )
    for name in ("leaf", "expired", "future"):
        (directory / f"{name}-chain.pem").write_bytes(
            (directory / f"{name}.pem").read_bytes()
            + (directory / "intermediate.pem").read_bytes(),
        )


def assert_rejected(binary, directory, environment, expected, **changes):
    env = environment.copy()
    for key, value in changes.items():
        if value is None:
            env.pop(key)
        else:
            env[key] = value
    result = subprocess.run(
        [binary], cwd=directory, env=env, capture_output=True, text=True, timeout=5,
    )
    assert result.returncode != 0 and expected in result.stderr, (changes, result)
    assert "-----BEGIN" not in result.stderr and "fixture-secret" not in result.stderr


def assert_health_and_transport(binary, directory, env, port):
    context = ssl.create_default_context(cafile=directory / "root.pem")
    context.set_alpn_protocols(["http/1.1"])
    with subprocess.Popen([binary], cwd=directory, env=env) as app:
        try:
            deadline = time.monotonic() + 5
            while True:
                assert app.poll() is None, f"HTTPS server exited with {app.returncode}"
                try:
                    stalled = socket.create_connection(("127.0.0.1", port), timeout=1)
                    break
                except ConnectionRefusedError:
                    assert time.monotonic() < deadline, "HTTPS server did not open the port"
                    time.sleep(0.05)
            with stalled, closing(
                http.client.HTTPSConnection("127.0.0.1", port, context=context, timeout=2)
            ) as client:
                # Another client can complete TLS while the first sends no handshake.
                client.connect()
                assert client.sock.selected_alpn_protocol() == "http/1.1"
                client.request("GET", "/healthz")
                response = client.getresponse()
                assert (response.status, response.read()) == (200, b"ok")
                with socket.create_connection(("127.0.0.1", port), timeout=2) as plaintext:
                    plaintext.sendall(b"GET /healthz HTTP/1.1\r\nHost: localhost\r\n\r\n")
                    try:
                        assert not plaintext.recv(1024).startswith(b"HTTP/")
                    except ConnectionResetError:
                        pass
                stalled.settimeout(7)
                assert stalled.recv(1) == b"", "unfinished TLS handshake did not close"
        finally:
            app.terminate()


def main(binary):
    with tempfile.TemporaryDirectory(prefix="mira-https-") as scratch:
        directory = Path(scratch)
        create_certificates(directory)
        key = (directory / "leaf.key").read_bytes()
        chain = (directory / "leaf-chain.pem").read_bytes()
        (directory / "bad.pem").write_text("fixture-secret")
        (directory / "bad-der.pem").write_bytes(
            chain + b"-----BEGIN CERTIFICATE-----\nAA==\n-----END CERTIFICATE-----\n",
        )
        (directory / "nested.pem").write_bytes(b"-----BEGIN CERTIFICATE-----\n" + chain)
        (directory / "mixed.pem").write_bytes(chain + key)
        (directory / "nested-key.pem").write_bytes(b"-----BEGIN PRIVATE KEY-----\n" + key)
        (directory / "two-keys.pem").write_bytes(key + key)
        (directory / "large.pem").write_bytes(b" " * (1024 * 1024 + 1))
        env = {k: v for k, v in os.environ.items() if k not in SETTINGS}
        with socket.socket() as occupied:
            occupied.bind(("127.0.0.1", 0))
            occupied.listen()
            port = occupied.getsockname()[1]
            env.update(
                MIRA_HTTP_MODE="https", MIRA_TLS_CERT="leaf-chain.pem", MIRA_TLS_KEY="leaf.key",
                MIRA_TLS_CA="root.pem", MIRA_TLS_SERVER_NAME="127.0.0.1",
                MIRA_HTTPS_BIND=f"127.0.0.1:{port}",
            )
            # The occupied port makes a premature bind fail with a different error.
            cases = (
                ("MIRA_HTTP_MODE must", {"MIRA_HTTP_MODE": "htps"}),
                ("HTTPS settings require", {"MIRA_HTTP_MODE": None}),
                ("HTTPS settings require", {"MIRA_HTTP_MODE": "loopback"}),
                ("invalid MIRA_HTTPS_BIND", {"MIRA_HTTPS_BIND": "broken"}),
                ("MIRA_TLS_CERT must name", {"MIRA_TLS_CERT": None}),
                ("MIRA_TLS_KEY must name", {"MIRA_TLS_KEY": None}),
                ("cannot read MIRA_TLS_CERT", {"MIRA_TLS_CERT": "missing.pem"}),
                ("cannot read MIRA_TLS_KEY", {"MIRA_TLS_KEY": "missing.pem"}),
                ("valid PEM certificates", {"MIRA_TLS_CERT": "bad.pem"}),
                ("valid PEM certificates", {"MIRA_TLS_CERT": "bad-der.pem"}),
                ("valid PEM certificates", {"MIRA_TLS_CERT": "nested.pem"}),
                ("valid PEM certificates", {"MIRA_TLS_CERT": "mixed.pem"}),
                ("exceeds the PEM size limit", {"MIRA_TLS_CERT": "large.pem"}),
                ("one supported PEM private key", {"MIRA_TLS_KEY": "bad.pem"}),
                ("one supported PEM private key", {"MIRA_TLS_KEY": "nested-key.pem"}),
                ("one supported PEM private key", {"MIRA_TLS_KEY": "two-keys.pem"}),
                ("does not match MIRA_TLS_CERT", {"MIRA_TLS_KEY": "root.key"}),
                ("DNS name or IP address", {"MIRA_TLS_SERVER_NAME": None}),
                ("does not match MIRA_TLS_SERVER_NAME", {"MIRA_TLS_SERVER_NAME": "localhost"}),
                ("no valid server chain", {"MIRA_TLS_CERT": "leaf.pem"}),
                ("no valid server chain", {"MIRA_TLS_CERT": "expired-chain.pem"}),
                ("no valid server chain", {"MIRA_TLS_CERT": "future-chain.pem"}),
                ("no valid server chain", {"MIRA_TLS_CA": None}),
                ("valid PEM certificates", {"MIRA_TLS_CA": "bad.pem"}),
            )
            for expected, changes in cases:
                assert_rejected(binary, directory, env, expected, **changes)
        assert_health_and_transport(binary, directory, env, port)
        print(f"{len(cases)} startup denial cases and the HTTPS transport checks passed")


if __name__ == "__main__":
    main(Path(sys.argv[1]).resolve())
