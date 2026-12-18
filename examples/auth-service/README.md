# Session authentication as a microservice

From the repository root, create your private settings file once.

```sh
python3 examples/run.py auth-service init
```

Edit **`examples/auth-service/.env`** ([template](.env.example)). Follow [database setup](../README.md#database-setup) for `mira_auth`. Enter the migration user's name and password in the file before running this command.

```sh
python3 examples/run.py auth-service migrate
```

Provision the runtime record in database setup step 3. Paste the matching service password into `MIRA_DB_PASSWORD` in the same file. Start the server.

```sh
python3 examples/run.py auth-service serve
```

## Register, sign in and revoke the cookie

Run this sequence in a Bash terminal. It generates an example username and password and removes the private cookie jar on exit. The exact Origin header is required on writes.

```bash
(
  set -eu
  base=http://127.0.0.1:3000
  jar=$(mktemp)
  trap 'rm -f "$jar"' EXIT
  user=reader_$(openssl rand -hex 4)
  password=$(openssl rand -hex 20)
  credentials() {
    printf '{"username":"%s","password":"%s"}' "$user" "$password"
  }
  for action in register login; do
    credentials | curl -sS -o /dev/null -w "$action %{http_code}\n" \
      -H "Origin: $base" -H 'Content-Type: application/json' \
      -c "$jar" --data-binary @- "$base/$action"
  done
  curl -sS -b "$jar" "$base/me"
  echo
  curl -sS -o /dev/null -w 'logout %{http_code}\n' -X POST -H "Origin: $base" -b "$jar" "$base/logout"
  curl -sS -o /dev/null -w 'old cookie %{http_code}\n' -b "$jar" "$base/me"
)
```

Expect 201, 204, a JSON object containing only your username, 204 and finally 401. The final request deliberately replays the original cookie to show server-side revocation.

## Follow a request

1. [main.rs](src/main.rs) merges `GET /me` with the account router and applies the same authority and Origin policy to both.
2. [Registration](../support/src/lib.rs) accepts 1–64 lowercase ASCII letters, digits, underscores or hyphens and a password of 12–256 UTF-8 bytes. The database generates an Argon2 hash and enforces unique usernames. Duplicate registration returns 409, which reveals username availability.
3. [Session routes](../reference-app/src/sessions.rs) implement `POST /login` and `POST /logout`. The opaque HttpOnly, SameSite=Strict cookie lasts 30 minutes. Only its digest is stored. A new login replaces the prior session. Wrong passwords and unknown users return the same 401. Loopback allows one login attempt per second. A throttled request returns 429.
4. The `User` extractor resolves the session before the profile query. The client cannot choose the account ID.

Run `cargo test --locked -p mira-example-support --features surrealdb` for the shared route tests and [the live suite](../README.md#reproduce-the-live-tests) for registration, expiry and revocation. Try adding a private preferences endpoint that always takes the owner from the extractor.
