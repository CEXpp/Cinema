"""Exercise the embedded web application against a loopback Jellyfin fixture."""
import argparse
import base64
import json
import os
from pathlib import Path
import secrets
import socket
import subprocess
import tempfile
import threading
import time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from urllib.error import HTTPError
from urllib.parse import urlsplit, parse_qs
from urllib.request import Request, urlopen

USER, FILM, SOURCE = (secrets.token_hex(16) for _ in range(3))
TOKEN = secrets.token_hex(24)
PASSWORD = secrets.token_hex(12)
events = []


def port():
    with socket.socket() as s:
        s.bind(("127.0.0.1", 0))
        return s.getsockname()[1]


class Library(BaseHTTPRequestHandler):
    def log_message(self, *args):
        pass

    def reply(self, obj, code=200, kind="application/json", headers=None):
        data = obj if isinstance(obj, bytes) else json.dumps(obj).encode()
        self.send_response(code)
        self.send_header("Content-Type", kind)
        self.send_header("Content-Length", str(len(data)))
        for name, value in (headers or {}).items():
            self.send_header(name, value)
        self.end_headers()
        if self.command != "HEAD":
            self.wfile.write(data)

    def do_GET(self):
        uri = urlsplit(self.path)
        path = uri.path
        query = parse_qs(uri.query)
        auth = self.headers.get("Authorization", "")
        body = json.loads(self.rfile.read(int(self.headers.get("Content-Length", "0"))) or b"{}")
        user = {"Id": USER, "Policy": {"IsAdministrator": True, "EnableMediaPlayback": True}}
        if path == "/Users/AuthenticateByName":
            if body.get("Pw") != PASSWORD:
                return self.reply({}, 401)
            return self.reply({"AccessToken": TOKEN, "User": user})
        if f'Token="{TOKEN}"' not in auth:
            return self.reply({}, 401)
        if path == "/Users/Me":
            return self.reply(user)
        if path == "/Items/RemoteSearch/Movie":
            info = body["SearchInfo"]
            assert info["MetadataLanguage"] == "zh-CN" and info["MetadataCountryCode"] == "CN"
            assert body["SearchProviderName"] == "TheMovieDb"
            assert info["ProviderIds"] == {"Imdb":"tt1234567"}
            return self.reply([{"SearchProviderName":"TheMovieDb", "Name":"星河", "Overview":"测试简介",
                                "ProductionYear":2025, "ProviderIds":{"Tmdb":"77"}, "Private":"hidden"}])
        if path == "/Sessions":
            return self.reply([{"NowPlayingItem":{"Id":FILM}}] if playing else [])
        if path == "/Library/Refresh":
            return self.reply(b"",204)
        if path == "/Users":
            return self.reply([{**user,"Name":"Family","Secret":"hidden"}])
        if path == "/Studios":
            assert query["UserId"] == [USER]
            return self.reply({"Items":[{"Id":SOURCE, "Name":"星河", "Path":"hidden"}, {"Id":"bad", "Name":"bad"}]})
        if path == "/Items" and "StudioIds" in query:
            assert query["StudioIds"] == [SOURCE] and query["UserId"] == [USER]
            assert query["Limit"] == ["12"]
        if path == "/Genres":
            return self.reply({"Items":[{"Name":"短片"}]})
        source = {"Id": SOURCE, "Protocol": "File", "VideoType": "VideoFile",
                  "Path": str(root / "library/Movies/Test/test.mp4"), "Container": "mp4", "Size": len(video),
                  "MediaStreams": [{"Type": "Video", "Codec": "h264", "Height": 720},
                                   {"Type": "Audio", "Codec": "eac3", "Channels": 6, "Language": "eng",
                                    "IsDefault": True, "DisplayTitle": "English 5.1", "Path": "hidden"},
                                   {"Type": "Audio", "Codec": "aac", "IsExternal": True},
                                   {"Type": "Subtitle", "IsExternal": True, "Index": 1,
                                    "DisplayTitle": "简体中文", "Codec": "srt",
                                    "Path": str(root / "library/Movies/Test/test.srt")},
                                   {"Type": "Subtitle", "IsExternal": True, "Index": 3,
                                    "DisplayTitle": "双语", "Codec": "ass",
                                    "Path": str(root / "library/Movies/Test/test.ASS")}]}
        movie = {"Id": FILM, "Type": "Movie", "Name": "日落之后", "ProductionYear": 2026,
                 "CommunityRating": 8.2, "Genres": ["短片", "旅行"],
                 "Overview": "沿着西海岸的公路，去看最后一班渡轮离港。",
                 "MediaSources": [source], "RunTimeTicks": 900000000,
                 "UserData": {"PlaybackPositionTicks": events[-1]["PositionTicks"] if events else 20000000}}
        if path == "/Shows/NextUp":
            assert query["UserId"] == [USER] and query["Limit"] == ["12"]
            episode = {**movie, "Type": "Episode", "SeriesName": "海岸", "IndexNumber": 2}
            return self.reply({"Items": [movie, episode, {**episode, "PlayAccess": "None"}],
                               "TotalRecordCount": 3})
        if path == "/Items" and "Path" in query.get("Fields", [""])[0].split(","):
            assert query["UserId"] == [USER]
            actual = {**movie, "Path": str(root/"library/Movies/Actual/fixture.mp4")}
            return self.reply({"Items": [movie, actual], "TotalRecordCount": 2})
        if path in ["/Items", "/UserItems/Resume"]:
            return self.reply({"Items": [movie], "TotalRecordCount": 1})
        if path == f"/Items/{FILM}":
            return self.reply(movie)
        if path == f"/Items/{FILM}/PlaybackInfo":
            assert body.get("EnableDirectPlay") is True
            assert body.get("EnableDirectStream") is False
            assert body.get("EnableTranscoding") is False
            return self.reply({"MediaSources": [source], "PlaySessionId": secrets.token_hex(16)})
        if path == f"/Videos/{FILM}/stream":
            assert query == {"static": ["true"], "mediaSourceId": [SOURCE]}
            headers = {"Accept-Ranges": "bytes"}
            if "Range" in self.headers:
                a, b = self.headers["Range"].removeprefix("bytes=").split("-")
                start, end = int(a), min(int(b or len(video)-1), len(video)-1)
                headers["Content-Range"] = f"bytes {start}-{end}/{len(video)}"
                return self.reply(video[start:end+1], 206, "video/mp4", headers)
            return self.reply(video, 200, "video/mp4", headers)
        if path.startswith("/Sessions/Playing"):
            assert body["PlayMethod"] == "DirectPlay"
            events.append(body)
            return self.reply(b"", 204)
        if path in (f"/UserFavoriteItems/{FILM}", "/Sessions/Logout"):
            return self.reply({})
        self.reply({}, 404)

    do_HEAD = do_POST = do_DELETE = do_GET


