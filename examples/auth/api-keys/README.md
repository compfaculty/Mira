# Scoped API keys

From the repository root, create your private settings file once.

```sh
python3 examples/run.py api-keys init
```

Edit **`examples/auth/api-keys/.env`** ([template](.env.example)). Follow [database setup](../../README.md#database-setup) for `mira_api_keys`. Enter the migration user's name and password in the file before running this command.

```sh
python3 examples/run.py api-keys migrate
```

Provision the runtime record in database setup step 3. Paste the matching service password into `MIRA_DB_PASSWORD` in the same file. Start the server.

```sh
python3 examples/run.py api-keys serve
```

Run `python3 examples/run.py api-keys client` in another terminal. The client creates both kinds of key and verifies what happens after rotation and deletion.

| Session-authenticated request | Behavior |
| --- | --- |
| `POST /keys` with `{"scope":"read"}` or `{"scope":"read_write"}` | Returns 201 with an ID and the plaintext key once |
| `GET /keys` | Returns up to 50 metadata records. Continue with `?after=<last key_id>` |
| `POST /keys/{id}/rotate` | Replaces the secret immediately and preserves the counter and scope |
| `DELETE /keys/{id}` | Revokes the key and deletes this demonstration counter |

Pass the key as `Authorization: Bearer <key>`. A cookie alone cannot open `GET /counter` or `POST /counter`. Both scopes can read. Only `read_write` can increment. A read-only write returns 403 and leaves the counter unchanged. An expired or revoked key returns 401.

The [handlers](main.rs) check ownership independently for every management action. The [schema](schema.surql) indexes a SHA-256 digest of a high-entropy secret. Keys expire 24 hours after issuance or rotation. An expired key cannot rotate. Cookie logout does not revoke machine credentials. Avoid putting secrets in URLs or logs.

After the [test build](../README.md#try-a-recipe-with-disposable-data), run `uv run --project python --locked --no-dev python3 -B -m python.mira_tools.integration.examples.live_auth "$SURREAL" target/debug api-keys`. It checks scope, pagination, owner isolation, rotation, deletion and expiry.
