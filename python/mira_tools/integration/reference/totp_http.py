"""Exercise enrollment, two-factor sign-in, and recovery in a disposable app."""

import base64
from concurrent.futures import ThreadPoolExecutor
import hashlib
import hmac
import json
import os
import sys
from threading import Barrier
import time
from xml.etree import ElementTree

from python.mira_tools.integration.reference.session_http import HTTPS, login, password_request, request, session_cookie


START = "/totp/enroll"
CONFIRM = "/totp/enroll/confirm"
VERIFY = "/login/totp"
RECOVER = "/login/recovery"
RESET = "/totp/reset"


def start(cookie, password):
    return password_request(START, payload={"password": password}, cookie=cookie)


def setup(cookie, password):
    status, headers, body = start(cookie, password)
    assert status == 201, status
    assert headers["Cache-Control"] == "no-store"
    assert headers["Content-Type"] == "application/json"
    data = json.loads(body)
    assert "recovery_codes" not in data
    assert len(data["enrollment_id"]) == 32
    assert len(base64.b32decode(data["setup_key"])) == 20
    svg = ElementTree.fromstring(data["qr_svg"])
    assert svg.tag == "{http://www.w3.org/2000/svg}svg"
    assert svg.find("{http://www.w3.org/2000/svg}path") is not None
    assert data["setup_key"] not in data["qr_svg"]
    return data


def codes(data, step=None):
    key = base64.b32decode(data["setup_key"])
    if step is None:
        step = int(time.time()) // 30

    def at(counter):
        digest = hmac.digest(key, counter.to_bytes(8, "big"), hashlib.sha1)
        offset = digest[-1] & 15
        number = int.from_bytes(digest[offset:offset + 4], "big") & 0x7fffffff
        return f"{number % 1_000_000:06d}"

    nearby = {at(step + delta) for delta in range(-2, 3)}
    wrong = next(code for value in range(10) if (code := f"{value:06d}") not in nearby)
    return at(step), wrong


def confirm_response(cookie, data, code, **kwargs):
    return request(
        "POST", CONFIRM, cookie=cookie,
        payload={"enrollment_id": data["enrollment_id"], "code": code}, **kwargs,
    )


def confirm(cookie, data, code, **kwargs):
    return confirm_response(cookie, data, code, **kwargs)[0]


def recovery_codes(response):
    status, headers, body = response
    assert status == 200, status
    assert headers["Cache-Control"] == "no-store"
    assert headers["Content-Type"] == "application/json"
    data = json.loads(body)
    assert data.keys() == {"recovery_codes"}
    codes = data["recovery_codes"]
    assert len(codes) == len(set(codes)) == 8
    assert all(len(code) == 32 and len(bytes.fromhex(code)) == 16 for code in codes)
    return codes


def verify_code(cookie, code, **kwargs):
    return request("POST", VERIFY, cookie=cookie, payload={"code": code}, **kwargs)


def recover(cookie, code, **kwargs):
    return request("POST", RECOVER, cookie=cookie, payload={"code": code}, **kwargs)


def reset(cookie, password, method, code, **kwargs):
    return password_request(RESET, cookie=cookie, payload={"password": password, method: code}, **kwargs)


def check_recovery(alice_password, bob_password, codes):
    first, second, *_ = codes
    assert recover(None, first)[0] == 401
    bob = login("bob", bob_password, pending=True)
    assert recover(bob, first)[0] == 422
    alice = login("alice", alice_password, pending=True)
    assert recover(alice, first, origin=None)[0] == 403
    assert recover(alice, "invalid")[0] == 422
    assert request("GET", "/items/unknown", cookie=alice)[0] == 401

    ready = Barrier(2, timeout=5)

    def redeem():
        ready.wait()
        return recover(alice, first)

    with ThreadPoolExecutor(max_workers=2) as workers:
        futures = [workers.submit(redeem) for _ in range(2)]
        results = [future.result() for future in futures]
    statuses = sorted(result[0] for result in results)
    assert statuses in ([204, 401], [204, 422], [204, 503]), statuses
    complete = session_cookie(next(headers for status, headers, _ in results if status == 204), 1800)
    assert complete != alice
    assert request("GET", "/items/unknown", cookie=alice)[0] == 401
    assert recover(complete, second)[0] == 401
    status, _, body = request("POST", "/items", cookie=complete, payload={"title": "Recovered"})
    assert status == 201, status
    assert request("DELETE", "/items/" + json.loads(body)["id"], cookie=complete)[0] == 204

    alice = login("alice", alice_password, pending=True)
    assert recover(alice, first)[0] == 422
    for _ in range(4):
        assert verify_code(alice, "invalid")[0] == 422
    assert recover(alice, second)[0] == 401
    assert reset(alice, alice_password, "recovery_code", second)[0] == 401
    alice = login("alice", alice_password, pending=True)
    status, headers, _ = recover(alice, second)
    assert status == 204, status
    return session_cookie(headers, 1800)


