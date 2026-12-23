"""Optional browser regression against the loopback fixture in integration.py.
Start it with --preview-port and the synthetic MKV described below. Requires Playwright
and Chrome or Edge. Use an ephemeral CINEMA_PREVIEW_PASSWORD for the fixture only.

ffmpeg -f lavfi -i testsrc2=s=640x360:r=24:d=72 -f lavfi -i \
  'aevalsrc=0|0|0.5*sin(2*PI*440*t)|0|0|0:s=48000:d=72:c=5.1(side)' \
  -c:v libx265 -pix_fmt yuv420p10le -g 96 -preset ultrafast -c:a eac3 -b:a 768k audio-test.mkv
"""
import argparse
import os

from playwright.sync_api import sync_playwright

parser = argparse.ArgumentParser()
parser.add_argument("--port", type=int, required=True)
parser.add_argument("--channel", choices=["chrome", "msedge"], default="chrome")
args = parser.parse_args()

with sync_playwright() as playwright:
    browser = playwright.chromium.launch(channel=args.channel, headless=True)
    page = browser.new_page()
    page.goto(f"http://127.0.0.1:{args.port}/")
    page.locator("input[name=username]").fill("viewer")
    page.locator("input[name=password]").fill(os.environ["CINEMA_PREVIEW_PASSWORD"])
    page.get_by_text("进入影院").click()
    page.locator("nav").get_by_role("button", name="电影", exact=True).click()
    page.locator(".tile").first.click()
    page.get_by_role("button", name="从头播放").click()
    video = page.locator("video")

    def playing_after(position):
        for _ in range(90):
            if video.evaluate("(v, t) => !v.paused && v.currentTime > t && v.readyState >= 2", position):
                return
            page.wait_for_timeout(200)
        raise AssertionError("Playback stalled")

    playing_after(1)
    # Exercise the local decoder even if this OS has native Dolby support.
    if not video.evaluate("v => v.currentSrc.startsWith('blob:')"):
        page.get_by_role("button", name="播放设置").click()
        page.get_by_label("声音输出").select_option("local")
        playing_after(2)
    assert video.evaluate("v => v.currentSrc.startsWith('blob:')")
    video.evaluate("""async v => {
        const ctx = new AudioContext();
        const meter = window.meter = ctx.createAnalyser();
        ctx.createMediaElementSource(v).connect(meter).connect(ctx.destination);
        await ctx.resume();
    }""")

    def peak():
        page.wait_for_timeout(400)
        return page.evaluate("""() => {
            const samples = new Float32Array(2048);
            meter.getFloatTimeDomainData(samples);
            return Math.max(...samples.map(Math.abs));
        }""")

    assert peak() > 0.05, "Missing center channel"
    video.evaluate("v => { v.muted = true; }")
    assert peak() < 0.0001
    video.evaluate("v => { v.muted = false; v.playbackRate = 1.25; v.currentTime = 51; }")
    playing_after(52)
    assert peak() > 0.05, "Missing audio after forward seek"
    video.evaluate("v => { v.currentTime = 4; }")
    playing_after(5)
    assert peak() > 0.05, "Missing audio after backward seek"
    page.get_by_role("button", name="返回片库").click()
    video.wait_for(state="detached")
    browser.close()
    print("Dolby center channel, mute, speed and seeking passed")
