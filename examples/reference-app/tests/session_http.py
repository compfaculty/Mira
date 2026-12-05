"""Exercise session denial paths against a disposable loopback reference app."""

import json
import os
import time
from urllib.error import HTTPError
from urllib.request import Request, urlopen

ORIGIN = "http://127.0.0.1:3000"
COOKIE = "mira_reference_session"


def request(method, path, *, payload=None, cookie=None, origin=ORIGIN):
    headers = {}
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
        response = urlopen(req, timeout=5)
    except HTTPError as error:
        response = error
    with response:
        return response.status, response.headers, response.read()


def session_cookie(headers, max_age):
    raw = headers["Set-Cookie"]
    assert all(
        flag in raw for flag in ("HttpOnly", "SameSite=Strict", "Path=/", f"Max-Age={max_age}")
    )
    assert headers["Cache-Control"] == "no-store"
    return raw.split(";", 1)[0]


def login(username, password, *, pending=False):
    for attempt in range(3):
        status, headers, _ = request(
            "POST", "/login", payload={"username": username, "password": password}
        )
        if status == 429 and attempt < 2:
            time.sleep(1.1)
            continue
        assert status == (202 if pending else 204), status
        return session_cookie(headers, 300 if pending else 1800)


def verify():
    alice_password = os.environ["MIRA_TEST_ALICE_PASSWORD"]
    bob_password = os.environ["MIRA_TEST_BOB_PASSWORD"]
    assert request("GET", "/healthz")[0] == 200
    assert request("GET", "/readyz")[0] == 200
    for method in ("GET", "PUT", "DELETE"):
        assert request(method, "/items/unknown")[0] == 401
    assert request("POST", "/items", payload={"title": "No session"})[0] == 401
    assert request("GET", "/items/unknown", cookie=f"{COOKIE}=invalid")[0] == 401
    wrong = "incorrect fixture password"
    assert wrong != alice_password
    assert request("POST", "/login", payload={"username": "alice", "password": wrong})[0] == 401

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
        assert status == 204 and "Max-Age=0" in headers["Set-Cookie"]
        assert request("GET", "/items/unknown", cookie=alice)[0] == 401
        print("Session and owner-authorization denial paths passed.")
    finally:
        if path is not None:
            request("DELETE", path, cookie=alice)
        request("POST", "/logout", cookie=alice)
        request("POST", "/logout", cookie=bob)


if __name__ == "__main__":
    verify()
