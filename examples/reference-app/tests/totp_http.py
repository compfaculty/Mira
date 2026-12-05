"""Exercise enrollment with synthetic users in a disposable reference app."""

import base64
from concurrent.futures import ThreadPoolExecutor
import hashlib
import hmac
import json
import os
import time
from xml.etree import ElementTree

from session_http import login, request


START = "/totp/enroll"
CONFIRM = "/totp/enroll/confirm"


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


def codes(data):
    key = base64.b32decode(data["setup_key"])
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

    valid, _ = codes(alice_setup)
    with ThreadPoolExecutor(max_workers=2) as workers:
        futures = [workers.submit(confirm, alice, alice_setup, valid) for _ in range(2)]
        results = sorted(result.result() for result in futures)
    assert results in ([204, 409], [204, 503]), results
    assert confirm(alice, alice_setup, valid) == 409
    assert start(alice, alice_password)[0] == 409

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
    print("TOTP enrollment, valid confirmation, attempt limit, and denial paths passed")


if __name__ == "__main__":
    verify()
