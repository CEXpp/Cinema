"""Optional end-to-end tests for managed playback against integration.py --preview-port.
Use a 375-second, two-second GOP synthetic H.264/E-AC-3 MKV followed by an H.264/AAC
MP4 in another fixture on the next port. Neither server accesses a real library.
"""
import argparse
import os

from playwright.sync_api import sync_playwright


def run(browser, port, codec, device=None):
    page = browser.new_page(viewport={"width": 390, "height": 844},
                            user_agent=device, has_touch=device == "Android Mobile")
    if device is None:
        # This test covers the full desktop budget even on low-memory CI hosts.
        page.add_init_script("""Object.defineProperties(navigator,{
            deviceMemory:{get:()=>8},hardwareConcurrency:{get:()=>8}
        })""")
    page.set_default_timeout(27000)
    page.on("pageerror", lambda e: print(str(e)[:130]))
    page.on("console", lambda m: print(m.text[:165]) if "Local playback" in m.text else None)

    def metadata(route):
        response = route.fetch()
        data = response.json()
        data["item"]["duration"] = 360 if device else 375
        data["sources"][0]["audio"][0]["codec"] = codec
        data["sources"][0]["container"] = "mkv" if codec == "eac3" else "mp4"
        route.fulfill(response=response, json=data)

    page.route("**/api/play/**", metadata)
    page.route("**/api/events/**", lambda route: route.fulfill(status=204))
    page.goto(f"http://127.0.0.1:{port}/")
    page.locator("input[name=username]").fill("viewer")
    page.locator("input[name=password]").fill(os.environ["CINEMA_PREVIEW_PASSWORD"])
    page.get_by_text("进入影院").click()
    page.locator("nav").get_by_role("button", name="电影", exact=True).click()
    page.locator(".tile").first.click()
    page.get_by_role("button", name="从头播放").click()
    video = page.locator("video")
    page.wait_for_function("() => document.querySelector('video')?.currentTime > .3")
    assert not page.locator(".stream-stats").count()
    video.evaluate("v => v.pause()")
    page.get_by_role("button", name="播放设置").click()
    stats = page.locator(".stream-stats")
    assert stats.evaluate("s => s.scrollWidth <= s.clientWidth + 1")
    assert video.evaluate("v => v.currentSrc.startsWith('blob:')")
    values = stats.locator("dd")
    assert values.nth(0).inner_text().endswith("MB/s")
    assert values.nth(2).inner_text().endswith("Mbps")
    rate = page.get_by_label("播放速度")
    for factor in ("1", "2", "1.25", "1"):
        rate.select_option(factor)
        assert stats.locator("dt").nth(1).inner_text() == f"{factor}× 预计所需"
        required = values.nth(1).inner_text()
        assert required.endswith("MB/s")
        expected = float(values.nth(2).inner_text().split()[0]) * float(factor) / 8
        # The displayed average is rounded to 0.1 Mbps, the estimate to 0.01 MB/s.
        assert abs(float(required.split()[0]) - expected) < .018
        assert video.evaluate("v => v.playbackRate") == float(factor)
    for _ in range(36):
        page.wait_for_timeout(850)
        if page.locator(".video-error").count():
            raise AssertionError(page.locator(".video-error").inner_text())
        if device and "设备保护" in stats.inner_text():
            break
        if stats.locator("progress").evaluate("p => p.value") >= 299:
            break
    print(codec, stats.inner_text().replace("\n", " "))
    if device:
        assert "设备保护" in stats.inner_text()
        limit = 120 if device == "Android TV" else 230
        seconds = stats.locator("progress").evaluate("p => p.value")
        assert 30 < seconds < limit, (device, seconds)
        assert video.evaluate("v => v.buffered.end(0) < 15")
        page.get_by_role("button", name="返回片库").click()
        video.wait_for(state="detached")
        print(device, "device budget applied")
        page.close()
        return
    assert stats.locator("progress").evaluate("p => p.value >= 299")
    assert video.evaluate("v => v.buffered.end(0) < 60 && v.paused")
    # Simulate loss of connectivity. Already fetched fragments must still work.
    page.context.set_offline(True)
    video.evaluate("v => { v.currentTime=210; v.play().catch(()=>{}) }")
    page.wait_for_function("""() => {
        const v=document.querySelector('video');
        return !v.seeking && v.currentTime>211 && v.webkitAudioDecodedByteCount>0;
    }""")
    page.context.set_offline(False)
    page.wait_for_function("() => document.querySelector('progress')?.value > 135")
    video.evaluate("v => v.currentTime=4")
    page.wait_for_function("""() => {
        const v=document.querySelector('video');
        return !v.seeking && v.currentTime>5 && v.currentTime<16;
    }""")
    page.get_by_role("button", name="播放设置").click()
    assert not stats.count()
    page.get_by_role("button", name="返回片库").click()
    video.wait_for(state="detached")
    page.close()
    print(codec, "prefetch, offline seek, refill, rewind and exit passed")


parser = argparse.ArgumentParser(description=__doc__)
parser.add_argument("--port", type=int, required=True)
parser.add_argument("--compact-port", type=int)
parser.add_argument("--channel", choices=["chrome", "msedge"], default="chrome")
args = parser.parse_args()
with sync_playwright() as p:
    b = p.chromium.launch(channel=args.channel)
    for i, audio in enumerate(("eac3", "aac")):
        run(b, args.port+i, audio)
    if args.compact_port:
        for device in ("Android Mobile", "Android TV"):
            run(b, args.compact_port, "aac", device)
    b.close()
