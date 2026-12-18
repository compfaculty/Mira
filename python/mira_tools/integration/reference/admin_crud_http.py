"""Exercise the mounted admin against a disposable SurrealDB 4.0.1 server."""

import argparse
import base64
from concurrent.futures import ThreadPoolExecutor
from contextlib import contextmanager
from http.client import HTTPConnection
import json
import os
from pathlib import Path
import re
import secrets
import socket
import subprocess
import sys
import tempfile
from threading import Barrier
import time
from urllib.parse import urlencode

from python.mira_tools.integration.reference.admin_http import check_admin, enroll
from python.mira_tools.integration.reference.session_http import login, session_cookie, upload_after_revoke
from python.mira_tools.integration.reference.totp_http import codes, recover, verify_code

from python.mira_tools.paths import EXAMPLES

APP = EXAMPLES / "reference-app"
ORIGIN = "http://127.0.0.1:3000"
SERVICE = "synthetic-service"
MIGRATOR = "synthetic-migrator"
PASSWORDS = {name: f"synthetic-{name}" for name in ("alice", "bob", "charlie")}


def http(port, method, path, *, headers=None, body=None):
    conn = HTTPConnection("127.0.0.1", port, timeout=8)
    try:
        conn.request(method, path, headers=headers or {}, body=body)
        response = conn.getresponse()
        return response.status, response.headers, response.read()
    finally:
        conn.close()


class Database:
    def __init__(self, name, root_password):
        assert re.fullmatch(r"[a-z][a-z0-9_-]*", name)
        self.name = name
        self.auth = "Basic " + base64.b64encode(f"fixture_root:{root_password}".encode()).decode()

    def sql(self, query, *, token=None):
        status, _, body = http(8000, "POST", "/sql", headers={
            "Accept": "application/json", "Content-Type": "text/plain",
            "Surreal-NS": self.name, "Surreal-DB": self.name,
            "Authorization": self.auth if token is None else f"Bearer {token}",
        }, body=query.encode())
        assert status == 200, (status, body)
        return json.loads(body)

    def query(self, query, *, token=None):
        results = self.sql(query, token=token)
        errors = [result for result in results if result["status"] != "OK"]
        assert not errors, errors
        return [result["result"] for result in results]

    def runtime_token(self):
        status, _, body = http(8000, "POST", "/signin", headers={
            "Accept": "application/json", "Content-Type": "application/json",
        }, body=json.dumps({
            "ns": self.name, "db": self.name, "ac": "mira_reference_runtime",
            "password": SERVICE,
        }).encode())
        assert status == 200, status
        return json.loads(body)["token"]


@contextmanager
def running(args, env, log):
    with log.open("w+") as output, subprocess.Popen(
        args, env=env, stdout=output, stderr=subprocess.STDOUT,
    ) as process:
        try:
            yield process
        except BaseException:
            output.seek(0)
            print(output.read(), file=sys.stderr)
            raise
        finally:
            if process.poll() is None:
                process.terminate()
                try:
                    process.wait(timeout=10)
                except subprocess.TimeoutExpired:
                    process.kill()


def ready(process, check):
    deadline = time.monotonic() + 15
    while time.monotonic() < deadline:
        assert process.poll() is None, process.returncode
        try:
            if check():
                return
        except OSError:
            pass
        time.sleep(0.1)
    raise AssertionError("Fixture server did not become ready")


