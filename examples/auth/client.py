"""Local walkthroughs for the cookbook. No external hosts or persistent cookies."""

import argparse
from contextlib import closing
from http.client import HTTPConnection
import json
import os
from pathlib import Path
import secrets
import time


class Client:
    def __init__(self):
        self.cookie = None
        self.credentials = {
            "username": "reader_" + secrets.token_hex(6),
            "password": secrets.token_hex(20),
        }

    def call(
        self, method, path, data=None, *, expect=200, bearer=None, anonymous=False
    ):
        headers = {"Origin": "http://127.0.0.1:3000"}
        if bearer:
            headers["Authorization"] = "Bearer " + bearer
        elif self.cookie and not anonymous:
            headers["Cookie"] = self.cookie
        body = None
        if data is not None:
            headers["Content-Type"] = "application/json"
            body = json.dumps(data).encode()
        with closing(HTTPConnection("127.0.0.1", 3000, timeout=8)) as conn:
            conn.request(method, path, body=body, headers=headers)
            response = conn.getresponse()
            content = response.read()
            print(method, path, response.status)
            if response.status != expect:
                raise SystemExit(
                    f"Expected {expect}. Check the recipe, credentials and rate limits."
                )
            if cookie := response.getheader("Set-Cookie"):
                self.cookie = cookie.split(";", 1)[0]
            if response.headers.get_content_type() == "application/json":
                return json.loads(content)
            return content.decode()

    def start(self):
        self.call("POST", "/register", self.credentials, expect=201)
        self.call("POST", "/login", self.credentials, expect=204)


def notebooks(owner):
    guest = Client()
    time.sleep(1.1)
    guest.start()
    note = owner.call("POST", "/notebooks", {"title": "Field notes"}, expect=201)
    path = "/notebooks/" + note["id"]
    for role in ("viewer", "editor", "remove"):
        print("Role change", role)
        owner.call(
            "POST",
            path + "/members",
            {"username": guest.credentials["username"], "role": role},
            expect=204,
        )
        guest.call("GET", path, expect=404 if role == "remove" else 200)
        guest.call(
            "PATCH", path, {"title": "Updated"}, expect=204 if role == "editor" else 404
        )


def tokens(user):
    pair = user.call("POST", "/tokens")
    print(user.call("GET", "/me", bearer=pair["access_token"]))
    old = {"refresh_token": pair["refresh_token"]}
    fresh = user.call("POST", "/refresh", old, anonymous=True)
    user.call("GET", "/me", bearer=fresh["access_token"])
    print("Replaying the spent token revokes this family")
    user.call("POST", "/refresh", old, expect=401, anonymous=True)
    user.call("GET", "/me", bearer=fresh["access_token"], expect=401)


def recovery(user):
    folder = Path(os.environ["MIRA_OUTBOX"])
    name = user.credentials["username"]

    def token(kind):
        return (folder / f"{name}.{kind}.txt").read_text().splitlines()[-1]

    user.call("GET", "/verified", expect=403)
    user.call("POST", "/email/send", expect=202)
    user.call("POST", "/email/verify", {"token": token("verify")}, expect=204)
    user.call("GET", "/verified")
    user.call(
        "POST",
        "/password/forgot",
        {"email": name + "@example.test"},
        expect=202,
        anonymous=True,
    )
    user.credentials["password"] = secrets.token_hex(20)
    user.call(
        "POST",
        "/password/reset",
        {"token": token("reset"), "password": user.credentials["password"]},
        expect=204,
        anonymous=True,
    )
    user.call("GET", "/verified", expect=401)
    time.sleep(1.1)
    user.call("POST", "/login", user.credentials, expect=204)
    user.call("GET", "/verified")


def mfa(user):
    user.call("GET", "/vault", expect=403)
    time.sleep(1.1)
    setup = user.call(
        "POST", "/totp/enroll", {"password": user.credentials["password"]}, expect=201
    )
    # The disposable demo uses the same offline authenticator as the HTTP tests.
    # It never prints the setup secret or recovery codes.
    import sys

    sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "reference-app/tests"))
    from totp_http import codes

    step = int(time.time()) // 30
    user.call(
        "POST",
        "/totp/enroll/confirm",
        {"enrollment_id": setup["enrollment_id"], "code": codes(setup, step)[0]},
    )
    time.sleep(1.1)
    user.call("POST", "/login", user.credentials, expect=202)
    user.call("GET", "/vault", expect=401)
    print("Waiting for the next authenticator interval")
    time.sleep(max(0, (step + 1) * 30 - time.time() + 0.1))
    user.call("POST", "/login/totp", {"code": codes(setup)[0]}, expect=204)
    print(user.call("GET", "/vault"))


def keys(user):
    for scope in ("read", "read_write"):
        key = user.call("POST", "/keys", {"scope": scope}, expect=201)
        user.call("GET", "/counter", bearer=key["key"])
        user.call(
            "POST",
            "/counter",
            bearer=key["key"],
            expect=403 if scope == "read" else 200,
        )
        path = "/keys/" + key["id"]
        rotated = user.call("POST", path + "/rotate")
        user.call("GET", "/counter", bearer=key["key"], expect=401)
        user.call("GET", "/counter", bearer=rotated["key"])
        user.call("DELETE", path, expect=204)
        user.call("GET", "/counter", bearer=rotated["key"], expect=401)


if __name__ == "__main__":
    recipes = {
        "rbac": notebooks,
        "jwt": tokens,
        "account-recovery": recovery,
        "mfa": mfa,
        "api-keys": keys,
    }
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("recipe", choices=recipes)
    recipe = parser.parse_args().recipe
    client = Client()
    client.start()
    recipes[recipe](client)