def check_reset(alice, alice_password, alice_setup, alice_codes, bob_password, bob_setup, bob_step):
    spent, _, reset_code, unused, *_ = alice_codes
    path = "/items/unknown"
    assert reset(None, alice_password, "recovery_code", reset_code)[0] == 401
    assert reset(alice, alice_password, "recovery_code", reset_code, origin=None)[0] == 403
    assert request(
        "POST", RESET, cookie=alice, payload={
            "password": alice_password, "recovery_code": reset_code, "totp_code": codes(alice_setup)[0],
        },
    )[0] == 400
    assert reset(alice, "wrong synthetic password", "recovery_code", reset_code)[0] == 401
    assert reset(alice, alice_password, "recovery_code", spent)[0] == 422
    assert request("GET", path, cookie=alice)[0] == 404
    status, headers, _ = reset(alice, alice_password, "recovery_code", reset_code)
    assert status == 204, status
    session_cookie(headers, 0)
    assert request("GET", path, cookie=alice)[0] == 401
    assert reset(alice, alice_password, "recovery_code", unused)[0] == 401

    alice = login("alice", alice_password)
    assert verify_code(alice, codes(alice_setup)[0])[0] == 401
    assert recover(alice, unused)[0] == 401
    replacement = setup(alice, alice_password)
    assert replacement["enrollment_id"] != alice_setup["enrollment_id"]
    old_code, _ = codes(alice_setup)
    assert confirm(alice, alice_setup, old_code) == 409
    recovery_codes(confirm_response(alice, replacement, codes(replacement)[0]))
    alice = login("alice", alice_password, pending=True)
    assert recover(alice, reset_code)[0] == 422
    assert recover(alice, unused)[0] == 422
    assert verify_code(alice, codes(alice_setup)[0])[0] == 422

    bob = login("bob", bob_password, pending=True)
    assert reset(bob, bob_password, "totp_code", codes(bob_setup, bob_step)[0])[0] == 422
    valid, _ = codes(bob_setup, max(bob_step + 1, int(time.time()) // 30))
    status, headers, _ = reset(bob, bob_password, "totp_code", valid)
    assert status == 204, status
    session_cookie(headers, 0)
    assert verify_code(bob, valid)[0] == 401
    assert request("GET", path, cookie=login("bob", bob_password))[0] == 404


def check_sign_in(password, old_cookie, other_cookie, enrolled, used_code, used_step):
    path = "/items/unknown"
    assert request("GET", path, cookie=old_cookie)[0] == 401
    pending = login("alice", password, pending=True)
    for method in ("GET", "PUT", "DELETE"):
        assert request(method, path, cookie=pending)[0] == 401
    assert request("POST", "/items", cookie=pending, payload={"title": "Denied"})[0] == 401
    assert start(pending, password)[0] == 401
    assert confirm(pending, enrolled, used_code) == 401
    assert verify_code(None, used_code)[0] == 401
    assert verify_code(other_cookie, used_code)[0] == 401
    assert verify_code(pending, used_code, origin=None)[0] == 403
    assert verify_code(pending, used_code)[0] == 422

    # Choose a strictly newer step within the accepted window without waiting
    # for the clock to move to the next interval.
    step = max(used_step + 1, int(time.time()) // 30)
    valid, wrong = codes(enrolled, step)
    assert verify_code(pending, wrong)[0] == 422
    with ThreadPoolExecutor(max_workers=2) as workers:
        results = list(workers.map(lambda _: verify_code(pending, valid), range(2)))
    assert sorted(result[0] for result in results) in ([204, 401], [204, 422], [204, 503]), [
        result[0] for result in results
    ]
    complete = session_cookie(next(headers for status, headers, _ in results if status == 204), 1800)
    assert complete != pending
    assert request("GET", path, cookie=pending)[0] == 401
    assert request("GET", path, cookie=complete)[0] == 404
    assert verify_code(complete, valid)[0] == 401

    pending = login("alice", password, pending=True)
    assert request("GET", path, cookie=complete)[0] == 401
    assert verify_code(pending, valid)[0] == 422
    for _ in range(4):
        _, wrong = codes(enrolled)
        assert verify_code(pending, wrong)[0] == 422
    assert verify_code(pending, valid)[0] == 401

    pending = login("alice", password, pending=True)
    assert verify_code(pending, "12345x")[0] == 422
    assert request("POST", "/logout", cookie=pending)[0] == 204
    assert verify_code(pending, valid)[0] == 401


def verify_password_buckets():
    """Use fresh HTTPS fixture accounts to check one shared password budget."""
    assert HTTPS
    alice_password = os.environ["MIRA_TEST_ALICE_PASSWORD"]
    bob_password = os.environ["MIRA_TEST_BOB_PASSWORD"]
    alice_credentials = {"username": "alice", "password": alice_password}
    response = request("POST", "/login", payload=alice_credentials)
    assert response[0] == 204, response[0]
    alice = session_cookie(response[1], 1800)
    response = request("POST", START, cookie=alice, payload={"password": alice_password})
    assert response[0] == 201, response[0]
    enrolled = json.loads(response[2])
    valid, _ = codes(enrolled)
    recovery = recovery_codes(confirm_response(alice, enrolled, valid))[0]

    response = request("POST", "/login", payload=alice_credentials)
    assert response[0] == 202, response[0]
    pending = session_cookie(response[1], 300)
    wrong = {"password": "wrong synthetic password", "recovery_code": recovery}
    for _ in range(2):
        response = request("POST", RESET, cookie=pending, payload=wrong)
        assert response[0] == 401, response[0]
        assert response[1].get("Set-Cookie") is None

    for path, payload in (
        (RESET, {"password": alice_password, "recovery_code": recovery}),
        ("/login", alice_credentials),
    ):
        status, headers, _ = request("POST", path, cookie=pending, payload=payload)
        assert status == 429, (path, status)
        assert headers["Retry-After"] == "12"
        assert headers["Cache-Control"] == "no-store"
        assert headers.get("Set-Cookie") is None

    # The denied reset left both the pending session and recovery code usable.
    response = recover(pending, recovery)
    assert response[0] == 204, response[0]
    alice = session_cookie(response[1], 1800)
    status, headers, _ = request("POST", START, cookie=alice, payload={"password": alice_password})
    assert status == 429, status
    assert headers["Retry-After"] == "12"
    assert headers["Cache-Control"] == "no-store"
    assert headers.get("Set-Cookie") is None
    response = request("POST", "/login", payload={"username": "bob", "password": bob_password})
    assert response[0] == 204, response[0]
    bob = session_cookie(response[1], 1800)
    response = request("POST", START, cookie=bob, payload={"password": bob_password})
    assert response[0] == 201, response[0]
    response = request(
        "POST", "/login", payload={"username": "absent-totp-fixture-user", "password": "invalid"},
    )
    assert response[0] == 401, response[0]
    print("HTTPS login, enrollment, and reset share a per-username password budget")


def verify():
    alice_password = os.environ["MIRA_TEST_ALICE_PASSWORD"]
    bob_password = os.environ["MIRA_TEST_BOB_PASSWORD"]
    alice = login("alice", alice_password)
    bob = login("bob", bob_password)
    assert start(None, alice_password)[0] == 401
    assert start(alice, "incorrect synthetic password")[0] == 401
    assert request(
        "POST", START, cookie=alice, payload={"password": alice_password}, origin="http://foreign.test",
    )[0] == 403
    alice_setup = setup(alice, alice_password)
    valid, wrong = codes(alice_setup)
    assert confirm(None, alice_setup, valid) == 401
    assert confirm(bob, alice_setup, valid) == 409
    assert confirm(alice, alice_setup, valid, origin=None) == 403
    assert confirm(alice, alice_setup, wrong) == 422

    step = int(time.time()) // 30
    valid, _ = codes(alice_setup, step)
    with ThreadPoolExecutor(max_workers=2) as workers:
        futures = [workers.submit(confirm_response, alice, alice_setup, valid) for _ in range(2)]
        responses = [future.result() for future in futures]
    results = sorted(response[0] for response in responses)
    assert results in ([200, 401], [200, 409], [200, 503]), results
    alice_codes = recovery_codes(next(response for response in responses if response[0] == 200))
    check_sign_in(alice_password, alice, bob, alice_setup, valid, step)
    assert confirm(alice, alice_setup, valid) == 401

    bob_setup = setup(bob, bob_password)
    old_bob = bob
    bob = login("bob", bob_password)
    valid, _ = codes(bob_setup)
    assert confirm(old_bob, bob_setup, valid) == 401
    assert confirm(bob, bob_setup, valid) == 409
    replacement = setup(bob, bob_password)
    assert replacement["enrollment_id"] != bob_setup["enrollment_id"]
    assert confirm(bob, bob_setup, valid) == 409
    for _ in range(5):
        _, wrong = codes(replacement)
        assert confirm(bob, replacement, wrong) == 422
    valid, _ = codes(replacement)
    assert confirm(bob, replacement, valid) == 409
    final_setup = setup(bob, bob_password)
    bob_step = int(time.time()) // 30
    valid, _ = codes(final_setup, bob_step)
    recovery_codes(confirm_response(bob, final_setup, valid))
    alice = check_recovery(alice_password, bob_password, alice_codes)
    check_reset(alice, alice_password, alice_setup, alice_codes, bob_password, final_setup, bob_step)
    print("TOTP enrollment, sign-in, recovery, replay protection, and factor reset passed")


if __name__ == "__main__":
    if sys.argv[1:] == ["--password-buckets"]:
        verify_password_buckets()
    else:
        verify()
