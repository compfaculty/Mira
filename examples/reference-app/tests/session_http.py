"""Exercise session denial paths against a disposable loopback reference app."""

import json
import os
import socket
import ssl
import time
from urllib.error import HTTPError
from urllib.request import Request, urlopen

ORIGIN = os.environ.get("MIRA_TEST_AUTH_ORIGIN", "http://127.0.0.1:3000")
HTTPS = ORIGIN.startswith("https://")
COOKIE = "__Host-mira_session" if HTTPS else "mira_reference_session"
TLS = ssl.create_default_context(cafile=os.environ.get("MIRA_TEST_TLS_CA")) if HTTPS else None


def request(method, path, *, payload=None, cookie=None, origin=ORIGIN, headers=None):
    headers = dict(headers or {})
    if origin is not None:
        headers["Origin"] = origin
    if cookie is not None:
        headers["Cookie"] = cookie
    data = None
    if payload is not None:
        headers["Content-Type"] = "application/json"
        data = json.dumps(payload).encode()
    req = Request(ORIGIN + path, data=data, headers=headers, method=method)
    try:
        response = urlopen(req, timeout=5, context=TLS)
    except HTTPError as error:
        response = error
    with response:
        return response.status, response.headers, response.read()


def session_cookie(headers, max_age):
    raw = headers["Set-Cookie"]
    pair, *flags = raw.split("; ")
    assert pair.startswith(f"{COOKIE}=")
    assert set(flags) == {"HttpOnly", "SameSite=Strict", "Path=/", f"Max-Age={max_age}"} | (
        {"Secure"} if HTTPS else set()
    )
    assert headers["Cache-Control"] == "no-store"
    return pair


def password_request(path, *, payload, **kwargs):
    for attempt in range(3):
        response = request("POST", path, payload=payload, **kwargs)
        if response[0] != 429 or attempt == 2:
            return response
        time.sleep(int(response[1].get("Retry-After", "1")) + 0.1)


def password_attempt(username, password):
    return password_request("/login", payload={"username": username, "password": password})


def login(username, password, *, pending=False):
    status, headers, _ = password_attempt(username, password)
    assert status == (202 if pending else 204), status
    return session_cookie(headers, 300 if pending else 1800)


def upload_after_revoke(cookie, revoke, *, method="POST", path="/items", payload=None):
    payload = payload or {"title": "Must not commit"}
    payload = json.dumps(payload).encode()
    headers = (
        f"{method} {path} HTTP/1.1\r\n"
        "Host: 127.0.0.1:3000\r\n"
        f"Origin: {ORIGIN}\r\nCookie: {cookie}\r\n"
        "Content-Type: application/json\r\n"
        f"Content-Length: {len(payload)}\r\n"
        "Expect: 100-continue\r\nConnection: close\r\n\r\n"
    )
    with socket.create_connection(("127.0.0.1", 3000), timeout=5) as conn, conn.makefile("rb") as wire:
        conn.sendall(headers.encode())
        assert wire.readline().split()[1] == b"100"
        assert wire.readline() == b"\r\n"
        revoke()
        conn.sendall(payload)
        return int(wire.readline().split()[1])


def verify():
    alice_password = os.environ["MIRA_TEST_ALICE_PASSWORD"]
    bob_password = os.environ["MIRA_TEST_BOB_PASSWORD"]
    assert request("GET", "/healthz")[0] == 200
    assert request("GET", "/readyz")[0] == 200
    for method in ("GET", "PUT", "DELETE"):
        assert request(method, "/items/unknown")[0] == 401
    assert request("POST", "/items", payload={"title": "No session"})[0] == 401
    assert request("GET", "/items/unknown", cookie=f"{COOKIE}=invalid")[0] == 401
    # This public input matches the fallback hash and must still be denied.
    wrong = "mira-public-fallback-reference"
    assert wrong != alice_password
    for username in ("alice", "nonexistent-fixture-user"):
        status, headers, body = password_attempt(username, wrong)
        assert (status, body) == (401, b"authentication required")
        assert headers.get("Set-Cookie") is None
        assert headers["Cache-Control"] == "no-store"

    alice = login("alice", alice_password)
    bob = login("bob", bob_password)
    path = None
    try:
        assert request("POST", "/items", cookie=alice, payload={"title": " "})[0] == 422
        assert request("POST", "/items", cookie=alice, payload={"title": "x" * 1024})[0] == 413
        status, _, body = request("POST", "/items", cookie=alice, payload={"title": "Original"})
        assert status == 201, status
        path = "/items/" + json.loads(body)["id"]

        assert request("GET", path, cookie=bob)[0] == 404
        assert request("PUT", path, cookie=bob, payload={"title": "Other owner"})[0] == 404
        assert request("DELETE", path, cookie=bob)[0] == 404
        assert request("DELETE", path, cookie=alice, origin=None)[0] == 403
        assert request("DELETE", path, cookie=alice, origin="http://example.test")[0] == 403
        assert json.loads(request("GET", path, cookie=alice)[2])["title"] == "Original"

        old_alice = alice
        alice = login("alice", alice_password)
        assert alice != old_alice
        assert request("GET", path, cookie=old_alice)[0] == 401
        assert request("POST", "/logout", cookie=old_alice)[0] == 204
        status, _, body = request("PUT", path, cookie=alice, payload={"title": "Updated"})
        assert status == 200 and json.loads(body)["title"] == "Updated"
        assert request("DELETE", path, cookie=alice)[0] == 204
        assert request("GET", path, cookie=alice)[0] == 404
        path = None

        status, headers, _ = request("POST", "/logout", cookie=alice)
        assert status == 204
        assert session_cookie(headers, 0) == f"{COOKIE}="
        assert request("GET", "/items/unknown", cookie=alice)[0] == 401
        print("Session and owner-authorization denial paths passed.")
    finally:
        if path is not None:
            request("DELETE", path, cookie=alice)
        request("POST", "/logout", cookie=alice)
        request("POST", "/logout", cookie=bob)


if __name__ == "__main__":
    verify()
