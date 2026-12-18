"""Exercise each cookbook binary against a disposable, isolated SurrealDB."""

from concurrent.futures import ThreadPoolExecutor
import json
import argparse
import subprocess
from pathlib import Path
import secrets
import sys
import tempfile
from threading import Barrier
import time

from python.mira_tools.integration.examples.live import fixture, serve
from python.mira_tools.integration.reference.session_http import login, request, session_cookie
from python.mira_tools.integration.reference.admin_http import enroll, complete_totp
from python.mira_tools.integration.reference.totp_http import recover


def call(status, method, path, cookie=None, data=None, bearer=None):
    headers = {} if bearer is None else {"Authorization": "Bearer " + bearer}
    code, meta, body = request(
        method, path, payload=data, cookie=cookie, headers=headers
    )
    assert status == code, (method, path.split("/")[1], status, code)
    assert meta["Cache-Control"] == "no-store"
    if meta.get_content_type() == "application/json":
        return json.loads(body)
    return body


def user(name):
    password = secrets.token_hex(18)
    call(201, "POST", "/register", data=dict(username=name, password=password))
    return login(name, password), password


def rbac(db, folder):
    owner, _ = user("owner")
    other, _ = user("guest")
    a = call(201, "POST", "/notebooks", owner, {"title": "A"})
    b = call(201, "POST", "/notebooks", owner, {"title": "B"})
    book = "/notebooks/" + a["id"]

    def grant(role, cookie=owner, status=204):
        call(
            status, "POST", book + "/members", cookie, dict(username="guest", role=role)
        )

    call(401, "GET", book)
    call(404, "GET", book, other)
    grant("viewer")
    assert call(200, "GET", book, other) == a
    call(404, "PATCH", book, other, {"title": "denied"})
    assert call(200, "GET", book, owner) == a
    grant("editor", other, 404)
    grant("owner", owner, 422)
    grant("editor")
    call(204, "PATCH", book, other, {"title": "edited"})
    assert call(200, "GET", book, owner)["title"] == "edited"
    call(404, "GET", "/notebooks/" + b["id"], other)
    grant("remove")
    call(404, "GET", book, other)
    call(404, "PATCH", book, other, {"title": "denied"})


def jwt(db, folder, jwt_key):
    owner, _ = user("owner")
    other, _ = user("guest")
    call(401, "POST", "/tokens")
    pair = call(200, "POST", "/tokens", owner)
    token = pair["access_token"]
    import base64, hashlib, hmac

    head, payload, tag = token.split(".")
    expected = hmac.digest(
        bytes.fromhex(jwt_key), f"{head}.{payload}".encode(), hashlib.sha256
    )
    assert base64.urlsafe_b64encode(expected).decode().rstrip("=") == tag
    assert call(200, "GET", "/me", bearer=token) == "owner"
    call(401, "GET", "/me", owner)
    call(
        401,
        "GET",
        "/me",
        bearer=token[:-4] + ("a" if token[-4] != "a" else "b") + token[-3:],
    )
    call(401, "GET", "/me", bearer=pair["refresh_token"])

    def rotate(pair, code=200):
        return call(
            code, "POST", "/refresh", data={"refresh_token": pair["refresh_token"]}
        )

    newer = rotate(pair)
    assert newer["refresh_token"] != pair["refresh_token"]
    rotate(pair, 401)
    rotate(newer, 401)
    call(401, "GET", "/me", bearer=newer["access_token"])
    second = call(200, "POST", "/tokens", owner)
    path = "/tokens/" + second["family"]
    call(404, "DELETE", path, other)
    call(200, "GET", "/me", bearer=second["access_token"])
    call(204, "DELETE", path, owner)
    rotate(second, 401)
    call(401, "GET", "/me", bearer=second["access_token"])
    third = call(200, "POST", "/tokens", owner)
    barrier = Barrier(2, timeout=5)

    def race(_):
        barrier.wait()
        return request(
            "POST", "/refresh", payload={"refresh_token": third["refresh_token"]}
        )[0]

    with ThreadPoolExecutor(2) as pool:
        codes = sorted(pool.map(race, range(2)))
    assert codes in ([200, 401], [200, 409]), codes
    db.query("UPDATE token_family SET expires_at=time::now()-1s;")
    call(401, "GET", "/me", bearer=third["access_token"])


def keys(db, folder):
    owner, _ = user("owner")
    other, _ = user("guest")
    call(401, "POST", "/keys", data={"scope": "read"})
    call(422, "POST", "/keys", owner, {"scope": "admin"})
    reader = call(201, "POST", "/keys", owner, {"scope": "read"})
    key = call(201, "POST", "/keys", owner, {"scope": "read_write"})
    assert call(200, "GET", "/keys", other) == []
    listed = call(200, "GET", "/keys", owner)
    assert call(200, "GET", "/keys?after=" + listed[0]["key_id"], owner) == listed[1:]
    assert len(listed) == 2 and all(
        set(row) == {"key_id", "writable", "expires_at"} for row in listed
    )
    call(401, "GET", "/counter", owner)
    call(403, "POST", "/counter", bearer=reader["key"])
    assert call(200, "GET", "/counter", bearer=reader["key"]) == 0
    assert call(200, "POST", "/counter", bearer=key["key"]) == 1
    path = "/keys/" + key["id"]
    call(404, "DELETE", path, other)
    call(404, "POST", path + "/rotate", other)
    new = call(200, "POST", path + "/rotate", owner)
    call(401, "GET", "/counter", bearer=key["key"])
    assert call(200, "GET", "/counter", bearer=new["key"]) == 1
    call(204, "DELETE", path, owner)
    call(401, "GET", "/counter", bearer=new["key"])
    db.query("UPDATE api_key SET expires_at=time::now()-1s;")
    call(401, "GET", "/counter", bearer=reader["key"])


