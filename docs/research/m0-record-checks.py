"""Synthetic database checks for M0. Use fresh, isolated containers and credentials."""

import argparse
from concurrent.futures import ThreadPoolExecutor
import json
import os
import subprocess
import time


def docker(*args, sql=None, allow_error=False):
    result = subprocess.run(
        ["docker", *args], input=sql, text=True, capture_output=True, timeout=45
    )
    if result.returncode and not allow_error:
        raise RuntimeError(result.stderr or result.stdout)
    return result


def require(condition, detail):
    if not condition:
        raise AssertionError(detail)


def verify_disposable(container, expected_version):
    result = docker("inspect", "--type", "container", container)
    [config] = json.loads(result.stdout)
    require(
        config["Config"]["Labels"].get("org.mira.m0-fixture") == expected_version
        and config["HostConfig"]["NetworkMode"] == "none"
        and all(mount["Type"] == "volume" for mount in config["Mounts"]),
        "fixture requires a labeled, network-disabled disposable container without bind mounts",
    )


def surreal_checks(container, password):
    auth = ["--endpoint", "ws://127.0.0.1:8000", "-u", "m0", "-p", password]
    scope = ["--ns", "m0", "--db", "m0"]
    define_access = """
        DEFINE ACCESS users ON DATABASE TYPE RECORD SIGNIN
            (SELECT * FROM member WHERE id = type::record($person)
             AND crypto::argon2::compare(password, $password));
    """

    def query(sql, *, error=None, db_scope=scope, login=auth):
        result = docker(
            "exec", "-i", container, "/surreal", "sql", *login, *db_scope,
            "--json", "--hide-welcome", "--log", "none",
            sql=" ".join(sql.split()) + "\n", allow_error=error is not None,
        )
        if error is not None:
            require(error.lower() in (result.stdout + result.stderr).lower(), result)
            return
        require(not result.stderr.strip(), result.stderr)
        return json.loads(result.stdout)

    query(f"""
        DEFINE NAMESPACE IF NOT EXISTS m0; DEFINE DATABASE IF NOT EXISTS m0;
        DEFINE TABLE member SCHEMAFULL;
        DEFINE FIELD password ON member TYPE string;
        CREATE member:alice SET password = crypto::argon2::generate('synthetic-a');
        CREATE member:bob SET password = crypto::argon2::generate('synthetic-b');
        {define_access}
        DEFINE TABLE records SCHEMAFULL PERMISSIONS
            FOR select, update WHERE owner = $auth.id;
        DEFINE FIELD name ON records TYPE string;
        DEFINE FIELD owner ON records TYPE record<member>
            PERMISSIONS FOR select FULL FOR create, update NONE;
        CREATE records:one SET name = 'red fox', owner = member:alice;
        CREATE records:two SET name = 'red bird', owner = member:bob;
        CREATE records:remove SET name = 'temp', owner = member:alice;
        DELETE records:remove;
    """)
    query("DEFINE FIELD revision ON records TYPE int DEFAULT 1;", error="MIGRATE EXISTING ROWS")
    query("""
        DEFINE FIELD revision ON records TYPE int DEFAULT 1
            MIGRATE EXISTING ROWS AS initial_revision USING 1;
        DEFINE ANALYZER m0_words TOKENIZERS blank FILTERS lowercase;
        DEFINE INDEX record_search ON records FIELDS name FULLTEXT ANALYZER m0_words;
        DEFINE TABLE audit SCHEMAFULL;
        DEFINE FIELD action ON audit TYPE string;
        DEFINE TABLE session SCHEMAFULL;
        CREATE session:revoked;
        DELETE session:revoked;
        DEFINE TABLE job SCHEMAFULL;
        DEFINE FIELD state ON job TYPE string;
        DEFINE FIELD attempt ON job TYPE int;
        DEFINE FIELD lease ON job TYPE datetime;
        CREATE job:record SET state = 'queued', attempt = 0, lease = time::now();
        DEFINE TABLE effect SCHEMAFULL;
        DEFINE TABLE workflow SCHEMAFULL;
        DEFINE FIELD state ON workflow TYPE string;
        CREATE workflow:record SET state = 'waiting';
    """)
    require(query("SELECT VALUE revision FROM records;") == [[1, 1]], "migration")
    require(
        query("SELECT VALUE name FROM records WHERE name @1@ 'red' ORDER BY name LIMIT 1 START 1;")
        == [["red fox"]], "full-text pagination",
    )
    require(query("SELECT * FROM session:revoked;") == [[]], "session removed")
    def record_login(person, suffix, database="m0"):
        payload = json.dumps(
            {"ns": "m0", "db": database, "ac": "users",
             "person": f"member:{person}", "password": f"synthetic-{suffix}"}
        )
        response = docker(
            "run", "--rm", "--network", f"container:{container}", "--cap-drop", "ALL",
            "--security-opt", "no-new-privileges", "-i",
            "curlimages/curl@sha256:08e466006f0860e54fc299378de998935333e0e130a15f6f98482e9f8dab3058",
            "--fail-with-body", "-sS", "-H", "Accept: application/json",
            "-H", "Content-Type: application/json", "--data-binary", "@-",
            "http://127.0.0.1:8000/signin", sql=payload,
        )
        return [*auth[:2], "--token", json.loads(response.stdout)["token"]]

    for person, suffix, expected in (("alice", "a", "red fox"), ("bob", "b", "red bird")):
        login = record_login(person, suffix)
        require(query("SELECT VALUE name FROM records;", login=login) == [[expected]], person)
        other = "two" if person == "alice" else "one"
        require(query(f"UPDATE records:{other} SET name = 'denied' RETURN AFTER;", login=login)
                == [[]], "cross-record mutation")

    query("""
        BEGIN; UPDATE records:one SET name = 'lost'; CREATE audit:rejected SET action = 42; COMMIT;
    """, error="action")
    require(query("SELECT VALUE name FROM records:one;") == [["red fox"]], "audit rollback")
    query("BEGIN; UPDATE records:one SET name = 'red fox updated'; "
          "CREATE audit:ok SET action = 'update'; COMMIT;")
    require(query("SELECT VALUE action FROM audit;") == [["update"]], "audit commit")
    print("SurrealDB migration, authorized reads, denied cross-record writes, search, session deletion, audit rollback and commit passed", flush=True)

    claim = ("UPDATE job:record SET state = 'running', attempt += 1, "
             "lease = time::now() + 1h WHERE state = 'queued' RETURN VALUE attempt;")

    def try_claim(_):
        try:
            return query(claim)
        except RuntimeError as exc:
            if "conflict" in str(exc).lower():
                return query(claim)
            raise

    with ThreadPoolExecutor(max_workers=4) as pool:
        claims = list(pool.map(try_claim, range(4)))
    require(sorted(claims) == [[[]], [[]], [[]], [[1]]], claims)
    query("UPDATE job:record SET lease = time::now() - 1s; "
          "UPDATE job:record SET state = 'queued' WHERE lease <= time::now();")
    require(query(claim) == [[2]], "reclaim")
    settle = "UPDATE job:record SET state = '{}' WHERE state = 'running' AND attempt = {} RETURN VALUE state;"
    require(query(settle.format("done", 1)) == [[]], "stale worker")
    require(query(settle.format("dead", 2)) == [["dead"]], "retry budget exhausted")
    query("CREATE ONLY effect:dedup;")
    query("CREATE ONLY effect:dedup;", error="already exists")
    print("SurrealDB single claim, reclaim, stale settlement denial, terminal state and duplicate ID rejection passed", flush=True)

    docker("kill", container)
    docker("start", container)
    for _ in range(30):
        try:
            query("RETURN true;")
            break
        except RuntimeError:
            time.sleep(0.25)
    require(query("SELECT VALUE state FROM workflow:record;") == [["waiting"]], "restart")
    require(query("UPDATE workflow:record SET state = 'resumed' WHERE state = 'waiting' "
                  "RETURN VALUE state;") == [["resumed"]], "resume")
    require(query("UPDATE workflow:record SET state = 'resumed' WHERE state = 'waiting' "
                  "RETURN VALUE state;") == [[]], "duplicate resume")
    query("DEFINE DATABASE restored;")
    backup_auth = ["--endpoint", "http://127.0.0.1:8000", *auth[2:]]
    docker("exec", container, "/surreal", "export", *backup_auth, *scope,
           "--accesses", "false", "/tmp/m0.surql")
    restored = ["--ns", "m0", "--db", "restored"]
    docker("exec", container, "/surreal", "import", *backup_auth, *restored, "/tmp/m0.surql")
    query(define_access, db_scope=restored)
    require(query("SELECT VALUE state FROM workflow:record;", db_scope=restored) == [["resumed"]], "restore")
    require(query("SELECT VALUE action FROM audit:ok;", db_scope=restored) == [["update"]], "restored audit")
    require(query("SELECT VALUE name FROM records;", db_scope=restored,
                  login=record_login("alice", "a", "restored")) == [["red fox updated"]],
            "restored record access")
    print("SurrealDB forced restart, single resume and logical export/import into a fresh database passed", flush=True)


