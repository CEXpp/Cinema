"""Generate local signals for native_profiles.py and the browser audio checks."""
import argparse
from pathlib import Path
import subprocess

parser = argparse.ArgumentParser(description=__doc__)
parser.add_argument("folder", type=Path, help="A new folder for a disposable local test library")
directory = parser.parse_args().folder
directory.mkdir()
center = "aevalsrc=0|0|0.5*sin(2*PI*440*t)|0|0|0:s=48000:d=65:c=5.1(side)"


def make(name, video, audio, ext="mkv", extra=False):
    multichannel = audio in ("truehd", "dca", "eac3")
    signal = center if multichannel else "sine=frequency=600:sample_rate=48000:duration=65"
    output = directory / (name + "." + ext)
    cmd = ["ffmpeg", "-nostdin", "-loglevel", "error", "-n",
           "-f", "lavfi", "-i", "testsrc2=size=384x216:rate=24:duration=65",
           "-f", "lavfi", "-i", signal]
    if extra:
        cmd += ["-f", "lavfi", "-i", "sine=frequency=1000:sample_rate=48000:duration=65"]
    cmd += ["-map", "0:v", "-map", "1:a"]
    if extra:
        cmd += ["-map", "2:a", "-metadata:s:a:1", "language=zho", "-disposition:a:1", "0",
                "-disposition:a:0", "default", "-c:a:1", "aac"]
    cmd += ["-threads", "3", "-c:v", video, "-g", "36"]
    if video.startswith("libx26"):
        cmd += ["-preset", "ultrafast"]
    if video == "libx265":
        cmd += ["-pix_fmt", "yuv420p10le", "-x265-params", "log-level=error:pools=2"]
    if video == "libvpx-vp9":
        cmd += ["-deadline", "realtime", "-cpu-used", "6"]
    if audio == "dca":
        cmd += ["-b:a:0", "768k"]
    if audio == "eac3":
        cmd += ["-b:a:0", "448k"]
    cmd += ["-c:a:0", audio, "-ac:a:0", "6" if multichannel else "2",
            "-strict", "-2", "-metadata:s:a:0", "language=eng"]
    subprocess.run([*cmd, str(output)], check=True)
    output.with_suffix(".nfo").write_text(f"<movie><title>{name}</title></movie>", encoding="utf-8")


make("Cinema AAC", "libx264", "aac", "mp4")
make("Cinema DTS", "libx264", "dca", extra=True)
make("Cinema Dolby", "libx265", "eac3")
make("Cinema TrueHD", "libx264", "truehd")
make("Test VP9", "libvpx-vp9", "libopus", "webm")
