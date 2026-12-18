# How to use Mira

[Run the examples with Docker Compose](examples/docker/) without installing a local Rust toolchain.

Build a small HTTP service, test it, then choose whether it needs a database or background work. You can finish the first two exercises with a local Mira checkout, Rustup, a native build toolchain and curl. The checkout pins Rust 1.100.0. The first build needs registry access unless the dependencies are already cached.

| I want to… | Start here | What I'll see |
| --- | --- | --- |
| Explore complete apps | [Runnable examples](examples/) | A task REST API, session auth service and browser bookstore |
| Try Mira without creating files in a new project | [Run the sample](#run-the-sample) | A health check on port 3000 |
| Build my own service | [Create an app](#create-an-app), then [add two routes](docs/guides/first-route.md) | A version endpoint, path parameters and tests |
| Learn authentication and authorization | [Authentication cookbook](examples/auth/) | Five runnable recipes with local walkthroughs and denial tests |
| Store private records | [Work with items](docs/guides/items.md) | Sign-in, CRUD, logout and denied requests |
| Manage records in a browser | [Use the admin](docs/guides/items.md#use-the-admin) | Password, second factor and owner checks |
| Put the app behind HTTPS | [Supply a certificate](README.md#serve-https-with-your-certificates) or [configure a proxy](README.md#serve-behind-a-reverse-proxy) | A consistent public origin |
| Decide what happens when a worker stops | [Explore retries and recovery](docs/guides/jobs.md) | Three repeatable experiments without a database |

## Run the sample

In the Mira checkout, start the reference app. Leave this terminal running.

```sh
cargo run --locked -p mira-reference-app
```

In a second terminal run these commands.

```sh
curl -i http://127.0.0.1:3000/healthz
curl -i http://127.0.0.1:3000/readyz
```

Expect **200** with the body `ok`, then **404**. The default server has no database to check. A request to `/` also returns 404. Stop the app with Ctrl+C before starting another one on the same port.

## Create an app

Run this block from the Mira root in a POSIX shell. It creates `pocket-list` beside the checkout. Choose a different name if that directory exists. The commands assume Cargo's default target directory.

```sh
MIRA_ROOT="$(pwd -P)"
cargo build --locked -p mira-cli
cd ..
"$MIRA_ROOT/target/debug/mira" new pocket-list --mira-path "$MIRA_ROOT/crates/mira"
cd pocket-list
cargo generate-lockfile
cargo run --locked
```

Try the same health check. Then open [Add your first route](docs/guides/first-route.md). The same lesson is in your new README. You'll add `GET /version` and a small calculator, then test both without running a server.

`mira new` creates a new directory in the current working directory and refuses existing destinations. Use a name of up to 64 lowercase ASCII letters, digits, or hyphens, beginning with a letter. Cargo reserves `build`, `deps`, `examples`, and `incremental`. A filesystem error after directory creation can leave a partial scaffold. Inspect that directory before retrying.

The generated app uses its package name for its SurrealDB namespace and database. Follow its README for first-admin setup.

### What belongs to my app?

- **Your code** lives in the new directory. Start in `src/main.rs`. Database handlers and migrations are copies. Updating Mira won't overwrite or patch those copies.
- **The framework** is a path dependency in `Cargo.toml`. If you move Mira, update the path to its `crates/mira` directory. Rebuild the CLI to pick up changes to the template before creating another project.
- **Your dependency versions** live in your own `Cargo.lock`. Review and commit it. For a cached setup, use `cargo generate-lockfile --offline` for initial resolution and `cargo run --locked --offline` thereafter.

### Choose a build

Run these commands in the **generated app**. For the reference app, run from the **Mira checkout** and add `-p mira-reference-app` immediately after `cargo run`. The database builds need setup first. Follow the generated README for your own namespace and credentials.

| Command | Use it for |
| --- | --- |
| `cargo run --locked` | Public routes and liveness |
| `cargo run --locked --features surrealdb -- migrate` | Apply pending migrations and exit |
| `cargo run --locked --features surrealdb` | Readiness, password sessions and owner-scoped items |
| `cargo run --locked --features totp` | The database profile plus authenticator enrollment, recovery and admin |

Cargo reads the flags before `--`. The application gets the arguments after it. The CLI currently generates apps with `mira new`. Run migrations with the app binary. The [other proposed commands](docs/06-developer-experience.md#proposed-commands) are design notes.

## When something goes wrong

| Symptom | First check |
| --- | --- |
| Address already in use | Stop your other sample server. Both apps default to `127.0.0.1:3000`. |
| The scaffold says the destination exists | Inspect the directory. Choose a fresh name to keep existing files intact. |
| A fresh app reports yanked Serde 1.0.229 | Rebuild the CLI from this checkout. In an existing generated project, review the Serde pin against the [current template](crates/mira-cli/templates/Cargo.toml.in) and update the local Mira dependency together. |
| A route vanishes with `totp` | Check which router you edited. Database startup goes through `src/database.rs`. |
| Health is green but database requests fail | Check `/readyz` and [database setup](README.md#surrealdb-reference-profile). A bad startup credential can prevent the listener from opening at all. |

For project history see the [baseline report](docs/research/baseline-report.md) and [accepted decision](docs/adr/0004-baseline-selection.md). For open limits see [current status](plans/status.md).