def mfa(db, folder):
    first, password = user("owner")
    call(200, "GET", "/me", first)
    call(403, "GET", "/vault", first)
    factor, step, codes = enroll(first, password)
    call(401, "GET", "/vault", first)
    pending = login("owner", password, pending=True)
    call(401, "GET", "/vault", pending)
    call(401, "GET", "/me", pending)
    verified = complete_totp(pending, factor, step)
    assert call(200, "GET", "/vault", verified) == b"vault unlocked"
    call(401, "GET", "/vault", pending)
    pending = login("owner", password, pending=True)
    status, headers, _ = recover(pending, codes[0])
    assert status == 204
    call(200, "GET", "/vault", session_cookie(headers, 1800))
    pending = login("owner", password, pending=True)
    assert recover(pending, codes[0])[0] == 422
    call(401, "GET", "/vault", pending)


def recovery(db, folder):
    owner, old = user("owner")
    other, _ = user("guest")

    def message(kind):
        file = folder / f"owner.{kind}.txt"
        assert file.stat().st_mode & 0o077 == 0
        return file.read_text().splitlines()[-1]

    def forgot(name):
        time.sleep(0.25)  # Allow the global password-work budget to refill.
        assert (
            call(
                202, "POST", "/password/forgot", data={"email": name + "@example.test"}
            )
            == b""
        )

    forgot("missing")
    forgot("owner")
    assert not (folder / "owner.reset.txt").exists()
    call(403, "GET", "/verified", owner)
    call(202, "POST", "/email/send", owner)
    proof = {"token": message("verify")}
    call(400, "POST", "/email/verify", other, proof)
    call(204, "POST", "/email/verify", owner, proof)
    call(400, "POST", "/email/verify", owner, proof)
    call(200, "GET", "/verified", owner)
    forgot("owner")
    new = secrets.token_hex(20)
    data = {"token": message("reset"), "password": new}
    db.query("UPDATE delivery SET reset_until=time::now()-1s;")
    call(400, "POST", "/password/reset", data=data)
    forgot("owner")
    call(400, "POST", "/password/reset", data=data)
    data["token"] = message("reset")
    # A racing old-password login may finish first, but its session must
    # never survive a successful reset.
    time.sleep(1.1)
    barrier = Barrier(2, timeout=5)

    def race(reset):
        barrier.wait()
        if reset:
            return request("POST", "/password/reset", payload=data)
        return request("POST", "/login", payload=dict(username="owner", password=old))

    with ThreadPoolExecutor(2) as pool:
        reset_result, login_result = pool.map(race, [True, False])
    if reset_result[0] == 409:
        call(204, "POST", "/password/reset", data=data)
    else:
        assert reset_result[0] == 204, reset_result[0]
    assert login_result[0] in (204, 401, 503), login_result[0]
    if login_result[0] == 204:
        stale = session_cookie(login_result[1], 1800)
        call(401, "GET", "/verified", stale)
    call(400, "POST", "/password/reset", data=data)
    call(401, "GET", "/verified", owner)
    from python.mira_tools.integration.reference.session_http import password_attempt

    assert password_attempt("owner", old)[0] == 401
    call(200, "GET", "/verified", login("owner", new))


RECIPES = {
    "rbac": ("rbac", rbac),
    "jwt": ("jwt", jwt),
    "api-keys": ("api_keys", keys),
    "mfa": ("mfa", mfa),
    "account-recovery": ("recovery", recovery),
}


def main(folder):
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("surreal")
    parser.add_argument("binaries")
    parser.add_argument("--walkthroughs", action="store_true")
    parser.add_argument("recipes", nargs="*")
    args = parser.parse_intermixed_args()
    selected = args.recipes or RECIPES
    if not set(selected).issubset(RECIPES):
        parser.error("recipes: " + ", ".join(RECIPES))
    if not __debug__:
        parser.error("assertions must be enabled")
    with fixture(folder) as root:
        for name in selected:
            kind, test = RECIPES[name]
            env = {}
            if name == "mfa":
                env["MIRA_REFERENCE_TOTP_KEY"] = secrets.token_hex(32)
            if name == "jwt":
                env["MIRA_JWT_KEY"] = secrets.token_hex(32)
            if name == "account-recovery":
                env["MIRA_OUTBOX"] = str(folder)
            with serve(folder, root, kind, executable="auth-" + name, settings=env) as (
                db,
                _,
            ):
                if args.walkthroughs:
                    subprocess.run(
                        [sys.executable, "-B", "-m", "python.mira_tools.examples.client", name],
                        check=True,
                        timeout=65,
                        env={"MIRA_OUTBOX": str(folder)},
                    )
                elif test is jwt:
                    jwt(db, folder, env["MIRA_JWT_KEY"])
                else:
                    test(db, folder)
            print(name, "passed", flush=True)


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as path:
        main(Path(path).resolve())
