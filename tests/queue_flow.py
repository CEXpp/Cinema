"""End-to-end transfer test with a local Unix socket and a temporary media library."""
import json
import os
from pathlib import Path
import socketserver
import subprocess
import sys
import tempfile
import threading
import time
from http.server import ThreadingHTTPServer
from urllib.request import Request, urlopen

import integration as jf


sequence=[]
class Worker(socketserver.StreamRequestHandler):
    def reply(self, data):
        self.wfile.write(json.dumps(data).encode() + b"\n")

    def handle(self):
        request = json.loads(self.rfile.readline())
        name, source = request["job"], request["source"]
        if source.startswith("ia-online:"):
            args = json.loads(source[10:])
            assert not name and args["query"] == "材质" and args["kind"] == "series"
            return self.reply(dict(items=[dict(id="tt1234567", name="Fixture")]))
        if not name and source.startswith("btih:"):
            return self.reply(dict(hash=source[5:],raw=source,files=[["fixture.mp4",6]]))
        if name and source.startswith("btih:"):
            sequence.append(int(source[5:],16))
        if not name:
            return self.reply(dict(hash=source, raw=source, files=[["fixture.mp4", 6]]))
        folder = jf.root / "incoming" / name
        path = folder / "fixture.mp4"
        if source.startswith("discard:"):
            assert json.loads(source[8:]) == [["fixture.mp4", 6]]
            path.unlink()
            folder.rmdir()
            return self.reply(True)
        folder.mkdir(exist_ok=True)
        path.write_bytes(b"123")
        if not complete.is_set():
            self.connection.settimeout(.08)
            while not complete.is_set():
                try:
                    if not self.connection.recv(1):
                        return
                except TimeoutError:
                    try:
                        self.reply(dict(bytes=3, down=1, up=0, done=False))
                    except OSError:
                        return
                except OSError:
                    return
        path.write_bytes(b"123456")
        self.reply(dict(bytes=6, down=0, up=0, done=True))


def api(path, body=None, expected=200):
    global cookie
    headers = {"Content-Type": "application/json", "Origin": origin, "Cookie": cookie}
    payload = None if body is None else json.dumps(body).encode()
    try:
        result = urlopen(Request(origin + "/api/" + path, payload, headers), timeout=5)
    except jf.HTTPError as error:
        result = error
    with result:
        assert result.status == expected, (path, result.status)
        if path == "session":
            cookie = result.headers["Set-Cookie"].split(";")[0]
        return json.loads(result.read() or b"{}")


def start():
    global app
    app = subprocess.Popen([sys.argv[1]], env=env)
    for _ in range(100):
        try:
            with urlopen(origin + "/healthz", timeout=1):
                break
        except OSError:
            time.sleep(.05)
    assert api("session", dict(username="admin", password=jf.PASSWORD))["admin"]


def wait_for(job, state, item=None):
    for _ in range(100):
        row = next(j for j in api("jobs")["jobs"] if j["id"] == job)
        if row["state"] == state and (item is None or row["item"] == item):
            return
        time.sleep(.08)
    raise AssertionError((state, row["state"], row.get("item")))


def confirm(name, status=200):
    plan = api("preview", dict(source="fake-sample"))
    return api("jobs", dict(preview=plan["preview"], title=name, target="Movies", authorized=True), status)


def idle(code):
    result = subprocess.run([sys.argv[1], "idle"], env=env, timeout=8)
    assert result.returncode == code, result.returncode


def test_batch():
    def order(i):
        return dict(title=f"Film {i}", size=6, target="Movies", source=f"btih:{i:040x}",authorized=True)
    assert not sequence
    api("batch",[order(1),dict(order(2),authorized=False)],400)
    api("batch",[order(1),order(1)],409)
    api("batch",[order(1),dict(order(2),size=1<<60)],409)
    api("batch",[dict(order(1),source="https://example.org")],400)
    assert not sequence
    complete.clear()
    ids=api("batch",[order(i) for i in range(1,11)])['ids']
    wait_for(ids[0],"running")
    rows=api("jobs")["jobs"][:10]
    assert [j["id"] for j in rows]==ids
    assert [j["position"] for j in rows[1:]]==list(range(1,10))
    assert len(sequence)<=1 and api("jobs")["disk"]["reserved"]>=54
    complete.set()
    for i,job in enumerate(ids,1):
        wait_for(job, "imported")
        assert (jf.root / f"library/Movies/Film {i}/fixture.mp4").read_bytes()==b"123456"
    assert sequence==list(range(1,11)),sequence
    small,next_job=api("batch",[dict(order(11),size=5),order(12)])['ids']
    wait_for(small,"review")
    wait_for(next_job,"imported")
    assert sequence[-1]==12 and 11 not in sequence
    api("jobs/"+small+"/resume",{},409)
    api("jobs/"+small+"/approve",{})
    wait_for(small,"imported")
    assert sequence[-1]==11
    print("Ten ordered selections imported; atomic rejection and oversize skip/review passed")


