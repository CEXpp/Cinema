"""Install an owner-approved Cinema build via a locally authenticated SSH connection."""
import argparse
import hashlib
import json
from pathlib import Path
import re
import subprocess
import tempfile


def require(condition, message):
    if not condition:
        raise SystemExit(message)


def deploy(args):
    require(re.fullmatch(r"[\w.-]+/[\w.-]+", args.repo), "Invalid repository")
    require(re.fullmatch(r"[A-Za-z0-9_][\w.@-]*", args.host), "Invalid SSH destination")
    owner = args.repo.split("/")[0]

    def api(path):
        return json.loads(subprocess.check_output(["gh", "api", f"repos/{args.repo}/{path}"]))

    run = api(f"actions/runs/{args.run}")
    rev = run["head_sha"]
    require(re.fullmatch(r"[0-9a-f]{40}", rev), "Invalid revision")
    require(run["event"] == "workflow_dispatch" and run["head_branch"] == "main"
            and run["path"] == ".github/workflows/cinema.yml"
            and run["actor"]["login"] == owner and run["triggering_actor"]["login"] == owner
            and run["conclusion"] == "success", "Expected a successful owner dispatch on main")
    reviews = api(f"actions/runs/{args.run}/approvals")
    require(any(r["state"].lower() == "approved" and r["user"]["login"] == owner
                and any(e["name"] == "production" for e in r["environments"])
                for r in reviews), "Missing production approval")
    with tempfile.TemporaryDirectory() as tmp:
        def download(name, filename):
            folder = Path(tmp) / name
            subprocess.run(["gh", "run", "download", str(args.run), "--repo", args.repo,
                            "--name", name, "--dir", str(folder)], check=True)
            path = folder / filename
            require(path.is_file() and not path.is_symlink(), "Expected regular file")
            return path

        receipt = download("approved-" + rev, "approved.txt").read_text().split()
        require(len(receipt) == 3 and receipt[:2] == [str(args.run), rev], "Invalid release receipt")
        bundle = download("cinema-" + rev, "cinema.tar.gz")
        digest = hashlib.sha256()
        with bundle.open("rb") as file:
            for chunk in iter(lambda: file.read(1024 * 1024), b""):
                digest.update(chunk)
            require(digest.hexdigest() == receipt[2], "Image checksum mismatch")
            require(api("commits/main")["sha"] == rev, "Stale revision")
            print(f"Verified release {rev}", flush=True)
            ssh = ["ssh", "-T", "-o", "BatchMode=yes", "-o", "StrictHostKeyChecking=yes",
                   "-o", "ConnectTimeout=15"]
            if args.identity:
                ssh.extend(["-o", "IdentitiesOnly=yes", "-i", args.identity])
            if args.known_hosts:
                ssh.extend(["-o", "UserKnownHostsFile=" + args.known_hosts])
            file.seek(0)
            command = f"SSH_ORIGINAL_COMMAND='cinema-release {rev}' /usr/local/sbin/cinema-release"
            subprocess.run([*ssh, args.host, command], stdin=file, check=True)


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("--repo", required=True)
    parser.add_argument("--run", required=True, type=int)
    parser.add_argument("--host", required=True)
    parser.add_argument("--identity")
    parser.add_argument("--known-hosts")
    deploy(parser.parse_args())
