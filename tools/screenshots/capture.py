"""Creates the README screenshots and the banner (GitHub social preview) in docs/assets.

    pip install playwright pillow
    python tools/screenshots/capture.py [--out DIR]

Needs Google Chrome and `npm install`. Starts its own dev server and stops it again.
"""

import argparse
import subprocess
import tempfile
import time
import urllib.request
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

from PIL import Image
from playwright.sync_api import sync_playwright

HERE = Path(__file__).resolve().parent
REPO = HERE.parent.parent
PORT = 5199
URL = f"http://localhost:{PORT}/"
BANNER = "github_social_preview_1280x640"


def wait_for_server(server):
    for _ in range(120):
        if server.poll() is not None:
            raise SystemExit(f"The dev server did not start. Is port {PORT} in use?")
        try:
            urllib.request.urlopen(URL, timeout=5).close()
            return
        except OSError:
            time.sleep(0.25)
    raise SystemExit("The dev server did not answer.")


def capture(theme, shots):
    errors = []
    with sync_playwright() as p:
        browser = p.chromium.launch(channel="chrome")

        def open_app(query=""):
            context = browser.new_context(
                viewport={"width": 1000, "height": 700},
                device_scale_factor=2,
                color_scheme=theme,
                locale="en-US",
                timezone_id="UTC",
            )
            context.set_default_timeout(15000)
            context.add_init_script(path=HERE / "demo-data.js")
            page = context.new_page()
            page.on("pageerror", lambda error: errors.append(str(error)))
            page.goto(URL + query, timeout=45000)
            return page

        def shoot(page, name):
            page.mouse.move(999, 699)
            page.evaluate("document.activeElement?.blur()")
            page.evaluate("document.fonts.ready.then(() => true)")
            page.wait_for_timeout(700)  # transitions
            page.screenshot(path=shots / f"{name}.png")

        page = open_app()
        page.get_by_text("D:\\Scanner").first.wait_for()
        shoot(page, f"sync-{theme}")
        page.get_by_test_id("account-page-activity").click()
        page.get_by_text("Electricity").first.wait_for()
        shoot(page, f"activity-{theme}")
        page.get_by_test_id("nav-settings").click()
        page.get_by_test_id("settings").wait_for()
        shoot(page, f"settings-{theme}")

        page = open_app("?accounts=none")
        page.fill("#instance-url", "paperless.example.com")
        page.keyboard.press("Enter")
        page.fill("#username", "anna")
        page.fill("#password", "correct horse")
        shoot(page, f"connect-{theme}")

        if theme == "light":
            page = open_app("?problems=none")
            page.get_by_text("D:\\Scanner").first.wait_for()
            shoot(page, "window")
            page = browser.new_page(viewport={"width": 1280, "height": 640}, device_scale_factor=2)
            page.goto((HERE / "banner.html").as_uri())
            page.evaluate(
                "src => { const image = document.getElementById('window'); image.src = src; return image.decode(); }",
                (shots / "window.png").as_uri(),
            )
            shoot(page, BANNER)
        browser.close()
    if errors:
        raise SystemExit(f"Errors in the page ({theme}): {errors}")


def main():
    parser = argparse.ArgumentParser(description="Creates the README screenshots and the banner.")
    parser.add_argument("--out", type=Path, default=REPO / "docs" / "assets")
    out = parser.parse_args().out
    out.mkdir(parents=True, exist_ok=True)

    vite = REPO / "node_modules" / "vite" / "bin" / "vite.js"
    server = subprocess.Popen(
        ["node", str(vite), "dev", "--port", str(PORT), "--strictPort"], cwd=REPO, stdout=subprocess.DEVNULL
    )
    try:
        wait_for_server(server)
        with tempfile.TemporaryDirectory() as folder:
            shots = Path(folder)
            with ThreadPoolExecutor(2) as pool:
                list(pool.map(lambda theme: capture(theme, shots), ("light", "dark")))
            # Only now, so that a failed run leaves the old images alone.
            for shot in sorted(shots.glob("*.png")):
                if shot.stem == "window":
                    continue
                with Image.open(shot) as image:
                    image.convert("RGB").save(out / shot.name, optimize=True)
                print(out / shot.name)
    finally:
        server.terminate()
        server.wait()


if __name__ == "__main__":
    main()
