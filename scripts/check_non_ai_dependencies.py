#!/usr/bin/env python3
"""Ensure Infinity and RAP stay outside Mira's workspace dependency graph."""

import re
import subprocess
import sys

PROHIBITED = {
    "infinity-agent-core", "infinity-provider-protocol", "infinity-local",
    "rap", "rap-client", "rap-protocol",
}
PROFILES = {
    "default": [],
    "minimal": ["--no-default-features"],
    "surrealdb": ["--no-default-features", "--features", "mira-execution/surrealdb"],
    "reference-surrealdb": ["--no-default-features", "--features", "mira-reference-app/surrealdb"],
    "reference-totp": ["--no-default-features", "--features", "mira-reference-app/totp"],
    "admin": ["--no-default-features", "--features", "mira/admin"],
    "acme": ["--no-default-features", "--features", "mira/acme"],
}
NODE = re.compile(r"^[A-Za-z0-9_+.-]+ v\d+\.\d+\.\d+(?:[-+][A-Za-z0-9.+-]+)?(?: \(.*\))?$")


def prohibited_names(tree):
    """Parse cargo tree --format '{p}' rows, rejecting malformed output."""
    found = set()
    rows = tree.splitlines()
    if not rows or not any(row.strip() for row in rows):
        raise ValueError("empty dependency graph")
    for row in rows:
        value = row.strip()
        if not value:
            continue
        if not NODE.fullmatch(value):
            raise ValueError(f"malformed Cargo package row: {row!r}")
        name = value.split(" v", 1)[0]
        if name in PROHIBITED:
            found.add(name)
    return found


def main():
    for profile, flags in PROFILES.items():
        command = ["cargo", "tree", "--workspace", "--locked", "-e", "normal,build",
                   "--format", "{p}", "--prefix", "none", *flags]
        print(f"Checking {profile} profile (normal and build dependencies)", flush=True)
        result = subprocess.run(command, text=True, capture_output=True)
        if result.returncode:
            sys.stderr.write(result.stderr)
            return result.returncode
        try:
            matches = prohibited_names(result.stdout)
        except ValueError as error:
            print(f"error: {profile}: {error}", file=sys.stderr)
            return 1
        if matches:
            print(f"error: prohibited packages in {profile}: {', '.join(sorted(matches))}", file=sys.stderr)
            return 1
    print("Prohibited packages absent from all graphs.")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