def test(origin, worker):
    global playing
    cookie = ""

    def call(path, data=None, expected=200, method=None, **extra):
        nonlocal cookie
        headers = {"Content-Type": "application/json", "Origin": origin, "Cookie": cookie, **extra}
        payload = None if data is None else json.dumps(data).encode()
        try:
            res = urlopen(Request(origin + path, payload, headers, method=method), timeout=15)
        except HTTPError as exc:
            res = exc
        with res:
            buf = res.read()
            assert res.status == expected, (path, res.status, buf[:160])
            assert TOKEN.encode() not in buf and b"/library/test" not in buf
            if expected == 200 and path == "/api/session" and data:
                value = res.headers["Set-Cookie"]
                assert "HttpOnly" in value and "SameSite=Strict" in value
                cookie = value.split(";")[0]
            return buf, res.headers

    home, headers = call("/")
    assert b'id="app"' in home
    assert "wasm-unsafe-eval" not in headers["Content-Security-Policy"]
    for name in ("dolby", "dts", "truehd", "aac", "prores"):
        worker_js, worker_headers = call(f"/assets/{name}.worker.js")
        assert worker_js and "javascript" in worker_headers["Content-Type"]
        csp = worker_headers["Content-Security-Policy"]
        assert "connect-src 'none'" in csp and "script-src 'wasm-unsafe-eval'" in csp
        assert "default-src 'none'" in csp and "worker-src 'none'" in csp
    worker_js, worker_headers = call("/assets/hevc/decode-worker.js")
    assert worker_js and "javascript" in worker_headers["Content-Type"]
    csp = worker_headers["Content-Security-Policy"]
    assert "connect-src 'self'" in csp and "script-src 'self' 'wasm-unsafe-eval'" in csp
    assert "worker-src 'none'" in csp
    wasm, headers = call("/assets/hevc/hevc-decode.wasm")
    assert wasm.startswith(b"\0asm") and headers["Content-Type"] == "application/wasm"
    assert "wasm-unsafe-eval" not in headers["Content-Security-Policy"]
    stream = f"/api/file/{FILM}/{SOURCE}"
    call(stream, expected=401)
    login = {"username": "viewer", "password": PASSWORD}
    call("/api/session", login, 403, Origin="https://example.org")
    call("/api/session", login, 403, Origin="http://localhost.example.org:8081")
    call("/api/session", login, 403, Origin="http://localhost:8083")
    call("/api/session", login, Origin="http://localhost:8081")
    call("/api/session")
    call("/api/session", expected=204, method="DELETE", Origin="http://localhost:8082")
    call("/api/session", {**login, "password": ""}, 401)
    call("/api/session", login)
    call("/api/vault/jobs", expected=404)
    call("/api/vault/scenes", {}, 404)
    call("/api/discovery/scenes", {}, 404)
    call("/api/session")
    assert json.loads(call("/api/genres")[0]) == ["短片"]
    members = json.loads(call("/api/family")[0])
    assert members[0]["admin"] and "Secret" not in members[0]
    call("/api/family/" + USER, {"disabled": True}, 403)
    call("/api/family", {"name":"member","password":"short","tv":True}, 400)
    call("/api/items?kind=movies&sort=invalid", expected=400)
    call("/api/items?kind=movies&year=0", expected=400)
    call("/api/items?kind=movies&sort=rating&year=2026&watched=no")
    assert json.loads(call("/api/studios")[0]) == [{"id":SOURCE, "name":"星河"}]
    call(f"/api/items?kind=home&studio={SOURCE}&limit=12")
    call("/api/items?kind=movies&studio=invalid", expected=400)
    call("/api/items?kind=movies&limit=500", expected=400)
    call("/api/items?kind=history")
    upcoming = json.loads(call("/api/items?kind=next")[0])["items"]
    assert len(upcoming) == 1 and upcoming[0]["episode"] == 2
    for k in ["home", "movies", "resume", "favorites"]:
        assert json.loads(call("/api/items?kind="+k)[0])["items"][0]["id"] == FILM
    call("/api/items?kind=episodes&parent=bad", expected=400)
    call(f"/api/favorites/{FILM}", True)
    call(f"/api/favorites/{FILM}", False)
    playback = json.loads(call(f"/api/play/{FILM}", {})[0])
    assert playback["sources"][0]["id"] == SOURCE
    assert playback["sources"][0]["audio"] == [
        {"codec":"eac3", "channels":6, "language":"eng", "label":"English 5.1", "default":True}
    ]
    call(f"/api/file/{FILM}/{USER}", expected=403)
    call(f"/api/file/{USER}/{SOURCE}", expected=404)
    buf, headers = call(stream, expected=206, Range="bytes=3-10")
    assert buf == video[3:11] and headers["Content-Range"] == f"bytes 3-10/{len(video)}"
    assert call(stream, method="HEAD")[1]["Content-Length"] == str(len(video))
    call("/internal/idle",expected=204)
    for event in ["start", "progress", "stop"]:
        call(f"/api/events/{FILM}", {"event": event, "source": SOURCE, "sid": playback["sid"],
                                     "position": 12.5, "paused": False}, 204)
        call("/internal/idle",expected=204 if event=="stop" else 409)
    assert events[-1]["PositionTicks"] == 125000000
    if worker:
        assert b"-->" in call(f"/api/sub/{FILM}/{SOURCE}/1")[0]
        call(f"/api/sub/{FILM}/{SOURCE}/2", expected=403)
        ass = root / "library/Movies/Test/test.ASS"
        ass.write_bytes(b"[Events]\n")
        assert call(f"/api/sub/{FILM}/{SOURCE}/3")[0] == ass.read_bytes()
        linked = root / "other.ass"
        os.link(ass, linked)
        call(f"/api/sub/{FILM}/{SOURCE}/3", expected=403)
        linked.unlink()
        ass.unlink()
        ass.symlink_to(ass.with_suffix(".srt"))
        call(f"/api/sub/{FILM}/{SOURCE}/3", expected=403)
        ass.unlink()
        torrent = (b"d4:infod6:lengthi12e4:name8:test.mp412:piece lengthi16384e6:pieces20:"
                   + b"0" * 20 + b"ee")
        plan = json.loads(call("/api/preview", {"source": base64.b64encode(torrent).decode()})[0])
        assert plan["size"] == 12 and "raw" not in plan
        confirm = {"preview": plan["preview"], "title": "Test", "target": "Movies", "authorized": False}
        call("/api/jobs", confirm, 400)
        call("/api/jobs", {**confirm, "title":"Large", "authorized": True}, 409)
        current = json.loads(call("/api/jobs")[0])
        assert current["jobs"] == [] and current["limits"]["down"] == 5120
        call("/api/limits", {"down": 0, "up": 20, "peers": 8}, 400)
        call("/api/limits", {"down": 768, "up": 128, "peers": 12})
        assert json.loads(call("/api/jobs")[0])["limits"]["down"] == 768
        call("/api/catalog", {"identifier": "../other"}, 400)
        call("/api/discover", {"kind": "movie", "id": "tt1234567/../"}, 400)
        call("/api/discover", {"kind": "series", "id": "tt1234567", "episode": 3}, 400)
        call("/api/preview", {"source": "ia-online:{}"}, 400)
        call("/api/browse", {"kind":"movie","sort":"rating","page":0}, 400)
        call("/api/poster/non-imdb", expected=400)
        call("/api/batch", [], 400)
        call("/api/labels", {"kind":"movie","ids":["tt1234567/other"]}, 400)
        call("/api/labels", {"kind":"movie","ids":[]}, 400)
        localized = json.loads(call("/api/labels", {"kind":"movie","ids":["tt1234567"] * 2})[0])
        assert localized == {"tt1234567":{"source":"TMDB","tmdb":77,"year":2025,"name":"星河","overview":"测试简介"}}
        call("/api/backdrop/invalid", expected=400)
        call("/api/browse", {"kind":"movie","sort":"hot","genre":"unknown","page":1}, 400)
        call("/api/discard/"+"a"*32, {"confirm":"missing"}, 409)
        assert not any((root / "incoming").iterdir())
        movie = root / "library/Movies/Test/test.mp4"
        playing = True
        call("/api/remove/"+FILM, {}, 409)
        playing = False
        def preview_delete():
            row = json.loads(call("/api/remove/"+FILM,{})[0])
            assert row["count"] == 2 and row["bytes"] > len(video)
            return "/api/trash/"+row["id"], {"confirm":row["title"]}
        endpoint, yes = preview_delete()
        call(endpoint, {"confirm":"wrong"}, 409)
        endpoint, yes = preview_delete()
        call(endpoint, yes)
        assert not movie.exists() and len(json.loads(call("/api/trash")[0])) == 1
        call(endpoint + "/restore", yes)
        assert movie.read_bytes() == video
        endpoint, yes = preview_delete()
        call(endpoint, yes)
        call(endpoint + "/purge", {"confirm":"wrong"}, 409)
        call(endpoint + "/purge", yes)
        assert json.loads(call("/api/trash")[0]) == [] and not movie.exists()
    else:
        call("/api/jobs", expected=403)
        call("/api/catalog", {"query":"demo"}, 403)
        call("/api/discover", {"kind":"movie", "query":"demo"}, 403)
        call("/api/browse", {"kind":"movie","sort":"rating","page":1}, 403)
        call("/api/batch", [], 403)
        call("/api/labels", {"kind":"movie","ids":["tt1234567"]}, 403)
        call("/api/backdrop/tt1234567", expected=403)
        call("/api/poster/tt1234567", expected=403)
        call("/api/limits", {"down": 768, "up": 128, "peers": 12}, 403)
    call("/api/session", expected=204, method="DELETE")
    call(stream, expected=401)
    print("Cinema integration checks passed", flush=True)


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    group = parser.add_mutually_exclusive_group(required=True)
    group.add_argument("--image")
    group.add_argument("--binary")
    parser.add_argument("--video", type=Path)
    parser.add_argument("--preview-port", type=int)
    args = parser.parse_args()
    video = args.video.read_bytes() if args.video else bytes(range(256)) * 32
    if args.preview_port:
        PASSWORD = os.environ["CINEMA_PREVIEW_PASSWORD"]
    addr = f"127.0.0.1:{args.preview_port or port()}"
    origin = "http://" + addr
    library = ThreadingHTTPServer(("127.0.0.1", 0), Library)
    threading.Thread(target=library.serve_forever, daemon=True).start()
    with tempfile.TemporaryDirectory() as tmp:
        root = Path(tmp)
        playing = False
        (root / "library/Movies/Test").mkdir(parents=True)
        (root / "library/Movies/Test/test.mp4").write_bytes(video)
        (root / "incoming").mkdir()
        (root / "library/Movies/Test/test.srt").write_text("1\n00:00:01,000 --> 00:00:12,000\n字幕测试\n", encoding="utf-8")
        config = dict(CINEMA_LISTEN=addr, CINEMA_ORIGIN=origin,
                      CINEMA_EXTRA_ORIGINS="http://localhost:8081, http://localhost:8082" if not args.preview_port else "",
                      CINEMA_JELLYFIN_URL=f"http://127.0.0.1:{library.server_port}")
        child = None
        if args.image:
            name = "cinema-ci-" + secrets.token_hex(4)
            cmd = ["docker", "run", "--rm", "--name", name, "--network", "host"]
            for k, v in config.items():
                cmd += ["-e", f"{k}={v}"]
            cmd.append(args.image)
        else:
            config.update(CINEMA_STATE_DIR=tmp, CINEMA_MEDIA_ROOT=tmp, CINEMA_INCOMING=str(root / "incoming"),
                          CINEMA_TRANSFER_SOCKET=tmp+"/transfer.sock", CINEMA_RESERVE_GIB="1000000000")
            cmd = [args.binary]
            child = subprocess.Popen([args.binary, "transfer"], env={**os.environ, **config})
        app = subprocess.Popen(cmd, env={**os.environ, **config})
        try:
            for _ in range(100):
                try:
                    with urlopen(origin + "/healthz", timeout=1):
                        break
                except OSError:
                    if app.poll() is not None:
                        raise
                    time.sleep(.1)
            if args.preview_port:
                time.sleep(600)
            else:
                test(origin, bool(child))
        finally:
            if args.image:
                subprocess.run(["docker", "stop", "-t", "2", name], check=False)
            else:
                app.terminate()
                child.terminate()
                child.wait(timeout=10)
            app.wait(timeout=15)
            library.shutdown()
