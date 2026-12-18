#!/usr/bin/env python3
"""Ensure Infinity and RAP stay outside Mira's workspace dependency graph."""

import json
import subprocess
import sys

PROHIBITED = {"infinity-agent-core", "infinity-provider-protocol", "rap-protocol"}
PROFILES = {
    "default": [],
    "minimal": ["--no-default-features"],
    "surrealdb": ["--no-default-features", "--features", "mira-execution/surrealdb"],
    "admin": ["--no-default-features", "--features", "mira/admin"],
    "acme": ["--no-default-features", "--features", "mira/acme"],
}


def prohibited_names(tree):
    """Read cargo tree --format '{p}' output, including transitive package nodes."""
    found = set()
    for line in tree.splitlines():
        value = line.strip()
        if not value:
            continue
        # Cargo's {p} is `name version (source)`; package names may use hyphens.
        package = value.rsplit("──", 1)[-1].strip().split()[0]
        name = package.rsplit("@", 1)[0]
        if name in PROHIBITED:
            found.add(name)
    return found


def parser_tests():
    positive = "mira v0.1.0\n\u2514\u2500\u2500 serde v1.0.0\n"
    negative = "mira v0.1.0\n\u2514\u2500\u2500 rap-protocol v0.2.0\n"
    transitive = "mira v0.1.0\n\u2514\u2500\u2500 infinity-agent-core v0.2.0\n"
    assert prohibited_names(positive) == set()
    assert prohibited_names(negative) == {"rap-protocol"}
    assert prohibited_names(transitive) == {"infinity-agent-core"}


def main():
    parser_tests()
    for profile, flags in PROFILES.items():
        for edge in ("normal", "build"):
            command = ["cargo", "tree", "--workspace", "--locked", "-e", edge,
                       "--format", "{p}", *flags]
            print(f"Checking {profile} profile ({edge} dependencies)", flush=True)
            result = subprocess.run(command, text=True, capture_output=True)
            if result.returncode:
                sys.stderr.write(result.stderr)
                return result.returncode
            if not result.stdout.strip():
                print(f"error: Cargo produced an empty {profile}/{edge} graph", file=sys.stderr)
                return 1
            matches = prohibited_names(result.stdout)
            if matches:
                print(f"error: prohibited packages in {profile}/{edge}: {', '.join(sorted(matches))}", file=sys.stderr)
                return 1
    print("Parser checks passed; prohibited packages absent from all graphs.")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
