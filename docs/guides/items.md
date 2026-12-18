# Work with items

Suppose two people keep private reading lists. Alice adds a book, corrects its title and removes it. Bob should be unable to read or change Alice's entry even if he knows its ID.

Use a disposable **reference app** database. The approved server is a private Linux ARM64 build. If you don't have it, [test public routes](first-route.md) or [try the worker exercises](jobs.md) locally.

## Prepare the reference app

1. Follow [database setup](../../README.md#surrealdb-reference-profile) from the Mira checkout. Use the `mira_reference` namespace and database, apply all migrations, and provision the runtime account. Keep the migration owner's credentials out of the server process.
2. [Create a synthetic user](../../README.md#reference-app-sign-in) named `alice` with a disposable password and no enrolled factor. Start the app with `cargo run --locked -p mira-reference-app --features surrealdb`.
3. Check `curl -i http://127.0.0.1:3000/readyz`. Continue when it returns **200 ready**. Use trusted local loopback for this exercise.

## Create, edit and delete a record

Run the block below in a second terminal with Python 3. The password prompt keeps it out of shell history. The client keeps cookies in memory, sends the exact origin on writes and disables environment proxies for these local requests.

```sh
python3 - <<'PY'
from getpass import getpass
from http.cookiejar import CookieJar
import json
from urllib.error import HTTPError
from urllib.request import HTTPCookieProcessor, ProxyHandler, Request, build_opener

base = "http://127.0.0.1:3000"
client = build_opener(ProxyHandler({}), HTTPCookieProcessor(CookieJar()))

def call(method, path, expected, data=None):
    headers = {"Origin": base}
    body = None
    if data is not None:
        headers["Content-Type"] = "application/json"
        body = json.dumps(data).encode()
    request = Request(base + path, body, headers, method=method)
    try:
        response = client.open(request, timeout=5)
    except HTTPError as error:
        response = error
    with response:
        print(method, path, response.status)
        if response.status != expected:
            raise RuntimeError(f"Expected {expected}, got {response.status}")
        if expected in (200, 201):
            return json.load(response)

call("GET", "/items/unknown", 401)
call("POST", "/login", 204, {"username": "alice", "password": getpass()})
try:
    call("POST", "/items", 422, {"title": "  "})
    item = call("POST", "/items", 201, {"title": "  A short history  "})
    path = "/items/" + item["id"]
    print(call("GET", path, 200)["title"])
    print(call("PUT", path, 200, {"title": "A short history of time"})["title"])
    call("DELETE", path, 204)
    call("GET", path, 404)
finally:
    call("POST", "/logout", 204)
call("GET", "/items/unknown", 401)
PY
```

The first title prints without surrounding spaces. The second comes back from the update. After deletion Alice gets 404. After logout the same client gets 401 even for a nonexistent item. If the script stops during a write, inspect the disposable database before retrying. A timeout can arrive after the database has already committed.

## Prove that Bob cannot edit Alice's item

Provision `bob` in the same database. Supply both fixture passwords via `MIRA_TEST_ALICE_PASSWORD` and `MIRA_TEST_BOB_PASSWORD` to the test process. From the checkout run the [two-user exercise](../../python/mira_tools/integration/reference/session_http.py).

```sh
uv run --project python --locked --no-dev python3 -B -m python.mira_tools.integration.reference.session_http
```

Bob gets 404 on read, update and delete while Alice's item still exists. In [items.rs](../../examples/reference-app/src/items.rs), `Principal(owner)` supplies the identity. The database checks ownership in the update itself. When adding a field, keep that condition and leave the owner out of the editable JSON.

## Use the admin

Switch to the [TOTP build](../../README.md#enroll-an-authenticator-app) with all migrations through 0010 and a stable enrollment key. Have the database operator [grant Alice admin membership](../../README.md#verify-administrator-access). Use the same browser session for the requests and the admin page. A cookie in the Python script above stays in Python.

| Step | Expected result |
| --- | --- |
| Sign in with a password before enrollment | 204. The session can enroll. Opening `/admin` returns 401. |
| [Enroll and confirm](../../README.md#enroll-an-authenticator-app) | Save the eight recovery codes immediately. The old cookie stops working. |
| Sign in again | 202. The new cookie is pending for up to five minutes. |
| [Submit a newer code](../../README.md#sign-in-with-an-authenticator-app) | 204. Keep the rotated cookie. A previously accepted time step cannot be reused. |
| Open `/admin` and select **Items** | 200. Create an item and search by title. Only your own records appear. |

If a write returns **403**, check the exact origin including port. For **429**, wait for the response's `Retry-After` interval. A **503** during HTTPS sign-in can mean the shared login budget is unavailable. Check migration 0009 and database connectivity.
