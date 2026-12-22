#!/usr/bin/env python3
"""End-to-end Playwright verification for OgreWM Web Playground (WebGPU + WebGL 2)."""

import subprocess
import sys
import time
from pathlib import Path
from playwright.sync_api import sync_playwright

ROOT_DIR = Path(__file__).resolve().parent.parent
DEMO_DIR = ROOT_DIR / "apps" / "web-demo"
OUT_DIR = Path(sys.argv[1]) if len(sys.argv) > 1 else Path("/tmp/ogrewm_web_e2e")
OUT_DIR.mkdir(parents=True, exist_ok=True)


def run_browser_check(url: str, label: str, interact: bool) -> dict:
    console_errors = []
    gpu_warnings = []
    page_errors = []
    with sync_playwright() as p:
        browser = p.chromium.launch(
            headless=True,
            channel="chrome",
            args=[
                "--enable-unsafe-webgpu",
                "--use-gl=angle",
                "--use-angle=metal",
                "--enable-webgl",
                "--ignore-gpu-blocklist",
            ],
        )
        page = browser.new_page(viewport={"width": 1280, "height": 800})

        def handle_console(msg):
            if msg.type == "error":
                console_errors.append(f"[{msg.type}] {msg.text}")
            elif msg.type == "warning" and (
                "WGSL" in msg.text
                or "Invalid " in msg.text
                or "GPUValidationError" in msg.text
            ):
                gpu_warnings.append(f"[{msg.type}] {msg.text}")

        page.on("console", handle_console)
        page.on("pageerror", lambda exc: page_errors.append(str(exc)))

        page.goto(url, wait_until="networkidle")
        page.wait_for_timeout(1800)

        initial_hud = page.locator("#hud-metrics").inner_text()
        page.screenshot(path=str(OUT_DIR / f"web_demo_{label}_initial.png"))

        after_hud = initial_hud
        after_status = page.locator("#status-msg").inner_text()

        if interact:
            page.click("#btn-grid-100")
            page.wait_for_timeout(250)
            page.click("#btn-dotscene")
            page.wait_for_timeout(250)
            page.click("#btn-particles")
            page.wait_for_timeout(250)
            page.click("#btn-anim-blend")
            page.wait_for_timeout(250)
            page.check("#opt-debug")
            page.wait_for_timeout(250)
            page.click("#btn-apply-mat")
            page.wait_for_timeout(250)
            page.select_option("#opt-env", "sunset")
            page.wait_for_timeout(350)
            # Trigger canvas raycast picking at viewport center
            page.mouse.click(640, 400)
            page.wait_for_timeout(350)

            after_hud = page.locator("#hud-metrics").inner_text()
            after_status = page.locator("#status-msg").inner_text()
            page.screenshot(path=str(OUT_DIR / f"web_demo_{label}_interactive.png"))

        browser.close()
        return {
            "label": label,
            "initial_hud": initial_hud,
            "after_hud": after_hud,
            "after_status": after_status,
            "console_errors": console_errors,
            "gpu_warnings": gpu_warnings,
            "page_errors": page_errors,
        }


def main() -> int:
    server = subprocess.Popen(
        ["npx", "vite", "preview", "--port", "4173", "--strictPort"],
        cwd=str(DEMO_DIR),
        stdout=subprocess.PIPE,
        stderr=subprocess.PIPE,
    )
    failed = False
    try:
        time.sleep(1.5)
        for url, label, interact in [
            ("http://localhost:4173/", "auto", True),
            ("http://localhost:4173/?backend=webgl2", "webgl2", False),
        ]:
            res = run_browser_check(url, label, interact)
            print(f"=== {res['label'].upper()} ===")
            print(res["initial_hud"])
            if interact:
                print("--- AFTER INTERACTIONS ---")
                print(res["after_hud"])
                print("STATUS:", res["after_status"])
            print("CONSOLE ERRORS:", res["console_errors"])
            print("GPU WARNINGS:", res["gpu_warnings"][:3])
            print("PAGE ERRORS:", res["page_errors"])
            if res["console_errors"] or res["gpu_warnings"] or res["page_errors"]:
                failed = True
    finally:
        server.terminate()
        try:
            server.wait(timeout=3)
        except subprocess.TimeoutExpired:
            server.kill()
    return 1 if failed else 0


if __name__ == "__main__":
    sys.exit(main())