@contextmanager
def disposable(surreal, path, name, binary, *, upgrade=False, bob_admin=True):
    # Avoid applying any fixture DDL to an already running database.
    with socket.socket() as probe:
        probe.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
        probe.bind(("127.0.0.1", 8000))
    root_password = secrets.token_hex(24)
    env = {key: value for key, value in os.environ.items() if not key.startswith(("SURREAL_", "MIRA_"))}
    env["SURREAL_TELEMETRY_PROVIDER"] = "none"
    db = Database(name, root_password)
    args = [
        surreal, "start", "--bind", "127.0.0.1:8000", "--user", "fixture_root", "--pass", root_password,
        "--deny-net", "--deny-http=mcp", "--deny-experimental=surrealism",
        "--deny-funcs=string::html::sanitize", f"surrealkv://{path / 'database'}?sync=every",
    ]
    with running(args, env, path / "surreal.log") as server:
        ready(server, lambda: http(8000, "GET", "/health")[0] == 200)
        db.query(f"""
            DEFINE NAMESPACE IF NOT EXISTS `{name}`;
            DEFINE DATABASE IF NOT EXISTS `{name}`;
            DEFINE USER fixture_migrator ON DATABASE PASSWORD '{MIGRATOR}' ROLES OWNER;
        """)
        existing = []
        if upgrade:
            migrations = sorted((APP / "migrations").glob("000[1-9]_*.surql"))
            assert len(migrations) == 9
            db.query("DEFINE TABLE IF NOT EXISTS mira_migration SCHEMAFULL PERMISSIONS NONE;")
            for migration in migrations:
                db.query(f"BEGIN; {migration.read_text()} CREATE ONLY mira_migration:`{migration.stem}`; COMMIT;")
            existing = db.query("SELECT VALUE id FROM mira_migration ORDER BY id;")[0]
            assert len(existing) == 9
            db.query("CREATE ONLY mira_item:legacy SET title = 'Preexisting item';")

        env.update(
            MIRA_REFERENCE_MIGRATION_USER="fixture_migrator",
            MIRA_REFERENCE_MIGRATION_PASSWORD=MIGRATOR,
            MIRA_REFERENCE_DB_PASSWORD=SERVICE,
            MIRA_REFERENCE_TOTP_KEY=secrets.token_hex(32),
            **{f"MIRA_TEST_{user.upper()}_PASSWORD": password for user, password in PASSWORDS.items()},
        )
        subprocess.run([binary, "migrate"], env=env, check=True, timeout=45)
        if upgrade:
            assert db.query("SELECT VALUE title FROM mira_item:legacy;") == [["Preexisting item"]]
            db.query("DELETE mira_item:legacy;")
        db.query(f"""
            CREATE ONLY mira_service:reference SET password_hash = crypto::argon2::generate('{SERVICE}');
            CREATE ONLY mira_user:alice SET username = 'alice', is_admin = true,
                password_hash = crypto::argon2::generate('{PASSWORDS["alice"]}');
            CREATE ONLY mira_user:bob SET username = 'bob', is_admin = {str(bob_admin).lower()},
                password_hash = crypto::argon2::generate('{PASSWORDS["bob"]}');
            CREATE ONLY mira_user:charlie SET username = 'charlie',
                password_hash = crypto::argon2::generate('{PASSWORDS["charlie"]}');
            CREATE ONLY mira_admin_audit:sentinel SET principal_id = 'fixture', correlation_id = 'sentinel',
                model_slug = 'items', action = 'create', occurred_at = time::now(),
                outcome = 'applied', changed_fields = [];
            DELETE mira_admin_audit_receipt:sentinel;
        """)
        [ledger] = db.query("SELECT VALUE id FROM mira_migration ORDER BY id;")
        assert len(ledger) == 10 and set(existing).issubset(ledger)
        assert any("0010_admin_audit" in row for row in ledger)
        subprocess.run([binary, "migrate"], env=env, check=True, timeout=45)
        assert db.query("SELECT VALUE id FROM mira_migration ORDER BY id;") == [ledger]
        assert db.query("SELECT VALUE correlation_id FROM mira_admin_audit;") == [["sentinel"]]
        yield db, env


def request(method, path, cookie=None, *, form=None, origin=ORIGIN):
    headers = {}
    if origin is not None:
        headers["Origin"] = origin
    if cookie is not None:
        headers["Cookie"] = cookie
    body = None
    if form is not None:
        headers["Content-Type"] = "application/x-www-form-urlencoded"
        body = urlencode(form).encode()
    return http(3000, method, path, headers=headers, body=body)


def assert_status(expected, method, path, cookie=None, **kwargs):
    status, headers, body = request(method, path, cookie, **kwargs)
    assert status == expected, (method, path, status, expected, body)
    return headers, body


