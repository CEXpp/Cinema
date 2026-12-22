#!/usr/bin/python3
"""Pull a tested release of this public project without a GitHub or SSH credential."""
import fcntl
import hashlib
import json
import os
import re
import shutil
import subprocess
import tempfile
import urllib.error
import urllib.request
from pathlib import Path

ROOT = Path("/opt/cinema")


def require(ok, reason):
    if not ok:
        raise RuntimeError(reason)


class HTTPSOnly(urllib.request.HTTPRedirectHandler):
    def redirect_request(self, req, fp, code, msg, headers, url):
        require(url.startswith("https://"), "Unexpected redirect")
        return super().redirect_request(req, fp, code, msg, headers, url)


def fetch(url):
    return urllib.request.build_opener(HTTPSOnly()).open(
        urllib.request.Request(url, headers={"User-Agent": "Cinema-Updater/1"}), timeout=75)


def api(repo, path):
    with fetch(f"https://api.github.com/repos/{repo}/{path}") as res:
        return json.load(res)


def validate(run, repo, rev):
    owner = repo.split("/")[0]
    require(run["head_sha"] == rev and run["head_branch"] == "main"
            and run["head_repository"]["full_name"] == repo
            and run["event"] in ("push", "workflow_dispatch")
            and run["actor"]["login"] == owner and run["triggering_actor"]["login"] == owner
            and run["path"] == ".github/workflows/cinema.yml"
            and run["conclusion"] == "success", "Run is not an eligible successful main build")


def busy():
    if not (ROOT / ".check-activity").is_file():
        return False
    services = [(ROOT, "cinema")]
    vault = ROOT.parent / "cinema-vault"
    if (vault / ".managed").is_file():
        services.append((vault, "vault"))
    for folder, service in services:
        check = subprocess.run(["docker", "compose", "exec", "-T", service, "cinema", "idle"],
                               cwd=folder, timeout=15, stdin=subprocess.DEVNULL, check=False)
        if check.returncode == 75:
            print("Active playback or download. Deferring until the next check.")
            return True
        require(check.returncode == 0, "Cannot verify activity. Keeping current version.")
    return False


def deploy(repo):
    require(re.fullmatch(r"[A-Za-z0-9_.-]+/[A-Za-z0-9_.-]+", repo), "Invalid repo")
    current = ROOT / ".deployed"
    rev = api(repo, "commits/main")["sha"]
    require(re.fullmatch("[0-9a-f]{40}", rev), "Invalid commit")
    if current.exists() and current.read_text().strip() == rev:
        return
    tag = "build-" + rev
    try:
        release = api(repo, "releases/tags/" + tag)
    except urllib.error.HTTPError as error:
        if error.code == 404:
            return
        raise
    require(not release["draft"] and release["tag_name"] == tag, "Unpublished build")
    record = json.loads(release["body"])
    require(record["sha"] == rev and type(record["run"]) is int, "Invalid record")
    run = api(repo, "actions/runs/" + str(record["run"]))
    if run["status"] != "completed":
        return
    validate(run, repo, rev)
    asset, = [a for a in release["assets"] if a["name"] == "cinema.tar.gz"]
    url = f"https://github.com/{repo}/releases/download/{tag}/cinema.tar.gz"
    require(asset["browser_download_url"] == url and 0 < asset["size"] <= 512 * 1024**2,
            "Unexpected docker artifact")
    expected = record["sha256"]
    require(re.fullmatch("[a-f0-9]{64}", expected) and asset["digest"] == "sha256:" + expected,
            "Release checksum metadata mismatch")
    reserve = int(os.environ.get("CINEMA_RESERVE_GIB", "10"))
    require(shutil.disk_usage(ROOT).free > (reserve + 1) * 1024**3, "Insufficient system space")
    if busy():
        return
    with tempfile.TemporaryFile(dir=ROOT) as image:
        h = hashlib.sha256()
        with fetch(url) as response:
            for block in iter(lambda: response.read(1024*1024), b""):
                h.update(block)
                image.write(block)
                require(image.tell() <= asset["size"], "Overlong artifact")
        require(image.tell() == asset["size"] and h.hexdigest() == expected, "Bad artifact")
        if api(repo, "commits/main")["sha"] != rev or busy():
            return
        image.seek(0)
        subprocess.run(["/usr/local/sbin/cinema-release"], check=True, stdin=image,
                       env={**os.environ, "SSH_ORIGINAL_COMMAND": "cinema-release " + rev})
        current.with_suffix(".next").write_text(rev + "\n")
        current.with_suffix(".next").replace(current)


if __name__ == "__main__":
    os.umask(0o077)
    with (ROOT / ".update.lock").open("a") as lock:
        fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
        deploy(os.environ["CINEMA_REPO"])
