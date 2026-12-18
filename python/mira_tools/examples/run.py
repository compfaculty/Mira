"""Launch a local tutorial with only the credentials its current step needs."""

import argparse
import json
import os
from pathlib import Path
import secrets
import stat
import subprocess
import sys
import tempfile

from python.mira_tools.paths import EXAMPLES as HERE

MIGRATE = ("MIRA_MIGRATION_USER", "MIRA_MIGRATION_PASSWORD")
SEED = ("MIRA_DEMO_PASSWORD", "MIRA_STAFF_PASSWORD")
TOTP = "MIRA_REFERENCE_TOTP_KEY"
JWT = "MIRA_JWT_KEY"
OUTBOX = "MIRA_OUTBOX"
EXTRA = {
    "auth-service": (),
    "bookstore": (TOTP,),
    "rbac": (),
    "jwt": (JWT,),
    "account-recovery": (OUTBOX,),
    "mfa": (TOTP,),
    "api-keys": (),
}
PACKAGES = {"auth-service": "mira-example-auth", "bookstore": "mira-example-bookstore"}


def steps(app: str) -> dict[str, tuple[str, ...]]:
    result = {"migrate": MIGRATE, "serve": ("MIRA_DB_PASSWORD", *EXTRA[app])}
    if app == "bookstore":
        result["seed"] = MIGRATE + SEED
    if app not in PACKAGES:
        result["client"] = (OUTBOX,) if app == "account-recovery" else ()
    return result


def initialize(path: Path) -> None:
    template = path.with_name(".env.example").read_text(encoding="utf-8")
    try:
        fd = os.open(path, os.O_CREAT | os.O_EXCL | os.O_WRONLY, 0o600)
    except FileExistsError:
        raise SystemExit(f"{path} already exists. Edit it directly.") from None
    with os.fdopen(fd, "w", encoding="utf-8") as file:
        for key in (JWT, TOTP):
            template = template.replace(f"{key}=\n", f"{key}={secrets.token_hex(32)}\n")
        if f"{OUTBOX}=\n" in template:
            folder = tempfile.mkdtemp(prefix="mira-outbox-")
            template = template.replace(f"{OUTBOX}=\n", f"{OUTBOX}={folder}\n")
        file.write(template)
    print(f"Edit {path} before migrating. Keep this file private.")


def settings(path: Path, app: str, action: str) -> dict[str, str]:
    required = steps(app)[action]
    if not required:
        return {}
    if not path.exists():
        raise SystemExit(f"Missing {path}. Run python3 examples/run.py {app} init")
    info = path.lstat()
    if not stat.S_ISREG(info.st_mode) or (os.name == "posix" and info.st_mode & 0o077):
        raise SystemExit(f"Use a regular owner-only file at {path} (chmod 600).")
    allowed = set().union(*steps(app).values())
    values = {}
    for number, line in enumerate(path.read_text(encoding="utf-8").splitlines(), 1):
        if not line.strip() or line.lstrip().startswith("#"):
            continue
        name, separator, value = line.partition("=")
        if not separator or name not in allowed or name in values or "\0" in value:
            raise SystemExit(f"{path} line {number}: invalid or duplicate assignment")
        values[name] = value
    missing = [key for key in required if not values.get(key, "").strip()]
    if missing:
        raise SystemExit(f"Fill in {', '.join(missing)} in {path} before {action}.")
    return {key: values[key] for key in required}


def build(app: str, env: dict[str, str]) -> str:
    package = PACKAGES.get(app, "mira-auth-cookbook")
    binary = package if app in PACKAGES else "auth-" + app
    command = [
        "cargo",
        "build",
        "--locked",
        "-p",
        package,
        "--features",
        "surrealdb",
        "--bin",
        binary,
        "--message-format=json-render-diagnostics",
    ]
    result = subprocess.run(
        command, cwd=HERE.parent, env=env, stdout=subprocess.PIPE, text=True
    )
    if result.returncode:
        raise SystemExit(result.returncode)
    for line in result.stdout.splitlines():
        event = json.loads(line)
        if (
            event["reason"] == "compiler-artifact"
            and event["target"]["name"] == binary
            and event.get("executable")
        ):
            return event["executable"]
    raise SystemExit(f"Cargo did not report an executable for {binary}")


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("app", choices=EXTRA)
    parser.add_argument(
        "action", choices=("init", "migrate", "seed", "serve", "client")
    )
    args = parser.parse_args()
    app, action = args.app, args.action
    directory = HERE / app if app in PACKAGES else HERE / "auth" / app
    path = directory / ".env"
    if action == "init":
        initialize(path)
        return
    if action not in steps(app):
        parser.error(f"{app} does not support {action}")
    env = {
        k: v
        for k, v in os.environ.items()
        if not k.upper().startswith(("MIRA_", "SURREAL_"))
    }
    selected = settings(path, app, action)
    if action == "client":
        command = [sys.executable, "-B", "-m", "python.mira_tools.examples.client", app]
    else:
        command = [build(app, env)]
        if action != "serve":
            command.append(action)
    env.update(selected)
    os.execve(command[0], command, env)


if __name__ == "__main__":
    main()
