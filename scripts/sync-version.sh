#!/usr/bin/env bash
set -euo pipefail

if [[ $# -lt 1 ]]; then
  echo "Usage: $0 <semver>  (e.g. $0 0.7.0)"
  exit 1
fi

VERSION="$1"
if [[ ! "$VERSION" =~ ^([0-9]+)\.([0-9]+)\.([0-9]+)$ ]]; then
  echo "Error: version must follow MAJOR.MINOR.PATCH (got '$VERSION')"
  exit 1
fi

MAJOR="${BASH_REMATCH[1]}"
MINOR="${BASH_REMATCH[2]}"
PATCH="${BASH_REMATCH[3]}"
VERSION_CODE=$((MAJOR * 10000 + MINOR * 100 + PATCH))

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"

python3 - "$ROOT_DIR" "$VERSION" "$VERSION_CODE" <<'PY'
import json
import re
import sys
from pathlib import Path

root = Path(sys.argv[1])
version = sys.argv[2]
version_code = int(sys.argv[3])

# 1. Cargo.toml [workspace.package] version
cargo_path = root / "Cargo.toml"
cargo_text = cargo_path.read_text(encoding="utf-8")
cargo_updated, count = re.subn(
    r'(\[workspace\.package\]\nversion = ")([^"]+)(")',
    rf'\g<1>{version}\g<3>',
    cargo_text,
    count=1,
)
if count != 1:
    raise SystemExit("Failed to update [workspace.package] version in Cargo.toml")
cargo_path.write_text(cargo_updated, encoding="utf-8")

# 1b. Workspace internal crate path+version dependencies
for p in (root / "crates").glob("*/Cargo.toml"):
    text = p.read_text(encoding="utf-8")
    text = re.sub(
        r'(ogre-(?:core|assets|render) = \{ version = ")([^"]+)(", path = "\.\./ogre-(?:core|assets|render)"(?=,| \}))',
        rf'\g<1>{version}\g<3>',
        text,
    )
    p.write_text(text, encoding="utf-8")

# Local workspace records have no registry source. Preserve third-party pins.
lock = root / "Cargo.lock"
locked = re.sub(
    r'(\[\[package\]\]\nname = "ogre-[\w-]+"\nversion = ")[^"]+(")(?!\nsource = )',
    rf'\g<1>{version}\g<2>',
    lock.read_text(encoding="utf-8"),
)
lock.write_text(locked, encoding="utf-8")

# 2. package.json files
for rel in ("package.json", "packages/sdk/package.json", "apps/web-demo/package.json"):
    p = root / rel
    data = json.loads(p.read_text(encoding="utf-8"))
    data["version"] = version
    if isinstance(data.get("dependencies"), dict) and "@ogre-wm/sdk" in data["dependencies"]:
        data["dependencies"]["@ogre-wm/sdk"] = version
    p.write_text(json.dumps(data, indent=2) + "\n", encoding="utf-8")

# Update only workspace entries. A third-party package may have the same version.
npm_lock = root / "package-lock.json"
data = json.loads(npm_lock.read_text(encoding="utf-8"))
data["version"] = version
for name in ("", "packages/sdk", "apps/web-demo"):
    data["packages"][name]["version"] = version
data["packages"]["apps/web-demo"]["dependencies"]["@ogre-wm/sdk"] = version
npm_lock.write_text(json.dumps(data, indent=2, ensure_ascii=False) + "\n", encoding="utf-8")

# 3. Android app/build.gradle.kts & ogre-sdk/build.gradle.kts
gradle_path = root / "apps/mobile-shell/android/app/build.gradle.kts"
gradle_text = gradle_path.read_text(encoding="utf-8")
gradle_text = re.sub(r'versionCode = \d+', f'versionCode = {version_code}', gradle_text, count=1)
gradle_text = re.sub(r'versionName = "[^"]+"', f'versionName = "{version}"', gradle_text, count=1)
gradle_path.write_text(gradle_text, encoding="utf-8")

sdk_gradle_path = root / "apps/mobile-shell/android/ogre-sdk/build.gradle.kts"
sdk_gradle_text = sdk_gradle_path.read_text(encoding="utf-8")
sdk_gradle_text = re.sub(r'(artifactId = "ogre-sdk"\n\s*version = ")([^"]+)(")', rf'\g<1>{version}\g<3>', sdk_gradle_text, count=1)
sdk_gradle_path.write_text(sdk_gradle_text, encoding="utf-8")

print(f"Synchronized OgreWM workspace version to {version} (Android versionCode={version_code}).")
PY
