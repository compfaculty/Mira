"""Verify the default admin boundary in a disposable TOTP reference app."""

import os
import time

from session_http import HTTPS, ORIGIN, login, request, session_cookie
from totp_http import codes, confirm_response, recover, recovery_codes, reset, setup, verify_code


def check_admin(cookie, expected):
    for method in ("GET", "HEAD"):
        status, headers, _ = request(method, "/admin", cookie=cookie)
        assert status == expected, (method, status)
        assert headers["Cache-Control"] == "no-store"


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


def verify():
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
    check_admin(alice, 204)
    check_admin(pending, 401)

    pending = login("alice", alice_password, pending=True)
    check_admin(pending, 401)
    status, headers, _ = recover(pending, issued[0])
    assert status == 204, status
    alice = session_cookie(headers, 1800)
    check_admin(alice, 204)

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
