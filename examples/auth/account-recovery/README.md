# Verify a mailbox and reset a password

From the repository root, create your private settings file once.

```sh
python3 examples/run.py account-recovery init
```

Edit **`examples/auth/account-recovery/.env`** ([template](.env.example)). Follow [database setup](../../README.md#database-setup) for `mira_recovery`. Enter the migration user's name and password in the file before running this command.

```sh
python3 examples/run.py account-recovery migrate
```

Provision the runtime record in database setup step 3. Paste the matching service password into `MIRA_DB_PASSWORD` in the same file. The launcher creates a private temporary directory for `MIRA_OUTBOX`. If it disappears, replace the path with the absolute output of `mktemp -d`. Messages go to synthetic addresses under `example.test`. Start the server.

```sh
python3 examples/run.py account-recovery serve
```

Run `python3 examples/run.py account-recovery client` in the client terminal. The client reads the two synthetic messages from disk. The last line of each contains a secret. Never expose this directory over HTTP or share it between users.

1. Sign in and try `GET /verified`. Expect 403. Send `POST /email/send` with the cookie. Read `<username>.verify.txt` and submit its token as `{"token":"…"}` to `POST /email/verify` with the same account's cookie. The token expires after 15 minutes. The verified endpoint now returns 200.
2. Send `POST /password/forgot` with `{"email":"reader@example.test"}`. A validly formatted address receives 202 whether or not the account exists. Only verified accounts get a reset message. Delivery is synchronous, so timing can differ.
3. Submit `{"token":"…","password":"…"}` to `POST /password/reset` using `<username>.reset.txt` within ten minutes. Success returns 204. The old session now gets 401. Sign in again with the replacement password.

[Delivery](main.rs) replaces previous proofs of the same kind. Only digests are stored in [SurrealDB](schema.surql). The [reset transaction](reset.surql) consumes the proof, changes the Argon2 hash and expires the session together. Login and reset write the same session record to prevent a late old-password login. A delivery failure requires a new request. Keep the outbox private until you dispose of its contents. For a real deployment, use a trusted delivery service and review [password recovery guidance](https://cheatsheetseries.owasp.org/cheatsheets/Forgot_Password_Cheat_Sheet.html).

After the [test build](../README.md#try-a-recipe-with-disposable-data), run `uv run --project python --locked --no-dev python3 -B -m python.mira_tools.integration.examples.live_auth "$SURREAL" target/debug account-recovery`. This covers another user's token, unknown and unverified mailboxes, expiry, replay, old passwords and a concurrent login.