def test():
    start()
    idle(0)
    assert api("discover", dict(kind="series", query="材质"))["items"][0]["name"] == "Fixture"
    job = confirm("Temp")["id"]
    wait_for(job, "running")
    idle(75)
    confirm("Duplicate", 409)
    api("jobs/" + job + "/pause", {})
    wait_for(job, "paused")
    idle(0)
    api("jobs/" + job + "/resume", {})
    wait_for(job, "running")
    app.terminate()
    app.wait(timeout=5)
    start()
    wait_for(job, "paused")
    api("jobs/" + job + "/cancel", {})
    wait_for(job, "cancelled")
    api("discard/" + job, dict(confirm="other"), 409)
    assert (jf.root / "incoming" / job / "fixture.mp4").exists()
    api("discard/" + job, dict(confirm="Temp"))
    wait_for(job, "discarded")
    assert not (jf.root / "incoming" / job).exists()
    api("jobs/" + job + "/forget", {})
    assert not api("jobs")["jobs"]
    complete.set()
    job = confirm("Actual")["id"]
    wait_for(job, "imported", jf.FILM)
    movie = jf.root / "library/Movies/Actual/fixture.mp4"
    assert movie.read_bytes() == b"123456"
    assert not (jf.root / "incoming" / job).exists()
    api("jobs/" + job + "/forget", {})
    assert not api("jobs")["jobs"] and movie.read_bytes() == b"123456"
    series = "Fixture (2020) [imdbid-tt1234567]"
    for tag in ["S01E01", "S01E02", "S02"]:
        plan = api("preview", dict(source=tag))
        display = "Alias [imdbid-tt1234567]" if tag == "S01E02" else series
        job = api("jobs", dict(preview=plan["preview"], title=display+" "+tag,
                               target="Series", authorized=True))["id"]
        wait_for(job, "imported")
        folder = jf.root / "library/Series" / series / ("Season " + tag[1:3])
        if "E" in tag:
            folder /= tag
        assert (folder / "fixture.mp4").read_bytes() == b"123456"
    for tag in ["S01", "S02E01"]:
        plan = api("preview", dict(source=tag))
        api("jobs", dict(preview=plan["preview"], title=series+" "+tag,
                         target="Series", authorized=True), 409)
    test_batch()
    print("Queue, idle gate, restart, cleanup, import and library matching passed")


if __name__ == "__main__":
    cookie, app, complete = "", None, threading.Event()
    with tempfile.TemporaryDirectory() as tmp:
        jf.root, jf.video, jf.playing = Path(tmp), b"123456", False
        (jf.root / "library/Movies").mkdir(parents=True)
        (jf.root / "library/Series").mkdir()
        (jf.root / "incoming").mkdir()
        addr = f"127.0.0.1:{jf.port()}"
        origin = "http://" + addr
        with ThreadingHTTPServer(("127.0.0.1", 0), jf.Library) as library, \
                socketserver.ThreadingUnixStreamServer(tmp + "/transfer.sock", Worker) as worker:
            env = dict(os.environ, CINEMA_LISTEN=addr, CINEMA_ORIGIN=origin,
                       CINEMA_JELLYFIN_URL=f"http://127.0.0.1:{library.server_port}",
                       CINEMA_MEDIA_ROOT=tmp, CINEMA_STATE_DIR=tmp,
                       CINEMA_TRANSFER_SOCKET=tmp + "/transfer.sock", CINEMA_RESERVE_GIB="0")
            for server in [library, worker]:
                threading.Thread(target=server.serve_forever, daemon=True).start()
            try:
                test()
            finally:
                if app is not None:
                    app.terminate()
                    app.wait(timeout=10)
                worker.shutdown()
                library.shutdown()
