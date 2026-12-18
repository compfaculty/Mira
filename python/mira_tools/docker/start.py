"""Ephemeral Compose demo. All credentials and database files die with the container."""

import asyncio
import base64
from contextlib import closing, ExitStack
import hashlib
from http.client import HTTPConnection
import json
import os
from pathlib import Path
import secrets
import signal
import subprocess
import sys
import time

DATABASES = {
    "bookstore": "bookstore",
    "auth-service": "auth",
    "jwt": "jwt",
    "account-recovery": "recovery",
    "mfa": "mfa",
    "rbac": "rbac",
    "api-keys": "api_keys",
}
DIGEST = "fcd3daedd6153c53da44846da549ff5ba1d80d6694a3b20afde400124282d0f6"
PRIVATE = Path("/tmp/demo")


def healthy(port, path):
    try:
        with closing(HTTPConnection("127.0.0.1", port, timeout=1)) as conn:
            conn.request("GET", path, headers={"Host": "127.0.0.1:3000"})
            return conn.getresponse().status == 200
    except OSError:
        return False


def stop(process):
    if process.poll() is None:
        process.terminate()
        try:
            process.wait(timeout=4)
        except subprocess.TimeoutExpired:
            process.kill()
            process.wait()


def launch(stack, args, env, port, path):
    process = subprocess.Popen(args, env=env)
    stack.callback(stop, process)
    for _ in range(100):
        if process.poll() is not None:
            raise SystemExit(f"{args[0]} stopped before readiness")
        if healthy(port, path):
            return process
        time.sleep(0.1)
    raise SystemExit(f"{args[0]} did not become ready")


def database(stack, name):
    with open("/surreal", "rb") as file:
        if hashlib.file_digest(file, "sha256").hexdigest() != DIGEST:
            raise SystemExit("Unexpected SurrealDB digest. See ADR 0004.")
    root = secrets.token_hex(32)
    process = launch(
        stack,
        [
            "/surreal",
            "start",
            "--bind",
            "127.0.0.1:8800",
            "--deny-net",
            "--deny-http=mcp",
            "--deny-experimental=surrealism",
            "--deny-funcs=string::html::sanitize",
            "surrealkv:///tmp/demo/db?sync=every",
        ],
        {
            "SURREAL_USER": "operator",
            "SURREAL_PASS": root,
            "SURREAL_TELEMETRY_PROVIDER": "none",
            "SURREAL_LOG": "error",
        },
        8800,
        "/health",
    )

    def sql(statement):
        auth = base64.b64encode(f"operator:{root}".encode()).decode()
        headers = {
            "Authorization": "Basic " + auth,
            "Surreal-NS": name,
            "Surreal-DB": name,
            "Accept": "application/json",
            "Content-Type": "text/plain",
        }
        with closing(HTTPConnection("127.0.0.1", 8800, timeout=10)) as conn:
            conn.request("POST", "/sql", statement.encode(), headers)
            response = conn.getresponse()
            if response.status != 200 or any(
                r["status"] != "OK" for r in json.load(response)
            ):
                raise SystemExit("Database provisioning failed")

    # Only fixed identifiers and generated hexadecimal passwords enter SQL.
    migration = secrets.token_hex(32)
    sql(
        f"DEFINE NAMESPACE `{name}`; DEFINE DATABASE `{name}`; "
        f"DEFINE USER migrator ON DATABASE PASSWORD '{migration}' ROLES OWNER;"
    )
    return (
        process,
        sql,
        {"MIRA_MIGRATION_USER": "migrator", "MIRA_MIGRATION_PASSWORD": migration},
    )


def provision(stack, app, binary, env):
    process, sql, migration = database(stack, "mira_" + DATABASES[app])
    subprocess.run([binary, "migrate"], env=migration, timeout=45, check=True)
    service = secrets.token_hex(32)
    sql(
        f"CREATE ONLY mira_service:reference SET password_hash=crypto::argon2::generate('{service}');"
    )
    env["MIRA_DB_PASSWORD"] = service
    if app in ("bookstore", "mfa"):
        env["MIRA_REFERENCE_TOTP_KEY"] = secrets.token_hex(32)
    if app == "jwt":
        env["MIRA_JWT_KEY"] = secrets.token_hex(32)
    if app == "account-recovery":
        (PRIVATE / "mail").mkdir()
        env["MIRA_OUTBOX"] = str(PRIVATE / "mail")
    if app == "bookstore":
        reader, staff = secrets.token_hex(12), secrets.token_hex(12)
        subprocess.run(
            [binary, "seed"],
            env={
                **migration,
                "MIRA_DEMO_PASSWORD": reader,
                "MIRA_STAFF_PASSWORD": staff,
            },
            timeout=30,
            check=True,
        )
        (PRIVATE / "accounts").write_text(f"reader {reader}\nbookseller {staff}\n")
    return process


async def pump(reader, writer):
    while data := await reader.read(65536):
        writer.write(data)
        await writer.drain()
    writer.write_eof()


async def serve(processes):
    # Docker forwards to the container interface. Keep the examples' existing
    # loopback listener and exact Host/Origin checks, forwarding bytes unchanged.
    slots = asyncio.Semaphore(64)

    async def forward(reader, writer):
        backend = None
        try:
            if slots.locked():
                return
            async with slots, asyncio.timeout(120):
                source, backend = await asyncio.open_connection("127.0.0.1", 3000)
                async with asyncio.TaskGroup() as group:
                    group.create_task(pump(reader, backend))
                    group.create_task(pump(source, writer))
        except* OSError:
            pass
        finally:
            writer.close()
            if backend:
                backend.close()

    async with await asyncio.start_server(forward, "0.0.0.0", 8080):
        print("Ready at http://127.0.0.1:3000", flush=True)
        while all(p.poll() is None for p in processes):
            await asyncio.sleep(0.5)
        raise SystemExit("Demo process stopped")


def main(app):
    if app == "health":
        sys.exit(0 if healthy(8080, "/healthz") else 1)
    if app not in DATABASES and app != "rest-api":
        raise SystemExit("Unknown example")
    os.umask(0o077)
    PRIVATE.mkdir()
    binary = {
        "rest-api": "mira-example-rest-api",
        "auth-service": "mira-example-auth",
        "bookstore": "mira-example-bookstore",
    }.get(app, "auth-" + app)
    binary = "/demo/" + binary
    signal.signal(signal.SIGTERM, lambda *_: sys.exit(0))
    with ExitStack() as stack:
        processes = []
        env = {}
        if app in DATABASES:
            processes.append(provision(stack, app, binary, env))
        processes.append(
            launch(stack, [binary], env, 3000, "/readyz" if env else "/healthz")
        )
        asyncio.run(serve(processes))


if __name__ == "__main__":
    main(sys.argv[1])
