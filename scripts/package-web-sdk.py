#!/usr/bin/env python3
"""Build a self-contained SDK archive. Verify its runtime from the packed bytes."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import posixpath
import re
import subprocess
import sys
import tarfile
import tempfile

ROOT = Path(__file__).resolve().parents[1]
SDK = ROOT / "packages/sdk"
MANIFEST = "dist/runtime-manifest.json"
BACKENDS = ("wasm-webgpu", "wasm-webgl")
WASM_FILES = ("LICENSE", "package.json", "ogre_wasm.js", "ogre_wasm.d.ts",
              "ogre_wasm_bg.wasm", "ogre_wasm_bg.wasm.d.ts")
REQUIRED_FILES = {"LICENSE", "README.md", "package.json"} | {
    f"{backend}/{name}" for backend in BACKENDS for name in WASM_FILES
}
# Keep the public contract independent of package.json and its generated inventory.
# A valid file can still be the wrong module for an entry point.
REQUIRED_EXPORTS = {
    ".": "./dist/index",
    "./procedural": "./dist/procedural/index",
    "./adapters/react": "./dist/adapters/react",
    "./adapters/vue": "./dist/adapters/vue",
    "./worker": "./dist/worker/ogre-worker",
    "./worker-host": "./dist/worker/ogre-worker-host",
    "./xr": "./dist/xr/webxr-session",
    "./wasm-webgpu": "./wasm-webgpu/ogre_wasm",
    "./wasm-webgl": "./wasm-webgl/ogre_wasm",
}
# Match SDK module paths only, excluding test files, hidden paths and other output.
DIST_FILE = re.compile(r"dist/((?:[\w-]+/)*[\w-]+)\.(?:js|d\.ts)(?:\.map)?")


def require(ok, message):
    if not ok:
        raise ValueError(message)


def inventory(files):
    return {key: {"bytes": len(data), "sha256": hashlib.sha256(data).hexdigest()}
            for key, data in sorted(files.items()) if key != MANIFEST}


def runtime(files):
    paths = {"LICENSE"}
    for backend in BACKENDS:
        paths.update(backend + "/" + name for name in ("LICENSE", "ogre_wasm.js", "ogre_wasm_bg.wasm"))
    pending = ["dist/engine.js"]
    while pending:
        source = pending.pop()
        if source in paths:
            continue
        paths.add(source)
        for match in re.finditer(r"""(?:\bfrom\s*|\bimport\s*\(?\s*)["'](\.[^"']+)["']""",
                                 files[source].decode()):
            dep = posixpath.normpath(posixpath.join(posixpath.dirname(source), match[1]))
            require(dep.startswith("dist/") and dep.endswith(".js"), "Unexpected module import")
            pending.append(dep)
    require(paths <= files.keys(), "Incomplete runtime")
    return sorted(paths)


def manifest(files):
    meta = json.loads(files["package.json"])
    require(meta["name"] == "@ogre-wm/sdk" and meta["license"] == "MIT", "Unexpected SDK metadata")
    exports = meta.get("exports")
    require(isinstance(exports, dict) and REQUIRED_EXPORTS.keys() <= exports.keys(), "Missing SDK export")
    for name, entry in exports.items():
        require(isinstance(entry, dict), "Missing SDK export")
        for field, suffix in (("types", ".d.ts"), ("import", ".js")):
            target = entry.get(field)
            require(isinstance(target, str) and target.startswith("./") and target[2:] in files,
                    "Missing SDK export")
            require(target.endswith(suffix) and
                    (name not in REQUIRED_EXPORTS or target == REQUIRED_EXPORTS[name] + suffix),
                    "Incorrect SDK export")
    for key in ("LICENSE", "wasm-webgpu/LICENSE", "wasm-webgl/LICENSE"):
        require(b"MIT License" in files[key], "Missing licence")
    return {"schema": 1, "name": meta["name"], "version": meta["version"], "exports": meta["exports"],
            "sceneRuntime": runtime(files), "files": inventory(files)}


def verify(archive):
    files = {}
    with tarfile.open(archive, "r:gz") as tar:
        remaining = 48 * 1024 * 1024
        for item in tar:
            remaining -= item.size
            require(item.isfile() and item.name.startswith("package/") and remaining >= 0
                    and len(files) < 2048, "Invalid tar member")
            key = item.name[8:]
            require(re.fullmatch(r"[\w./-]+", key) and not {"", ".", ".."} & set(key.split("/"))
                    and key not in files, "Unsafe or duplicate SDK path")
            require(key in REQUIRED_FILES or key == MANIFEST or DIST_FILE.fullmatch(key),
                    "Unexpected SDK file")
            files[key] = tar.extractfile(item).read()
    require(REQUIRED_FILES <= files.keys(), "Incomplete runtime")
    info = manifest(files)
    require(json.loads(files[MANIFEST]) == info, "SDK manifest mismatch")
    for backend in BACKENDS:
        subprocess.run(["node", "-e", "new WebAssembly.Module(require('fs').readFileSync(0))"],
                       input=files[backend + "/ogre_wasm_bg.wasm"], check=True)
    subprocess.run([sys.executable, "-B", str(ROOT / "scripts/privacy-scan.py"), str(archive)], check=True)
    return info


def encode(value):
    return (json.dumps(value, indent=2, ensure_ascii=False) + "\n").encode()


def input_path(key):
    path = ROOT
    for part in (SDK / key).relative_to(ROOT).parts:
        path = path / part
        require(not path.is_symlink(), "Unexpected SDK symlink")
    return path


def build(output, release):
    # Only ship known wasm-pack outputs, even on a reused local build tree.
    files = {key: input_path(key).read_bytes() for key in sorted(REQUIRED_FILES)}
    for path in input_path("dist").rglob("*"):
        require(not path.is_symlink(), "Unexpected SDK symlink")
        key = path.relative_to(SDK).as_posix()
        match = DIST_FILE.fullmatch(key)
        # Exclude stale TypeScript output left by renamed source files.
        if match and path.is_file() and input_path("src/" + match[1] + ".ts").is_file():
            files[key] = path.read_bytes()
    meta = json.loads(files["package.json"])
    if release:
        require(os.environ.get("GITHUB_REF_NAME") == "v" + meta["version"], "SDK release tag mismatch")
    else:
        revision = hashlib.sha256(encode(inventory(files))).hexdigest()[:12]
        meta["version"] += "-local.b" + revision
    files["package.json"] = encode(meta)
    info = manifest(files)
    files[MANIFEST] = encode(info)
    output.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory() as folder:
        for key, data in files.items():
            dest = Path(folder) / key
            dest.parent.mkdir(parents=True, exist_ok=True)
            dest.write_bytes(data)
        subprocess.run(["npm", "pack", "--silent", "--ignore-scripts"], cwd=folder, check=True,
                       stdout=subprocess.DEVNULL)
        archive, = Path(folder).glob("*.tgz")
        require(verify(archive) == info, "Archive differs from SDK input")
        final = output / archive.name
        data = archive.read_bytes()
        if final.exists():
            require(final.read_bytes() == data, "Refusing to overwrite a different SDK archive")
        else:
            with final.open("xb") as stream:
                stream.write(data)
        return final


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--output", type=Path, default=ROOT / "target/web-sdk")
    mode = parser.add_mutually_exclusive_group()
    mode.add_argument("--release", action="store_true")
    mode.add_argument("--verify", type=Path)
    args = parser.parse_args()
    if args.verify:
        verify(args.verify)
        result = args.verify
    else:
        result = build(args.output, args.release)
    print("SHA256", hashlib.sha256(result.read_bytes()).hexdigest(), result.name)
