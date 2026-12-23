"""Optional decoder regressions against Cinema connected to the loopback codec fixtures."""
import argparse
import os
import re

from playwright.sync_api import sync_playwright

parser = argparse.ArgumentParser(description=__doc__)
parser.add_argument("--port", required=True, type=int)
parser.add_argument("--channel", choices=["chrome", "msedge"], default="chrome")
args = parser.parse_args()


def button(name):
    return page.get_by_role("button", name=name, exact=True)


def check_signal(frequency, start=0):
    page.wait_for_function("""start => {
        const v = document.querySelector("video");
        return v && v.currentTime > start + .4 && v.videoWidth && v.webkitDecodedFrameCount > 2;
    }""", arg=start)
    actual = video.evaluate("""async v => {
        const ctx = new AudioContext(), meter = ctx.createAnalyser();
        ctx.createMediaElementSource(v).connect(meter).connect(ctx.destination);
        await ctx.resume();
        try {
            const time = new Float32Array(meter.fftSize);
            const freq = new Uint8Array(meter.frequencyBinCount);
            for (let i = 0; i < 30; i++) {
                await new Promise(r => setTimeout(r, 80));
                meter.getFloatTimeDomainData(time);
                meter.getByteFrequencyData(freq);
                const bin = freq.indexOf(Math.max(...freq));
                if (Math.max(...time.map(Math.abs)) > .01 && bin > 0)
                    return ctx.sampleRate * bin / meter.fftSize;
            }
            return 0;
        } finally { await ctx.close() }
    }""")
    assert abs(actual - frequency) < 30, (frequency, actual)
    assert not page.locator(".video-error").count()
    print(title, frequency, round(actual))


with sync_playwright() as playwright:
    browser = playwright.chromium.launch(channel=args.channel)
    page = browser.new_page()
    page.set_default_timeout(22000)
    page.route("**/api/events/**", lambda route: route.fulfill(status=204))
    page.goto(f"http://127.0.0.1:{args.port}/")
    page.locator("input[name=username]").fill(os.environ["CINEMA_FIXTURE_USER"])
    page.locator("input[name=password]").fill(os.environ["CINEMA_FIXTURE_PASSWORD"])
    page.get_by_text("进入影院").click()
    page.locator("nav").get_by_role("button", name="电影", exact=True).click()
    video = page.locator("video")
    for title in ("Cinema AAC", "Cinema DTS", "Cinema Dolby", "Cinema TrueHD", "Test VP9"):
        page.locator(".tile").filter(has=page.get_by_text(title, exact=True)).first.click()
        page.get_by_role("button", name=re.compile("^从头播放|^立即播放")).first.click()
        check_signal(600 if title in ("Cinema AAC", "Test VP9") else 440)
        if title in ("Cinema DTS", "Cinema Dolby"):
            video.evaluate("v => { v.pause(); v.currentTime = 13; }")
            page.wait_for_function("() => !document.querySelector('video').seeking")
            page.mouse.move(120, 170)
            button("播放设置").click()
            old = video.element_handle()
            if title == "Cinema DTS":
                page.get_by_label("音轨", exact=True).select_option("1")
            else:
                page.get_by_label("声音输出").select_option("video")
            old.wait_for_element_state("hidden")
            page.wait_for_function("() => document.querySelector('video')?.readyState >= 2")
            assert video.evaluate("v => v.paused && Math.abs(v.currentTime - 13) < .3")
            video.evaluate("v => v.play()")
            check_signal(1000 if title == "Cinema DTS" else 440, 13)
        page.mouse.move(130, 180)
        button("返回片库").click()
        video.wait_for(state="detached")
        page.keyboard.press("Escape")
    page.evaluate("fetch('/api/session', { method:'DELETE' })")
    browser.close()
