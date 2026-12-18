# JWT access and refresh rotation

From the repository root, create your private settings file once.

```sh
python3 examples/run.py jwt init
```

Edit **`examples/auth/jwt/.env`** ([template](.env.example)). Follow [database setup](../../README.md#database-setup) for `mira_jwt`. Enter the migration user's name and password in the file before running this command.

```sh
python3 examples/run.py jwt migrate
```

Provision the runtime record in database setup step 3. Paste the matching service password into `MIRA_DB_PASSWORD` in the same file. Keep the generated `MIRA_JWT_KEY` private and stable across restarts. Start the server.

```sh
python3 examples/run.py jwt serve
```

Run `python3 examples/run.py jwt client` in another terminal. The client obtains a token pair, rotates the refresh token and deliberately replays the old one.

| Request | Credential | Result |
| --- | --- | --- |
| `POST /tokens` | Session cookie | Access JWT, opaque refresh token, family ID and maximum access lifetime in seconds |
| `GET /me` | `Authorization: Bearer <access_token>` | Username as a JSON string |
| `POST /refresh` | JSON field `refresh_token` | Replaces the refresh token and issues an access token |
| `DELETE /tokens/{family}` | Owner's session cookie | Revokes this family and returns 204 |

The [token module](token.rs) uses AWS-LC HMAC-SHA256 with a fixed header, type, issuer, audience and five-minute validity window. The [resource handler](main.rs) checks the family and subject in the database on every read. This makes revocation visible before JWT expiry. A family lasts one hour at most, so `expires_in` is an upper bound. Logout clears the cookie only.

The [rotation statement](rotate.surql) stores digests and remembers up to 32 spent tokens. Replaying a known spent token or exceeding the rotation limit revokes the family. An unrelated guess fails without revocation. Concurrent refreshes may produce a 409 write conflict or a 401 replay denial. Serialize refreshes in the client. After an ambiguous outcome, revoke the family and start again.

This deliberately narrow profile accepts only its own token format. It does not implement an OAuth authorization server, third-party verification or key discovery. See [JWT best practices](https://www.rfc-editor.org/rfc/rfc8725.html) and [refresh token protection](https://www.rfc-editor.org/rfc/rfc9700.html#section-4.14).

After the [test build](../README.md#try-a-recipe-with-disposable-data), run `uv run --project python --locked --no-dev python3 -B -m python.mira_tools.integration.examples.live_auth "$SURREAL" target/debug jwt`. The suite independently checks the signature, tampering, replay, owner-only revocation, expiry and concurrent refresh.
