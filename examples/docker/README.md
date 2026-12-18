# Run Mira with Docker Compose

Use Docker with Compose v2 or newer and Linux ARM64 container support (native or emulated). Run these commands from the repository root. The first build downloads the pinned Rust image and locked crates. Later builds reuse Docker's compilation cache. You don't need Rust or Python installed on the host.

Both image profiles include the [trust-root agreement](../../notices/CDLA-Permissive-2.0.txt) at `/demo/notices/CDLA-Permissive-2.0.txt`. Keep it with the trust data when copying artifacts. The images remain private development examples.

## Start with the REST API

```sh
./examples/demo rest-api
curl --fail http://127.0.0.1:3000/api/v1/tasks
./examples/demo down
```

No environment file or database is required. The first command runs `docker compose up --build -d --wait`. See [the REST walkthrough](../rest-api/) for writes.

## Try the bookstore

The database demos need **one local file**, the [approved patched Linux ARM64 SurrealDB executable](../../docs/adr/0004-baseline-selection.md). It is a private fixture and isn't distributed with this repository. The container checks its SHA-256 before starting it. Use an executable readable by the container's unprivileged user. Docker Desktop must have access to its directory.

1. Copy [the root template](../../.env.example) to `.env` beside `compose.yaml` if you don't already have one. Set `MIRA_SURREAL_BIN` to the absolute path of the executable. Alternatively export that variable in the terminal. Leave the per-example settings files alone.
2. Start the shop and retrieve the generated demo passwords locally.

   ```sh
   ./examples/demo bookstore
   ./examples/demo accounts
   ```

3. Open [Folio](http://127.0.0.1:3000/) using that exact address. Sign in as `reader` to shop or `bookseller` to [enroll an authenticator and manage the catalog](../bookstore/README.md#manage-the-shop). Keep the password output private.

The equivalent startup command is `EXAMPLE=bookstore docker compose -f compose.yaml -f compose.db.yaml up --build -d --wait`. Always include `--build` when switching between REST and database examples.

## Try authentication

```sh
./examples/demo jwt
./examples/demo client jwt
./examples/demo down
```

Replace `jwt` in both commands with `rbac`, `api-keys`, `mfa` or `account-recovery`. The client runs inside the container, including the local recovery mailbox and offline test authenticator. See the [cookbook](../auth/) for expected responses. For the standalone service run `./examples/demo auth-service` and follow [its curl walkthrough](../auth-service/README.md#register-sign-in-and-revoke-the-cookie).

## Lifecycle

**Data is disposable.** One demo runs at a time. Stopping, restarting or switching containers discards the database, keys, accounts and mailbox stored in memory. Run `./examples/demo down` to remove the container and network. For persistent data use the [native setup](../README.md#local-environment-files).

The launcher starts SurrealDB on container loopback, provisions the database, applies migrations and seeds Folio. Only the web service is published, on host loopback port 3000. A bounded TCP forwarder preserves the original Host and Origin headers for Mira's loopback checks. This setup is for local development with synthetic data.

If startup fails, check `docker compose logs app`, verify the binary path and digest, and make sure port 3000 is free. The host database port can remain in use.
