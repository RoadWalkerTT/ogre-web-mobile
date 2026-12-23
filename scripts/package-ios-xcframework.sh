#!/usr/bin/env bash
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
BUILD_DIR="${ROOT_DIR}/apps/mobile-shell/ios/build"
XCFRAMEWORK_DIR="${BUILD_DIR}/OgreMobile.xcframework"
OUT_ZIP="${1:-${ROOT_DIR}/OgreMobile.xcframework.zip}"

if [[ ! -d "${XCFRAMEWORK_DIR}" ]]; then
  echo "Error: ${XCFRAMEWORK_DIR} not found. Run ./scripts/build-ios.sh first." >&2
  exit 1
fi

rm -f "${OUT_ZIP}" "${OUT_ZIP}.sha256"

# Deterministic root-aligned ZIP: fixed order, timestamp, permissions, no
# machine-specific ZIP metadata. Reject symlinks and unexpected entry types.
python3 - "${XCFRAMEWORK_DIR}" "${OUT_ZIP}" <<'PYZIP'
from pathlib import Path
import stat, sys, zipfile
src=Path(sys.argv[1]); dst=Path(sys.argv[2])
with zipfile.ZipFile(dst,"w",compression=zipfile.ZIP_DEFLATED,compresslevel=9) as z:
    for p in sorted(src.rglob("*")):
        if p.is_symlink():
            raise SystemExit("XCFramework symlink not supported")
        if p.is_dir(): continue
        if not p.is_file(): raise SystemExit("XCFramework unsupported entry")
        name=(Path(src.name)/p.relative_to(src)).as_posix()
        info=zipfile.ZipInfo(name,date_time=(1980,1,1,0,0,0))
        info.create_system=3
        info.external_attr=(stat.S_IFREG | (0o755 if p.stat().st_mode & 0o111 else 0o644)) << 16
        info.compress_type=zipfile.ZIP_DEFLATED
        with p.open("rb") as f, z.open(info,"w") as out:
            import shutil
            shutil.copyfileobj(f,out)
    if src.name+"/Info.plist" not in z.namelist():
        raise SystemExit("XCFramework root Info.plist missing")
PYZIP

# Scan actual packaged bytes before the artifact can be uploaded.
python3 "${ROOT_DIR}/scripts/privacy-scan.py" "${OUT_ZIP}"

if command -v swift >/dev/null 2>&1; then
  CHECKSUM="$(swift package compute-checksum "${OUT_ZIP}")"
else
  CHECKSUM="$(shasum -a 256 "${OUT_ZIP}" | awk '{print $1}')"
fi

echo "${CHECKSUM}  $(basename "${OUT_ZIP}")" > "${OUT_ZIP}.sha256"
echo "Packaged SwiftPM XCFramework: ${OUT_ZIP}"
echo "SwiftPM SHA-256 checksum:     ${CHECKSUM}"
