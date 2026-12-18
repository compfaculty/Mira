# A vault protected by an authenticator

From the repository root, create your private settings file once.

```sh
python3 examples/run.py mfa init
```

Edit **`examples/auth/mfa/.env`** ([template](.env.example)). Follow [database setup](../../README.md#database-setup) for `mira_mfa`. Enter the migration user's name and password in the file before running this command.

```sh
python3 examples/run.py mfa migrate
```

Provision the runtime record in database setup step 3. Paste the matching service password into `MIRA_DB_PASSWORD` in the same file. Keep the generated `MIRA_REFERENCE_TOTP_KEY` across restarts to decrypt enrolled authenticator secrets. Start the server.

```sh
python3 examples/run.py mfa serve
```

Run `python3 examples/run.py mfa client` in another terminal. The automatic walkthrough uses a local test authenticator and waits up to 30 seconds for a fresh time step. It prints `vault unlocked` after successful verification.

| Session | GET /me | GET /vault |
| --- | --- | --- |
| Missing or revoked | 401 | 401 |
| Password only, before enrollment | 200 | 403 |
| Pending second factor | 401 | 401 |
| Completed second factor | 200 | 200 |

To use a real authenticator with a disposable account, follow the [shared enrollment instructions](../../../README.md#enroll-an-authenticator-app). Send the current password to `POST /totp/enroll`, then the enrollment ID and six-digit code to `POST /totp/enroll/confirm`. Store the eight recovery codes securely when returned. Sign in again. A 202 response issues a pending cookie. Submit a fresh code to `POST /login/totp` or a single-use recovery code to `POST /login/recovery`. Save the replacement cookie. [Factor reset](../../../README.md#reset-an-authenticator-factor) requires fresh proof.

The [vault handler](main.rs) checks the presented cookie against a completed session. The [shared TOTP implementation](../../reference-app/src/totp.rs) handles setup, replay prevention, recovery and factor reset. Enrollment is a prerequisite for the vault, not an administrator role.

After the [test build](../README.md#try-a-recipe-with-disposable-data), run `uv run --project python --locked --no-dev python3 -B -m python.mira_tools.integration.examples.live_auth "$SURREAL" target/debug mfa`. It checks pre-enrollment denial, pending and replaced sessions, successful codes and recovery-code replay.
