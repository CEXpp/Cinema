"""No network or real accounts. Test the built discovery UI with synthetic responses."""
from pathlib import Path
from urllib.parse import urlparse
from playwright.sync_api import sync_playwright

ROOT = Path(__file__).resolve().parents[1] / "web" / "dist"
SCENE = dict(id="abc", title="Demo Title", code="DEMO-001", date="2025", tags=[],
             links=[], overview="Example", duration=120, cover=False, studio="Studio",
             cast=[dict(id="1", name="Creator")])
DISK = dict(available=2000, used=0, reserved=0, total=2000, reserve=0, free=2000)


def check(browser, width, vault):
    page = browser.new_page(viewport=dict(width=width, height=850))
    page.set_default_timeout(4500)
    calls, errors = [], []
    page.on("pageerror", lambda error: errors.append(error))

    def mock(route):
        req = route.request
        url = urlparse(req.url)
        if url.hostname != "localhost":
            return route.abort()
        if not url.path.startswith("/api/"):
            file = ROOT / (url.path.lstrip("/") or "index.html")
            return route.fulfill(path=file) if file.is_file() else route.abort()
        path = url.path[5:]
        calls.append((req.method, path))
        data = {
            "mode": {"private": vault},
            "session": dict(private=vault, name="Example", request=not vault, discover=vault, admin=False),
            "items": dict(items=[], total=0), "genres": [],
            "vault/scenes": dict(items=[SCENE], total=1, people=[]),
            "vault/jobs": dict(disk=DISK, jobs=[]),
            "vault/search": dict(items=[dict(hash="0"*40, title="Demo Title", seeds=1, size=500,
                                             source="Example")], unavailable=[]),
            "vault/preview": dict(files=[["demo.mp4", 500]], size=500, preview="preview", disk=DISK),
        }.get(path)
        if req.method == "POST" and path == "vault/jobs":
            assert req.post_data_json["authorized"] and req.post_data_json["preview"] == "preview"
        route.fulfill(json=data, status=200) if data else route.fulfill(status=404)

    def button(label):
        return page.get_by_role("button", name=label, exact=True)

    page.route("**/*", mock)
    page.goto("http://localhost/")
    button("发现" if vault else "点片").wait_for()
    assert button("点片" if vault else "发现").count() == 0
    if vault:
        button("发现").click()
        page.locator(".card").first.click()
        assert ("POST", "vault/search") not in calls
        button("查找资源").click()
        button("预览文件").wait_for()
        assert page.evaluate("document.documentElement.scrollWidth") <= width
        button("预览文件").click()
        assert button("确认下载").is_disabled()
        button("放弃预览").click()
        assert ("POST", "vault/jobs") not in calls
        button("预览文件").click()
        page.get_by_role("checkbox").check()
        button("确认下载").click()
        button("返回选片").wait_for()
        assert calls.count(("POST", "vault/jobs")) == 1
        assert not any(path in ("jobs", "preview", "batch") for _, path in calls)
    assert not errors, errors
    page.close()


if __name__ == "__main__":
    with sync_playwright() as p:
        with p.chromium.launch(channel="msedge", headless=True) as browser:
            check(browser, 390, True)
            check(browser, 1360, True)
            check(browser, 390, False)
    print("Discovery UI checks passed")