def postgres_checks(container):
    def query(sql, *, error=None, database="m0"):
        result = docker(
            "exec", "-i", container, "psql", "-X", "-qAt", "-v", "ON_ERROR_STOP=1",
            "-U", "m0", "-d", database, sql=sql, allow_error=error is not None,
        )
        if error is not None:
            require(result.returncode != 0 and error.lower() in result.stderr.lower(), result)
        return result.stdout.strip()

    query("""
        CREATE TABLE member(id text PRIMARY KEY);
        INSERT INTO member VALUES ('alice'), ('bob');
        CREATE TABLE records(id text PRIMARY KEY, name text NOT NULL, owner text NOT NULL REFERENCES member);
        INSERT INTO records VALUES ('one','red fox','alice'),('two','red bird','bob'),('remove','temp','alice');
        DELETE FROM records WHERE id = 'remove';
        ALTER TABLE records ADD COLUMN revision integer NOT NULL DEFAULT 1;
        CREATE INDEX record_search ON records USING gin (to_tsvector('simple', name));
        CREATE ROLE m0_alice; CREATE ROLE m0_bob;
        GRANT SELECT, UPDATE(name) ON records TO m0_alice, m0_bob;
        ALTER TABLE records ENABLE ROW LEVEL SECURITY;
        CREATE POLICY owner_only ON records USING ('m0_' || owner = current_user);
        CREATE TABLE audit(id text PRIMARY KEY, action text NOT NULL CHECK (action = 'update'));
        CREATE TABLE session(id text PRIMARY KEY); INSERT INTO session VALUES ('revoked'); DELETE FROM session;
        CREATE TABLE job(id text PRIMARY KEY, state text, attempt int, lease timestamptz);
        INSERT INTO job VALUES ('record', 'queued', 0, now());
        CREATE TABLE effect(id text PRIMARY KEY);
        CREATE TABLE workflow(id text PRIMARY KEY, state text);
        INSERT INTO workflow VALUES ('record','waiting');
    """)
    require(query("SELECT revision FROM records ORDER BY id;") == "1\n1", "migration")
    require(query("SELECT name FROM records WHERE to_tsvector('simple',name) @@ "
                  "plainto_tsquery('simple','red') ORDER BY name LIMIT 1 OFFSET 1;") == "red fox", "search")
    require(query("SELECT count(*) FROM session;") == "0", "session removed")
    for person, expected, other in (("alice", "red fox", "two"), ("bob", "red bird", "one")):
        require(query(f"SET ROLE m0_{person}; SELECT name FROM records;") == expected, person)
        require(query(f"SET ROLE m0_{person}; UPDATE records SET name = 'denied' "
                      f"WHERE id = '{other}' RETURNING id;") == "", "cross-record mutation")
    query("BEGIN; UPDATE records SET name = 'lost' WHERE id = 'one'; "
          "INSERT INTO audit VALUES ('rejected','invalid'); COMMIT;", error="check constraint")
    require(query("SELECT name FROM records WHERE id = 'one';") == "red fox", "audit rollback")
    query("BEGIN; UPDATE records SET name = 'red fox updated' WHERE id = 'one'; "
          "INSERT INTO audit VALUES ('ok','update'); COMMIT;")
    require(query("SELECT action FROM audit WHERE id = 'ok';") == "update", "audit commit")
    print("PostgreSQL migration, authorized reads, denied cross-record writes, search, session deletion, audit rollback and commit passed", flush=True)
    claim = ("UPDATE job SET state = 'running', attempt = attempt + 1, lease = now() + interval '1 hour' "
             "WHERE id = 'record' AND state = 'queued' RETURNING attempt;")
    with ThreadPoolExecutor(max_workers=4) as pool:
        claims = list(pool.map(query, [claim] * 4))
    require(sorted(claims) == ["", "", "", "1"], claims)
    query("UPDATE job SET lease = now() - interval '1 second'; "
          "UPDATE job SET state = 'queued' WHERE lease <= now();")
    require(query(claim) == "2", "reclaim")
    settle = "UPDATE job SET state = '{}' WHERE state = 'running' AND attempt = {} RETURNING state;"
    require(query(settle.format("done", 1)) == "", "stale worker")
    require(query(settle.format("dead", 2)) == "dead", "retry budget exhausted")
    query("INSERT INTO effect VALUES ('dedup');")
    query("INSERT INTO effect VALUES ('dedup');", error="duplicate key")
    print("PostgreSQL single claim, reclaim, stale settlement denial, terminal state and duplicate ID rejection passed", flush=True)

    docker("kill", container)
    docker("start", container)
    for _ in range(30):
        ready = docker("exec", container, "pg_isready", "-U", "m0", "-d", "m0", allow_error=True)
        if ready.returncode == 0:
            break
        time.sleep(0.25)
    require(query("SELECT state FROM workflow;") == "waiting", "restart")
    resume = "UPDATE workflow SET state = 'resumed' WHERE state = 'waiting' RETURNING state;"
    require(query(resume) == "resumed" and query(resume) == "", "single resume")
    query("CREATE DATABASE restored;")
    backup = docker("exec", container, "pg_dump", "-U", "m0", "-d", "m0").stdout
    query(backup, database="restored")
    require(query("SELECT state FROM workflow;", database="restored") == "resumed", "restore")
    require(query("SELECT action FROM audit WHERE id = 'ok';", database="restored") == "update", "restored audit")
    print("PostgreSQL forced restart, single resume and logical dump/restore into a fresh database passed", flush=True)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("engine", choices=("surrealdb", "postgres"))
    parser.add_argument("container")
    args = parser.parse_args()
    verify_disposable(args.container, args.engine)
    if args.engine == "surrealdb":
        surreal_checks(args.container, os.environ["M0_SURREAL_PASSWORD"])
    else:
        postgres_checks(args.container)
