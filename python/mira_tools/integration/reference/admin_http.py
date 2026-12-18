"""Verify the default admin boundary in a disposable TOTP reference app."""

import os
import time
from http.client import HTTPConnection

from python.mira_tools.integration.reference.session_http import HTTPS, ORIGIN, login, request, session_cookie
from python.mira_tools.integration.reference.totp_http import codes, confirm_response, recover, recovery_codes, reset, setup, verify_code


def check_admin(cookie, expected):
    for method in ("GET", "HEAD"):
        status, headers, body = request(method, "/admin", cookie=cookie)
        assert status == expected, (method, status)
        assert headers["Cache-Control"] == "no-store"
        if method == "HEAD":
            assert body == b""
        if expected == 200:
            assert headers["Content-Type"] == "text/html; charset=utf-8"
            assert headers["Content-Security-Policy"] == (
                "default-src 'none'; style-src 'self'; form-action 'self'; "
                "base-uri 'none'; frame-ancestors 'none'"
            )
            assert headers["X-Content-Type-Options"] == "nosniff"
            assert headers["Referrer-Policy"] == "no-referrer"
            if method == "GET":
                assert b'href="/admin/items"' in body


def enroll(cookie, password):
    factor = setup(cookie, password)
    step = int(time.time()) // 30
    issued = recovery_codes(confirm_response(cookie, factor, codes(factor, step)[0]))
    return factor, step, issued


def complete_totp(pending, factor, enrollment_step):
    step = max(enrollment_step + 1, int(time.time()) // 30)
    status, headers, _ = verify_code(pending, codes(factor, step)[0])
    assert status == 204, status
    return session_cookie(headers, 1800)


def check_untrusted_backend(cookie):
    port = os.environ.get("MIRA_TEST_PROXY_BACKEND_PORT")
    if port is None:
        return
    authority = ORIGIN.removeprefix("https://")
    connection = HTTPConnection("127.0.0.1", int(port), timeout=2)
    try:
        for method in ("GET", "HEAD"):
            connection.request(method, "/admin", headers={
                "Host": authority,
                "Cookie": cookie,
                "X-Forwarded-Host": authority,
                "X-Forwarded-Proto": "https",
                "X-Forwarded-For": "127.0.0.2",
                "X-Real-IP": "127.0.0.2",
                "Forwarded": f'for=127.0.0.2;proto=https;host="{authority}"',
            })
            response = connection.getresponse()
            assert response.status == 308
            assert response.getheader("Location") == ORIGIN + "/admin"
            assert response.getheader("Set-Cookie") is None
            response.read()
    finally:
        connection.close()


def verify(check_completed_session=check_untrusted_backend):
    alice_password = os.environ["MIRA_TEST_ALICE_PASSWORD"]
    bob_password = os.environ["MIRA_TEST_BOB_PASSWORD"]
    check_admin(None, 401)
    if HTTPS:
        payload = {"username": "alice", "password": alice_password}
        forwarded = {"X-Forwarded-Host": ORIGIN.removeprefix("https://"), "X-Forwarded-Proto": "https"}
        assert request(
            "POST", "/login", payload=payload, headers={**forwarded, "Host": "wrong.test"},
        )[0] == 400
        assert request(
            "POST", "/login", payload=payload, headers=forwarded, origin=ORIGIN.replace("https:", "http:"),
        )[0] == 403

    alice = login("alice", alice_password)
    check_admin(alice, 401)
    assert request("GET", "/items/unknown", cookie=alice)[0] == 404
    factor, enrollment_step, issued = enroll(alice, alice_password)
    check_admin(alice, 401)

    pending = login("alice", alice_password, pending=True)
    check_admin(pending, 401)
    alice = complete_totp(pending, factor, enrollment_step)
    check_admin(alice, 200)
    check_completed_session(alice)
    check_admin(pending, 401)

    pending = login("alice", alice_password, pending=True)
    check_admin(pending, 401)
    status, headers, _ = recover(pending, issued[0])
    assert status == 204, status
    alice = session_cookie(headers, 1800)
    check_admin(alice, 200)

    bob = login("bob", bob_password)
    factor, enrollment_step, _ = enroll(bob, bob_password)
    pending = login("bob", bob_password, pending=True)
    bob = complete_totp(pending, factor, enrollment_step)
    assert request("GET", "/items/unknown", cookie=bob)[0] == 404
    check_admin(bob, 401)
    status, headers, _ = request("POST", "/logout", cookie=bob)
    assert status == 204
    session_cookie(headers, 0)

    status, headers, _ = reset(alice, alice_password, "recovery_code", issued[1])
    assert status == 204
    session_cookie(headers, 0)
    check_admin(alice, 401)
    check_admin(login("alice", alice_password), 401)
    print("Admin policy denied password-only, pending, non-admin, and revoked sessions")


if __name__ == "__main__":
    verify()
