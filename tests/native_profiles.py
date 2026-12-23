"""Test synthetic client profiles against a disposable loopback Jellyfin library.
No media is saved. This does not exercise a device's decoder.
"""
import argparse
import json
import os
import uuid
from urllib.request import Request, urlopen

parser = argparse.ArgumentParser(description=__doc__)
parser.add_argument("--port", type=int, required=True)
args = parser.parse_args()
origin = f"http://127.0.0.1:{args.port}"
username = os.environ["CINEMA_FIXTURE_USER"]
password = os.environ["CINEMA_FIXTURE_PASSWORD"]


def call(path, payload=None, offset=None):
    headers = {"Authorization": auth, "Content-Type": "application/json"}
    if offset is not None:
        headers["Range"] = f"bytes={offset}-{offset + 1023}"
    req = Request(origin + path, headers=headers, data=json.dumps(payload).encode() if payload is not None else None)
    with urlopen(req, timeout=15) as res:
        if offset is not None:
            assert res.status == 206 and res.headers["Content-Range"].startswith(f"bytes {offset}-{offset+1023}/")
            assert len(res.read(1025)) == 1024
            return
        content = res.read()
        return json.loads(content) if content else None


profiles = {
    "Android phone": ("mkv,mp4,webm", "h264,hevc,vp9", "aac,ac3,eac3,dts,truehd,opus"),
    "Android tablet": ("mkv,mp4,webm", "h264,hevc,vp9,av1", "aac,ac3,eac3,dts,truehd,opus,flac"),
    "Android TV": ("mkv,mp4,webm", "hevc,h264,vp9", "aac,eac3,ac3,dts,opus"),
    "iPad limited profile": ("mp4,mov", "hevc,h264", "aac,alac")
}
for device, (containers, video, audio) in profiles.items():
    auth = f'MediaBrowser Client="Cinema QA", Version="1", Device="{device}", DeviceId="{uuid.uuid4().hex}"'
    session = call("/Users/AuthenticateByName", {"Username": username, "Pw": password})
    auth += ', Token="' + session["AccessToken"] + '"'
    try:
        user = session["User"]
        uid = user["Id"]
        for key in ("EnableAudioPlaybackTranscoding", "EnableVideoPlaybackTranscoding", "EnablePlaybackRemuxing"):
            assert user["Policy"][key] is False
        films = call("/Items?Recursive=true&IncludeItemTypes=Movie&UserId=" + uid)["Items"]
        matched = []
        for item in films:
            if item["Name"] not in ("Cinema AAC", "Cinema DTS", "Cinema TrueHD", "Cinema Dolby", "Test VP9"):
                continue
            iid = item["Id"]
            plan = call(f"/Items/{iid}/PlaybackInfo", {
                "UserId": uid, "EnableDirectPlay": True, "EnableDirectStream": False,
                # Client subtitles are handled separately, never request burn-in.
                "SubtitleStreamIndex": -1, "EnableTranscoding": False, "AutoOpenLiveStream": False,
                "MaxStreamingBitrate": 200000000,
                "DeviceProfile": {
                    "Name": device, "MaxStreamingBitrate": 200000000,
                    "DirectPlayProfiles": [{"Type": "Video", "Container": containers,
                                            "VideoCodec": video, "AudioCodec": audio}],
                    "TranscodingProfiles": [],
                }
            })
            for source in plan["MediaSources"]:
                assert not source.get("TranscodingUrl") and not source.get("SupportsTranscoding")
                if not source.get("SupportsDirectPlay"):
                    continue
                tracks = [t for t in source["MediaStreams"] if t["Type"] == "Audio"]
                assert tracks and (item["Name"] != "Cinema DTS" or len(tracks) == 2)
                path = f"/Videos/{iid}/stream?Static=true&MediaSourceId=" + source["Id"]
                for pos in (0, source["Size"] // 2):
                    call(path, offset=pos)
                matched.append(item["Name"])
        print(device, matched)
        expected = {"Cinema AAC"}
        if device.startswith("Android"):
            expected.update({"Cinema Dolby", "Cinema DTS", "Test VP9"})
            if device != "Android TV":
                expected.add("Cinema TrueHD")
        assert expected.issubset(matched), (device, expected, matched)
        if device.startswith("iPad"):
            assert "Cinema DTS" not in matched
    finally:
        call("/Sessions/Logout", {})
