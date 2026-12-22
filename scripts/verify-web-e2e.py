#!/usr/bin/env python3
"""End-to-end Playwright verification for OgreWM Web Playground (WebGPU + WebGL 2)."""

import json
import struct
import subprocess
import sys
import time
import zlib
from pathlib import Path
from playwright.sync_api import sync_playwright

ROOT_DIR = Path(__file__).resolve().parent.parent
DEMO_DIR = ROOT_DIR / "apps" / "web-demo"
OUT_DIR = Path(sys.argv[1]) if len(sys.argv) > 1 else Path("/tmp/ogrewm_web_e2e")
OUT_DIR.mkdir(parents=True, exist_ok=True)


def _make_png_2x2(rgba: tuple[int, int, int, int]) -> bytes:
    """Encodes a valid 2x2 RGBA PNG without external imaging dependencies."""
    def chunk(tag: bytes, data: bytes) -> bytes:
        crc = zlib.crc32(tag + data) & 0xFFFFFFFF
        return struct.pack(">I", len(data)) + tag + data + struct.pack(">I", crc)

    row = b"\x00" + bytes(rgba) * 2
    raw = row * 2
    ihdr = struct.pack(">IIBBBBB", 2, 2, 8, 6, 0, 0, 0)
    return (
        b"\x89PNG\r\n\x1a\n"
        + chunk(b"IHDR", ihdr)
        + chunk(b"IDAT", zlib.compress(raw))
        + chunk(b"IEND", b"")
    )


def _write_stress_clearcoat_glb(dest: Path) -> Path:
    """Builds a real `.glb` with embedded PNG Albedo (sRGB) + Normal (Linear) + KHR_materials_clearcoat."""
    positions = struct.pack("<9f", 0.0, 1.5, 0.0, -0.6, 0.4, 0.0, 0.6, 0.4, 0.0)
    uvs = struct.pack("<6f", 0.5, 0.0, 0.0, 1.0, 1.0, 1.0)
    albedo_png = _make_png_2x2((230, 48, 72, 255))
    normal_png = _make_png_2x2((128, 128, 255, 255))

    bin_buf = bytearray(positions)
    uv_off = len(bin_buf)
    bin_buf.extend(uvs)
    albedo_off = len(bin_buf)
    bin_buf.extend(albedo_png)
    normal_off = len(bin_buf)
    bin_buf.extend(normal_png)
    while len(bin_buf) % 4 != 0:
        bin_buf.append(0)

    gltf_doc = {
        "asset": {"version": "2.0"},
        "extensionsUsed": ["KHR_materials_clearcoat"],
        "scene": 0,
        "scenes": [{"nodes": [0]}],
        "nodes": [{"name": "StressClearcoatAsset", "mesh": 0, "translation": [2.2, 0.0, 0.4]}],
        "images": [
            {"name": "CrimsonAlbedo", "mimeType": "image/png", "bufferView": 2},
            {"name": "FlatNormal", "mimeType": "image/png", "bufferView": 3},
        ],
        "textures": [{"source": 0}, {"source": 1}],
        "materials": [
            {
                "name": "CrimsonClearcoat",
                "doubleSided": True,
                "pbrMetallicRoughness": {
                    "baseColorTexture": {"index": 0},
                    "metallicFactor": 0.3,
                    "roughnessFactor": 0.25,
                },
                "normalTexture": {"index": 1},
                "extensions": {
                    "KHR_materials_clearcoat": {
                        "clearcoatFactor": 0.95,
                        "clearcoatRoughnessFactor": 0.08,
                    }
                },
            }
        ],
        "meshes": [
            {
                "name": "ClearcoatBanner",
                "primitives": [{"attributes": {"POSITION": 0, "TEXCOORD_0": 1}, "material": 0}],
            }
        ],
        "buffers": [{"byteLength": len(bin_buf)}],
        "bufferViews": [
            {"buffer": 0, "byteOffset": 0, "byteLength": len(positions)},
            {"buffer": 0, "byteOffset": uv_off, "byteLength": len(uvs)},
            {"buffer": 0, "byteOffset": albedo_off, "byteLength": len(albedo_png)},
            {"buffer": 0, "byteOffset": normal_off, "byteLength": len(normal_png)},
        ],
        "accessors": [
            {
                "bufferView": 0,
                "componentType": 5126,
                "count": 3,
                "type": "VEC3",
                "min": [-0.6, 0.4, 0.0],
                "max": [0.6, 1.5, 0.0],
            },
            {"bufferView": 1, "componentType": 5126, "count": 3, "type": "VEC2"},
        ],
    }
    json_bytes = bytearray(json.dumps(gltf_doc, separators=(",", ":")).encode("utf-8"))
    while len(json_bytes) % 4 != 0:
        json_bytes.append(0x20)

    total = 12 + 8 + len(json_bytes) + 8 + len(bin_buf)
    glb = bytearray()
    glb.extend(b"glTF")
    glb.extend(struct.pack("<II", 2, total))
    glb.extend(struct.pack("<II", len(json_bytes), 0x4E4F534A))
    glb.extend(json_bytes)
    glb.extend(struct.pack("<II", len(bin_buf), 0x004E4942))
    glb.extend(bin_buf)
    dest.write_bytes(glb)
    return dest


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
        glb_status = ""
        offscreen_ok = bool(
            page.evaluate(
                "typeof HTMLCanvasElement !== 'undefined' && typeof HTMLCanvasElement.prototype.transferControlToOffscreen === 'function' && typeof Worker !== 'undefined'"
            )
        )

        if interact:
            glb_path = _write_stress_clearcoat_glb(OUT_DIR / "stress_clearcoat.glb")
            page.set_input_files("#file-glb", str(glb_path))
            page.wait_for_timeout(450)
            glb_status = page.locator("#status-msg").inner_text()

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
            "glb_status": glb_status,
            "after_status": after_status,
            "offscreen_ok": offscreen_ok,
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
                print("GLB LOAD:", res["glb_status"])
                print("OFFSCREEN WORKER API:", res["offscreen_ok"])
                print(res["after_hud"])
                print("STATUS:", res["after_status"])
                if "meshes + textures" not in res["glb_status"] or not res["offscreen_ok"]:
                    failed = True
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
