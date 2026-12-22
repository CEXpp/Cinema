#!/usr/bin/env python3
"""Reject private keys and credential files locally, before sending any Git objects."""
import re
import subprocess
import sys
from pathlib import PurePosixPath

HEADER = re.compile(rb"-----BEGIN\x20[A-Z0-9 -]*PRIVATE KEY(?: BLOCK)?-----|PuTTY-User-Key-File-\d+:|openssh-key-v1\x00")
BLOCKED = {".p12", ".pfx", ".pem", ".key", ".ppk", ".jks", ".keystore", ".clixml", ".der", ".kdbx"}
NAMES = {"id_dsa", "id_ecdsa", "id_ed25519", "id_rsa", "credentials", ".env", ".netrc", ".npmrc"}


def git(*args):
    return subprocess.check_output(["git", *args])


def risky(path):
    p = PurePosixPath(path.lower())
    return (p.suffix in BLOCKED or p.name in NAMES or ".ssh" in p.parts or
            (p.name.startswith(".env.") and p.name != ".env.example"))


def scan(obj, path, seen):
    if risky(path):
        raise SystemExit("Push blocked: sensitive filename in outgoing history.")
    if obj in seen:
        return
    seen.add(obj)
    size = int(git("cat-file", "-s", obj))
    if size > 32 * 1024 * 1024:
        raise SystemExit("Push blocked: oversized Git object. Keep media and release archives outside Git.")
    if HEADER.search(git("cat-file", "blob", obj)):
        raise SystemExit("Push blocked: private key marker in outgoing history.")


def check(heads):
    seen = set()
    for head in heads:
        if not re.fullmatch("[a-f0-9]{40,64}", head):
            raise SystemExit("Invalid Git revision")
        if not head.strip("0"):
            continue
        # Inspect every reachable revision, including keys removed before the final commit.
        for rev in git("rev-list", head).decode().splitlines():
            for record in git("ls-tree", "-rz", rev).split(b"\0"):
                if not record:
                    continue
                prefix, path = record.split(b"\t", 1)
                _, kind, obj = prefix.split()
                if kind == b"blob":
                    scan(obj.decode(), path.decode(errors="replace"), seen)
    print("Cinema key guard passed", len(seen), "unique blobs", file=sys.stderr)


if __name__ == "__main__":
    check([row.split()[1] for row in sys.stdin if row.strip()] if "--pre-push" in sys.argv
          else [git("rev-parse", "HEAD").decode().strip()])
