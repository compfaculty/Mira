# Notebook roles

From the repository root, create your private settings file once.

```sh
python3 examples/run.py rbac init
```

Edit **`examples/auth/rbac/.env`** ([template](.env.example)). Follow [database setup](../../README.md#database-setup) for `mira_rbac`. Enter the migration user's name and password in the file before running this command.

```sh
python3 examples/run.py rbac migrate
```

Provision the runtime record in database setup step 3. Paste the matching service password into `MIRA_DB_PASSWORD` in the same file. Start the server.

```sh
python3 examples/run.py rbac serve
```

In a second terminal run `python3 examples/run.py rbac client`. Follow two users as one grants, changes and removes the other's access.

| Action on one notebook | Owner | Editor | Viewer | Unassigned |
| --- | --- | --- | --- | --- |
| Read | Yes | Yes | Yes | No |
| Rename | Yes | Yes | No | No |
| Change membership | Yes | No | No | No |

1. A signed-in user calls `POST /notebooks` with `{"title":"Field notes"}`. The server assigns the owner from the session and returns 201 with the ID and title.
2. As owner, call `POST /notebooks/{id}/members` with `{"username":"guest","role":"viewer"}` for an existing account. Successful role changes return 204.
3. The guest can now `GET /notebooks/{id}`. A `PATCH` with `{"title":"Updated"}` returns 404 until the owner assigns `editor`. Sending `remove` revokes both permissions.

The [handlers](main.rs) bind the caller and notebook to the same database operation. The [schema](schema.surql) limits each role list to 100 entries. The owner is immutable. Missing sessions return 401. A denied action and a missing record both return 404. Membership applies only to that notebook.

After the [test build](../README.md#try-a-recipe-with-disposable-data), run `uv run --project python --locked --no-dev python3 -B -m python.mira_tools.integration.examples.live_auth "$SURREAL" target/debug rbac`. The test checks role escalation, an unrelated notebook, removal and unchanged data after a denied edit.
