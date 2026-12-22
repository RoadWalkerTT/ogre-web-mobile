#!/usr/bin/env bash
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
IOS_DIR="${ROOT_DIR}/apps/mobile-shell/ios"
APP_BUNDLE="${IOS_DIR}/build/OgreDemoApp.app"
LIB_SIM="${IOS_DIR}/build/OgreMobile.xcframework/ios-arm64-simulator/libogre_mobile.a"
SCREENSHOT_OUT="${1:-/tmp/ogrewm_ios_sim.png}"

if [ ! -f "${LIB_SIM}" ]; then
  echo "==> Building iOS XCFramework first..."
  "${ROOT_DIR}/scripts/build-ios.sh"
fi

SDK_PATH="$(xcrun --sdk iphonesimulator --show-sdk-path)"
rm -rf "${APP_BUNDLE}"
mkdir -p "${APP_BUNDLE}"

echo "==> Compiling OgreDemoApp for iOS Simulator (arm64)..."
xcrun --sdk iphonesimulator swiftc \
  -target arm64-apple-ios15.0-simulator \
  -sdk "${SDK_PATH}" \
  -parse-as-library \
  -import-objc-header "${IOS_DIR}/OgreMobile.h" \
  "${IOS_DIR}/OgreMetalView.swift" \
  "${IOS_DIR}/OgreDemoApp/OgreDemoApp.swift" \
  "${LIB_SIM}" \
  -framework Metal \
  -framework QuartzCore \
  -framework UIKit \
  -framework SwiftUI \
  -framework Foundation \
  -framework CoreGraphics \
  -o "${APP_BUNDLE}/OgreDemoApp"

cat > "${APP_BUNDLE}/Info.plist" << 'EOF'
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleDevelopmentRegion</key>
  <string>en</string>
  <key>CFBundleExecutable</key>
  <string>OgreDemoApp</string>
  <key>CFBundleIdentifier</key>
  <string>org.ogrewm.demo</string>
  <key>CFBundleInfoDictionaryVersion</key>
  <string>6.0</string>
  <key>CFBundleName</key>
  <string>OgreDemoApp</string>
  <key>CFBundlePackageType</key>
  <string>APPL</string>
  <key>CFBundleShortVersionString</key>
  <string>0.1.0</string>
  <key>CFBundleVersion</key>
  <string>1</string>
  <key>LSRequiresIPhoneOS</key>
  <true/>
  <key>UILaunchScreen</key>
  <dict/>
</dict>
</plist>
EOF

codesign --force --sign - "${APP_BUNDLE}"

DEVICE_UDID="$(xcrun simctl list devices available | grep -E "iPhone (18|17) Pro \(" | head -n 1 | sed -E 's/.*\(([0-9A-F-]+)\).*/\1/')"
if [ -z "${DEVICE_UDID}" ]; then
  echo "Error: No available iPhone Simulator found." >&2
  exit 1
fi

echo "==> Booting iOS Simulator (${DEVICE_UDID})..."
xcrun simctl boot "${DEVICE_UDID}" 2>/dev/null || true
xcrun simctl bootstatus "${DEVICE_UDID}" -b

echo "==> Installing and launching org.ogrewm.demo..."
xcrun simctl terminate "${DEVICE_UDID}" org.ogrewm.demo 2>/dev/null || true
xcrun simctl install "${DEVICE_UDID}" "${APP_BUNDLE}"
xcrun simctl launch "${DEVICE_UDID}" org.ogrewm.demo
sleep 3

echo "==> Capturing iOS Simulator screenshot to ${SCREENSHOT_OUT}..."
xcrun simctl io "${DEVICE_UDID}" screenshot "${SCREENSHOT_OUT}"
ls -lh "${SCREENSHOT_OUT}"
