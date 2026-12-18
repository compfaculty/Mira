"""Run only with the approved, disposable Linux ARM64 fixture."""

import json
import base64
import re
import os
from pathlib import Path
import secrets
import socket
import subprocess
import sys
import tempfile
from contextlib import contextmanager

os.environ["MIRA_TEST_AUTH_ORIGIN"] = "http://127.0.0.1:3000"
from python.mira_tools.integration.reference.admin_crud_http import http, ready, running
from python.mira_tools.integration.reference.session_http import login, request, password_request


class Database:
    def __init__(self, name, root_password):
        assert re.fullmatch(r"[a-z][a-z0-9_-]*", name)
        self.name = name
        self.auth = (
            "Basic "
            + base64.b64encode(f"fixture_root:{root_password}".encode()).decode()
        )

    def sql(self, query, *, token=None):
        status, _, body = http(
            8800,
            "POST",
            "/sql",
            headers={
                "Accept": "application/json",
                "Content-Type": "text/plain",
                "Surreal-NS": self.name,
                "Surreal-DB": self.name,
                "Authorization": self.auth if token is None else f"Bearer {token}",
            },
            body=query.encode(),
        )
        assert status == 200, (status, body)
        return json.loads(body)

    def query(self, query, *, token=None):
        results = self.sql(query, token=token)
        errors = [result for result in results if result["status"] != "OK"]
        assert not errors, errors
        return [result["result"] for result in results]


@contextmanager
def serve(folder, root, kind, *, executable=None, settings=None):
    name = "mira_" + kind
    binary = Path(sys.argv[2]).resolve() / (executable or "mira-example-" + kind)
    db = Database(name, root)
    migration, service = secrets.token_hex(20), secrets.token_hex(20)
    db.query(f"""
        DEFINE NAMESPACE `{name}`;
        DEFINE DATABASE `{name}`;
        DEFINE USER migrator ON DATABASE PASSWORD '{migration}' ROLES OWNER;
    """)
    config = {"MIRA_MIGRATION_USER": "migrator", "MIRA_MIGRATION_PASSWORD": migration}
    for _ in range(2):
        subprocess.run([binary, "migrate"], check=True, env=config, timeout=45)
    db.query(
        f"CREATE ONLY mira_service:reference SET password_hash=crypto::argon2::generate('{service}');"
    )
    # A runtime identity must never be able to mint staff accounts directly.
    status, _, body = http(
        8800,
        "POST",
        "/signin",
        headers={"Accept": "application/json", "Content-Type": "application/json"},
        body=json.dumps(
            dict(ns=name, db=name, ac="mira_reference_runtime", password=service)
        ).encode(),
    )
    assert status == 200
    db.sql(
        "CREATE mira_user:denied SET username='denied',password_hash='invalid',is_admin=true;",
        token=json.loads(body)["token"],
    )
    assert db.query("SELECT VALUE id FROM mira_user:denied;") == [[]]
    env = {"MIRA_DB_PASSWORD": service, **(settings or {})}
    if kind == "bookstore":
        env["MIRA_REFERENCE_TOTP_KEY"] = secrets.token_hex(32)
        config["MIRA_STAFF_PASSWORD"] = secrets.token_hex(20)
        config["MIRA_DEMO_PASSWORD"] = secrets.token_hex(20)
        subprocess.run([binary, "seed"], check=True, env=config, timeout=30)
    with running([binary], env, folder / f"{kind}.log") as process:
        ready(process, lambda: http(3000, "GET", "/readyz")[0] == 200)
        yield db, config