def get(path, cookie):
    headers, body = assert_status(200, "GET", path, cookie)
    assert headers["Cache-Control"] == "no-store"
    assert headers["Content-Type"] == "text/html; charset=utf-8"
    assert headers["Content-Security-Policy"].startswith("default-src 'none';")
    assert headers["X-Content-Type-Options"] == "nosniff"
    assert b"<script" not in body and b" style=" not in body
    return body.decode()


def csrf(path, cookie):
    match = re.search(r'name="_csrf" value="([0-9a-f]{64})"', get(path, cookie))
    assert match is not None
    return match[1]


def sign_in(name):
    password = PASSWORDS[name]
    first = login(name, password)
    check_admin(first, 401)
    factor, step, recovery = enroll(first, password)
    pending = login(name, password, pending=True)
    check_admin(pending, 401)
    return redeem(pending, recovery[0]), recovery[1], factor, step


def totp_login(name, factor, last_step):
    pending = login(name, PASSWORDS[name], pending=True)
    now = time.time()
    if int(now) // 30 <= last_step:
        time.sleep(30 - (now % 30) + 0.1)
    step = max(last_step + 1, int(time.time()) // 30)
    code, _ = codes(factor, step)
    status, headers, _ = verify_code(pending, code)
    assert status == 204, status
    return session_cookie(headers, 1800), step


def redeem(pending, code):
    status, headers, _ = recover(pending, code)
    assert status == 204
    return session_cookie(headers, 1800)


def redirect(path, cookie, fields):
    headers, _ = assert_status(303, "POST", path, cookie, form=fields)
    assert headers["Location"] == "/admin/items"
    assert headers["Cache-Control"] == "no-store"


def deny_revoked_upload(db, cookie, token):
    payload = urlencode({"title": "Revoked upload", "_csrf": token}).encode()
    headers = (
        "POST /admin/items/new HTTP/1.1\r\n"
        "Host: 127.0.0.1:3000\r\n"
        f"Origin: {ORIGIN}\r\nCookie: {cookie}\r\n"
        "Content-Type: application/x-www-form-urlencoded\r\n"
        f"Content-Length: {len(payload)}\r\n"
        "Expect: 100-continue\r\nConnection: close\r\n\r\n"
    )
    with socket.create_connection(("127.0.0.1", 3000), timeout=5) as conn, conn.makefile("rb") as wire:
        conn.sendall(headers.encode())
        assert wire.readline().split()[1] == b"100"
        assert wire.readline() == b"\r\n"
        db.query("UPDATE mira_user:alice SET is_admin = false;")
        try:
            conn.sendall(payload)
            assert wire.readline().split()[1] == b"401"
        finally:
            db.query("UPDATE mira_user:alice SET is_admin = true;")


def verify_concurrent_updates(db, cookie, token):
    db.query("CREATE ONLY mira_item:race SET title = 'Original', owner = mira_user:alice;")
    titles = [f"Writer {index}" for index in range(8)]
    start = Barrier(len(titles))

    def update(title):
        start.wait(timeout=5)
        status, headers, body = request(
            "POST", "/admin/items/race/edit", cookie, form={"title": title, "_csrf": token},
        )
        if status == 303:
            assert headers["Location"] == "/admin/items"
        else:
            assert status == 409 and b"The record changed" in body, (status, body)
        return status

    with ThreadPoolExecutor(max_workers=len(titles)) as workers:
        statuses = list(workers.map(update, titles))

    applied = {title for title, status in zip(titles, statuses) if status == 303}
    [[stored]] = db.query("SELECT VALUE title FROM mira_item:race;")
    [outcomes] = db.query("SELECT VALUE outcome FROM mira_admin_audit WHERE record_id = 'race';")
    # Scheduling can serialize some writes. Every admitted write has one audit
    # row, and each conflicting transaction leaves neither an item nor an audit write.
    assert stored in applied
    assert outcomes == ["applied"] * len(applied)
    assert db.query("SELECT * FROM mira_admin_audit_receipt;") == [[]]
    print(f"Concurrent updates: {statuses.count(303)} committed, {statuses.count(409)} conflicts", flush=True)


def verify(db):
    for path in ("/admin", "/admin/items", "/admin/assets/admin.css", "/admin/items/new"):
        assert_status(401, "GET", path)
    assert_status(401, "POST", "/admin/items/new", form={"title": "denied"})
    alice, spare_code, alice_factor, alice_step = sign_in("alice")
    bob, _, _, _ = sign_in("bob")
    charlie, _, _, _ = sign_in("charlie")
    check_admin(alice, 200)
    check_admin(bob, 200)
    check_admin(charlie, 401)

    db.query("""
        CREATE ONLY mira_item:new SET title = 'Reserved ID', owner = mira_user:alice;
        CREATE ONLY mira_item:bob_item SET title = 'Bob private', owner = mira_user:bob;
        CREATE ONLY mira_item:unowned SET title = 'Unowned';
        CREATE ONLY mira_item:alpha SET title = 'Alpha record', owner = mira_user:alice;
        CREATE ONLY mira_item:omega SET title = 'Omega record', owner = mira_user:alice;
        CREATE ONLY mira_item:`_legacy` SET title = 'Legacy external ID', owner = mira_user:alice;
    """)
    rows_before = db.query("SELECT id, title, owner FROM mira_item ORDER BY id;")
    assert 'href="/admin/items"' in get("/admin", alice)
    css_headers, styles = assert_status(200, "GET", "/admin/assets/admin.css", alice)
    assert css_headers["Content-Type"] == "text/css; charset=utf-8"
    assert css_headers["X-Content-Type-Options"] == "nosniff" and b":focus-visible" in styles
    assert 'name="_csrf"' in get("/admin/items/new", alice)
    assert "Reserved ID" in get("/admin/items/%6Eew", alice)
    assert_status(400, "GET", "/admin/items/%256Eew", alice)

    page = get("/admin/items?q=record&search_field=title&sort=title&dir=desc&page_size=1", alice)
    assert "Omega record" in page and "Alpha record" not in page and "Next page" in page
    page = get("/admin/items?q=record&sort=title&dir=desc&page_size=1&page=2", alice)
    assert "Alpha record" in page and "Omega record" not in page and "Previous page" in page
    page = get("/admin/items?filter_field=title&filter_value=Reserved+ID", alice)
    assert "Reserved ID" in page and "Alpha record" not in page
    assert "Bob private" not in get("/admin/items", alice)
    assert "Bob private" in get("/admin/items", bob)
    assert "Unowned" not in get("/admin/items", alice)
    assert "Legacy external ID" not in get("/admin/items", alice)
    for path in ("/admin/items/bob_item", "/admin/items/bob_item/edit", "/admin/items/bob_item/delete",
                 "/admin/items/unowned", "/admin/items/absent"):
        assert_status(404, "GET", path, alice)
    for table in ("mira_user", "mira_session", "mira_totp", "mira_recovery_event",
                  "mira_factor_reset_event", "mira_service", "mira_login_budget",
                  "mira_migration", "mira_admin_audit", "mira_admin_audit_receipt", "unregistered"):
        assert_status(404, "GET", f"/admin/{table}", alice)

    new = "/admin/items/new"
    token = csrf(new, alice)
    bob_token = csrf(new, bob)
    for method, path, payload, revoke in (
        ("POST", "/items", {"title": "Must not commit"},
         lambda: db.query("DELETE mira_session WHERE owner = mira_user:alice;")),
        ("PUT", "/items/alpha", {"title": "Must not update"},
         lambda: db.query("UPDATE mira_session:alice SET token_hash = 'replaced-session';")),
        ("DELETE", "/items/alpha", {"title": "Must not delete"},
         lambda: db.query("DELETE mira_session WHERE owner = mira_user:alice;")),
        ("POST", "/items", {"title": "Expired session must not commit"},
         lambda: db.query("UPDATE mira_session:alice SET expires_at = time::now() - 1s;")),
    ):
        before_race = db.query("SELECT id, title, owner FROM mira_item ORDER BY id;")
        assert upload_after_revoke(alice, revoke, method=method, path=path, payload=payload) == 401
        assert db.query("SELECT id, title, owner FROM mira_item ORDER BY id;") == before_race
        alice, alice_step = totp_login("alice", alice_factor, alice_step)
    deny_revoked_upload(db, alice, token)
    for path in (new, "/admin/items/alpha/edit", "/admin/items/alpha/delete"):
        for form in ({"title": "denied"}, {"_csrf": "wrong"}, {"_csrf": bob_token},
                     [("_csrf", token), ("_csrf", token)]):
            assert_status(403, "POST", path, alice, form=form)
    assert_status(403, "POST", new, alice, origin=None, form={"title": "denied", "_csrf": token})
    assert_status(403, "POST", new, alice, origin="https://other.invalid", form={"_csrf": token})
    assert_status(413, "POST", new, alice, form={"title": "x" * 65_536, "_csrf": token})
    pending = login("alice", PASSWORDS["alice"], pending=True)
    old_cookie = alice
    alice = redeem(pending, spare_code)
    check_admin(old_cookie, 401)
    assert_status(403, "POST", new, alice, form={"title": "denied", "_csrf": token})
    token = csrf(new, alice)
    for path in (new, "/admin/items/alpha/edit"):
        for field in ("owner", "password_hash", "unknown", "id"):
            _, body = assert_status(422, "POST", path, alice, form={
                "title": "denied", "_csrf": token, field: "tampered-secret",
            })
            assert b"tampered-secret" not in body and b"password_hash" not in body
        assert_status(422, "POST", path, alice, form=[("_csrf", token), ("title", "One"), ("title", "Two")])
    assert db.query("SELECT VALUE correlation_id FROM mira_admin_audit;") == [["sentinel"]]
    assert db.query("SELECT id, title, owner FROM mira_item ORDER BY id;") == rows_before

    for query in (
        {"sort": "title DESC", "dir": "asc"}, {"sort": "title", "dir": "desc;"},
        {"filter_field": "owner", "filter_value": "x"}, {"q": "x" * 257}, {"page_size": "21"},
    ):
        assert_status(400, "GET", "/admin/items?" + urlencode(query), alice)
    literal = "' OR true"
    assert "No records found." in get(
        "/admin/items?" + urlencode({"filter_field": "title", "filter_value": literal}), alice,
    )

    for title in ("   ", "x" * 101):
        assert_status(422, "POST", new, alice, form={"title": title, "_csrf": token})
    attack = '<script>alert(1)</script> " onfocus="x &'
    redirect(new, alice, {"title": f"  {attack}  ", "_csrf": token})
    [[item]] = db.query("SELECT id, title, owner FROM mira_item WHERE string::starts_with(title, '<script>');")
    assert item["title"] == attack and item["owner"] == "mira_user:alice"
    key = item["id"].split(":", 1)[1]
    assert re.fullmatch(r"[a-zA-Z0-9_-]+", key)
    detail = f"/admin/items/{key}"
    detail_html = get(detail, alice)
    assert "&lt;script&gt;alert(1)&lt;/script&gt;" in detail_html
    edit_html = get(detail + "/edit", alice)
    assert 'value="&lt;script&gt;alert(1)&lt;/script&gt; &quot; onfocus=&quot;x &amp;"' in edit_html
    page = get("/admin/items?" + urlencode({"q": attack, "filter_field": "title", "filter_value": attack}), alice)
    assert "&lt;script&gt;" in page and "%3Cscript%3E" in page
    assert_status(404, "POST", detail + "/edit", bob, form={"title": "Other owner", "_csrf": bob_token})
    assert_status(404, "POST", detail + "/delete", bob, form={"_csrf": bob_token})

    redirect(detail + "/edit", alice, {"title": "  Renamed  ", "_csrf": token})
    assert "Renamed" in get(detail, alice)
    assert "Confirm deletion" in get(detail + "/delete", alice)

    audit_before = db.query("SELECT * FROM mira_admin_audit;")[0]
    db.query("DEFINE FIELD OVERWRITE occurred_at ON mira_admin_audit TYPE datetime ASSERT false;")
    assert_status(503, "POST", detail + "/edit", alice, form={"title": "Rollback", "_csrf": token})
    db.query("DEFINE FIELD OVERWRITE occurred_at ON mira_admin_audit TYPE datetime;")
    assert "Renamed" in get(detail, alice)
    assert db.query("SELECT * FROM mira_admin_audit;")[0] == audit_before

    db.query("DEFINE TABLE OVERWRITE mira_admin_audit SCHEMAFULL PERMISSIONS NONE;")
    assert_status(503, "POST", detail + "/edit", alice, form={"title": "Rollback", "_csrf": token})
    assert_status(503, "POST", detail + "/delete", alice, form={"_csrf": token})
    assert_status(503, "POST", new, alice, form={"title": "Rollback", "_csrf": token})
    assert "Renamed" in get(detail, alice)
    assert db.query("SELECT VALUE id FROM mira_item WHERE title = 'Rollback';") == [[]]
    assert db.query("SELECT * FROM mira_admin_audit;")[0] == audit_before
    db.query("""
        DEFINE TABLE OVERWRITE mira_admin_audit SCHEMAFULL
            PERMISSIONS FOR create WHERE $auth.id = mira_service:reference;
    """)

    redirect(detail + "/delete", alice, {"_csrf": token})
    assert_status(404, "GET", detail, alice)
    assert_status(404, "POST", detail + "/edit", alice, form={"title": "Gone", "_csrf": token})
    assert_status(404, "POST", detail + "/delete", alice, form={"_csrf": token})
    [audit] = db.query("SELECT * FROM mira_admin_audit WHERE correlation_id != 'sentinel';")
    permitted = {"id", "record_id", "principal_id", "correlation_id", "model_slug",
                 "action", "occurred_at", "outcome", "changed_fields"}
    assert all(set(row) <= permitted for row in audit)
    assert all(row["changed_fields"] == ([] if row["outcome"] != "applied" or row["action"] == "delete"
                                         else ["title"]) for row in audit)
    assert {(row["principal_id"], row["action"], row["outcome"]) for row in audit} == {
        ("mira_user:alice", "create", "applied"), ("mira_user:alice", "create", "rejected"),
        ("mira_user:alice", "update", "applied"), ("mira_user:bob", "update", "not_found"),
        ("mira_user:bob", "delete", "not_found"), ("mira_user:alice", "update", "not_found"),
        ("mira_user:alice", "delete", "not_found"), ("mira_user:alice", "delete", "applied"),
    }
    assert len({row["correlation_id"] for row in audit}) == len(audit) == 9
    assert db.query("SELECT * FROM mira_admin_audit_receipt;") == [[]]
    runtime = db.runtime_token()
    assert db.query("SELECT * FROM mira_admin_audit;", token=runtime) == [[]]
    db.sql("CREATE ONLY mira_admin_audit_receipt:forged;", token=runtime)
    assert db.query("SELECT * FROM mira_admin_audit_receipt:forged;") == [[]]
    # Denied updates and deletes can return an empty set instead of an error.
    db.sql("UPDATE mira_admin_audit:sentinel SET outcome = 'rejected'; DELETE mira_admin_audit:sentinel;", token=runtime)
    assert db.query("SELECT VALUE outcome FROM mira_admin_audit:sentinel;") == [["applied"]]
    verify_concurrent_updates(db, alice, token)


def main(surreal, binary, database, upgrade):
    with tempfile.TemporaryDirectory(prefix="mira-admin-crud-") as directory:
        path = Path(directory)
        with disposable(surreal, path, database, binary, upgrade=upgrade) as (db, env):
            with running([binary], env, path / "app.log") as app:
                ready(app, lambda: http(3000, "GET", "/readyz")[0] == 200)
                # Passwords here are synthetic. Keep the existing auth helpers on
                # their default loopback endpoint and cookie name.
                os.environ.update({k: v for k, v in env.items() if k.startswith("MIRA_TEST_")})
                verify(db)
    print("Mounted admin CRUD, scoped denials, audit rollback, and append-only permissions passed")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("surreal", type=Path)
    parser.add_argument("binary", type=Path)
    parser.add_argument("--database", default="mira_reference")
    parser.add_argument("--upgrade", action="store_true", help="Provision the schema through migration 0009 first")
    arguments = parser.parse_args()
    main(arguments.surreal.resolve(), arguments.binary.resolve(), arguments.database, arguments.upgrade)
