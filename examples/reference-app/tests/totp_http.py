"""Exercise enrollment and two-factor sign-in in a disposable reference app."""

import base64
from concurrent.futures import ThreadPoolExecutor
import hashlib
import hmac
import json
import os
import time
from xml.etree import ElementTree

from session_http import login, request, session_cookie


START = "/totp/enroll"
CONFIRM = "/totp/enroll/confirm"
VERIFY = "/login/totp"


def start(cookie, password):
    for attempt in range(3):
        result = request("POST", START, payload={"password": password}, cookie=cookie)
        if result[0] != 429 or attempt == 2:
            return result
        time.sleep(1.1)


def setup(cookie, password):
    status, headers, body = start(cookie, password)
    assert status == 201, status
    assert headers["Cache-Control"] == "no-store"
    assert headers["Content-Type"] == "application/json"
    data = json.loads(body)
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


def confirm(cookie, data, code, **kwargs):
    return request(
        "POST", CONFIRM, cookie=cookie,
        payload={"enrollment_id": data["enrollment_id"], "code": code}, **kwargs,
    )[0]


def verify_code(cookie, code, **kwargs):
    return request("POST", VERIFY, cookie=cookie, payload={"code": code}, **kwargs)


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
        futures = [workers.submit(confirm, alice, alice_setup, valid) for _ in range(2)]
        results = sorted(result.result() for result in futures)
    assert results in ([204, 401], [204, 409], [204, 503]), results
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
    recovery = setup(bob, bob_password)
    valid, _ = codes(recovery)
    assert confirm(bob, recovery, valid) == 204
    print("TOTP enrollment, pending-session denial, cookie rotation, and replay checks passed")


if __name__ == "__main__":
    verify()