def auth(db):
    assert request("POST", "/totp/enroll", payload={})[0] == 404
    data = dict(username="reader", password=secrets.token_hex(16))
    assert request("POST", "/register", payload=data, origin=None)[0] == 403
    assert request("POST", "/register", payload={**data, "is_admin": True})[0] == 422
    status, _, body = request("POST", "/register", payload=data)
    assert status == 201, (status, body)
    assert request("POST", "/register", payload=data)[0] == 409
    assert password_request("/login", payload={**data, "password": "wrong"})[0] == 401
    cookie = login(data["username"], data["password"])
    assert request("GET", "/me")[0] == 401
    assert json.loads(request("GET", "/me", cookie=cookie)[2]) == {"username": "reader"}
    assert request("POST", "/logout", cookie=cookie)[0] == 204
    assert request("GET", "/me", cookie=cookie)[0] == 401
    cookie = login(data["username"], data["password"])
    db.query("UPDATE mira_session SET expires_at = time::now() - 1s;")
    assert request("GET", "/me", cookie=cookie)[0] == 401
    print("auth passed", flush=True)


def bookstore(db, config):
    password = config["MIRA_STAFF_PASSWORD"]
    from python.mira_tools.integration.reference.admin_crud_http import assert_status, csrf, get
    from python.mira_tools.integration.reference.admin_http import enroll, complete_totp
    from concurrent.futures import ThreadPoolExecutor

    assert "Atlas of Tides" in get("/", None)
    assert "&lt;script&gt;" in get("/?q=%3Cscript%3E", None)
    assert "Atlas of Tides" not in get("/?category=fiction", None)
    assert "The Blue Hour" in get("/?q=blue", None)
    assert "Add to cart" in get("/books/atlas", None)
    assert_status(401, "GET", "/cart")
    headers, _ = assert_status(
        303,
        "POST",
        "/session/login",
        form={"username": "reader", "password": config["MIRA_DEMO_PASSWORD"]},
    )
    reader = headers["Set-Cookie"].split(";")[0]
    assert "Welcome, reader" in get("/account", reader)
    assert_status(401, "GET", "/admin", reader)

    def add(cookie, key):
        assert_status(
            303,
            "POST",
            "/cart",
            cookie,
            form=dict(action="add", product=key, quantity="1"),
        )

    def basket(cookie):
        html = get("/cart", cookie)
        return dict(re.findall(r'name="(revision|total)" value="([^"]+)"', html))

    def pay(cookie, fields, outcome="approved"):
        return assert_status(
            303, "POST", "/checkout", cookie, form=dict(fields, outcome=outcome)
        )[0]["Location"]

    add(reader, "atlas")
    form = basket(reader)
    assert form["total"] == "1850"
    for qty in (2, 0):
        assert_status(
            303,
            "POST",
            "/cart",
            reader,
            form=dict(
                product="atlas", quantity=qty, action="set", revision=form["revision"]
            ),
        )
        form = basket(reader)
        if qty:
            assert form["total"] == "3700"
    assert "empty" in get("/cart", reader)
    add(reader, "atlas")
    form = basket(reader)
    assert_status(403, "POST", "/checkout", reader, form=form, origin=None)
    assert_status(
        409, "POST", "/checkout", reader, form=dict(form, outcome="approved", total="1")
    )
    declined = pay(reader, form, "declined")
    assert "Payment declined" in get(declined, reader)
    assert db.query("SELECT VALUE stock FROM book:atlas;") == [[8]]
    form = basket(reader)
    approved = pay(reader, form)
    assert pay(reader, form) == approved
    assert "Payment approved" in get(approved, reader)
    assert "Payment declined" in get("/orders", reader)
    assert db.query("SELECT VALUE stock FROM book:atlas;") == [[7]]
    assert len(db.query("SELECT VALUE id FROM payment;")[0]) == 2

    first = login("bookseller", password)
    assert_status(401, "GET", "/admin", first)
    factor, step, _ = enroll(first, password)
    pending = login("bookseller", password, pending=True)
    assert_status(401, "GET", "/admin", pending)
    staff = complete_totp(pending, factor, step)
    assert_status(404, "GET", approved, staff)
    for model in ("products", "categories", "orders", "payments", "users"):
        html = get("/admin/" + model, staff)
        assert "password_hash" not in html
    assert "2FA enabled" in get("/admin/users", staff)
    assert "Atlas of Tides" in get("/admin" + approved, staff)
    path = "/admin/categories/new"
    assert_status(403, "POST", path, staff, form={"label": "Poetry", "active": "true"})
    assert_status(
        303,
        "POST",
        path,
        staff,
        form={"label": "Poetry", "active": "true", "_csrf": csrf(path, staff)},
    )
    assert "Poetry" in get("/", None)
    path = "/admin" + approved + "/edit"
    assert_status(
        303,
        "POST",
        path,
        staff,
        form={"fulfillment": "shipped", "_csrf": csrf(path, staff)},
    )
    assert "shipped" in get(approved, reader)
    assert len(db.query("SELECT VALUE id FROM mira_admin_audit;")[0]) == 2
    path = "/admin/products/atlas/edit"
    assert_status(
        303,
        "POST",
        path,
        staff,
        form=dict(
            title="Atlas revised",
            author="Nora Bell",
            description="Updated",
            category="nature",
            cents=1850,
            stock_delta=0,
            active="true",
            _csrf=csrf(path, staff),
        ),
    )
    assert db.query("SELECT VALUE stock FROM book:atlas;") == [[7]]
    assert "Atlas of Tides" in get(approved, reader)
    assert "Atlas revised" in get("/books/atlas", reader)
    add(reader, "quiet")
    add(staff, "quiet")

    def race(cookie):
        from python.mira_tools.integration.reference.admin_crud_http import request as submit

        return submit(
            "POST", "/checkout", cookie, form=dict(basket(cookie), outcome="approved")
        )[0]

    with ThreadPoolExecutor(2) as pool:
        assert sorted(pool.map(race, [staff, reader])) == [303, 409]
    assert db.query("SELECT VALUE stock FROM book:quiet;") == [[0]]
    # Revoke the session while the cart handler is waiting for the form.
    data = b"action=add&product=blue&quantity=1"
    headers = (
        "POST /cart HTTP/1.1\r\nHost: 127.0.0.1:3000\r\n"
        f"Origin: http://127.0.0.1:3000\r\nCookie: {reader}\r\n"
        "Content-Type: application/x-www-form-urlencoded\r\n"
        f"Content-Length: {len(data)}\r\nExpect: 100-continue\r\nConnection: close\r\n\r\n"
    )
    with (
        socket.create_connection(("127.0.0.1", 3000), timeout=5) as conn,
        conn.makefile("rb") as wire,
    ):
        conn.sendall(headers.encode())
        assert wire.readline().split()[1] == b"100"
        assert wire.readline() == b"\r\n"
        assert_status(303, "POST", "/session/logout", reader, form={})
        conn.sendall(data)
        assert wire.readline().split()[1] == b"401"
    print("bookstore passed", flush=True)


@contextmanager
def fixture(folder):
    for port in (3000, 8800):
        with socket.socket() as probe:
            probe.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
            probe.bind(("127.0.0.1", port))
    root = secrets.token_hex(24)
    args = [
        sys.argv[1],
        "start",
        "--bind",
        "127.0.0.1:8800",
        "--user",
        "fixture_root",
        "--pass",
        root,
        "--deny-net",
        "--deny-http=mcp",
        "--deny-experimental=surrealism",
        "--deny-funcs=string::html::sanitize",
        f"surrealkv://{folder}/db?sync=every",
    ]
    with running(
        args,
        {
            "PATH": os.environ["PATH"],
            "HOME": os.environ["HOME"],
            "SURREAL_TELEMETRY_PROVIDER": "none",
        },
        folder / "db.log",
    ) as process:
        ready(process, lambda: http(8800, "GET", "/health")[0] == 200)
        yield root


def main(folder):
    with fixture(folder) as root:
        with serve(folder, root, "auth") as (db, _):
            auth(db)
        with serve(folder, root, "bookstore") as (db, config):
            bookstore(db, config)


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as folder:
        main(Path(folder))
