#!/usr/bin/env bash
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
ANDROID_DIR="${ROOT_DIR}/apps/mobile-shell/android"
APK_PATH="${ANDROID_DIR}/app/build/outputs/apk/debug/app-debug.apk"
EMULATOR_BIN="${HOME}/Library/Android/sdk/emulator/emulator"
ADB_BIN="${HOME}/Library/Android/sdk/platform-tools/adb"
AVD_NAME="${OGRE_AVD_NAME:-APK_Probe_20G}"
SCREENSHOT_OUT="${1:-/tmp/ogrewm_android_emu.png}"
SHUTDOWN_AFTER="${2:-1}"

if [ ! -f "${APK_PATH}" ]; then
  echo "==> Building Android Debug APK first..."
  export JAVA_HOME="${JAVA_HOME:-/opt/homebrew/opt/openjdk@17/libexec/openjdk.jdk/Contents/Home}"
  export PATH="${JAVA_HOME}/bin:${PATH}"
  "${ROOT_DIR}/scripts/build-android.sh"
  (cd "${ANDROID_DIR}" && ./gradlew assembleDebug --no-daemon)
fi

EMU_PID=""
cleanup() {
  if [ "${SHUTDOWN_AFTER}" = "1" ] && [ -n "${EMU_PID}" ]; then
    echo "==> Shutting down Android Emulator..."
    "${ADB_BIN}" emu kill >/dev/null 2>&1 || true
    sleep 2
    kill "${EMU_PID}" >/dev/null 2>&1 || true
  fi
}
trap cleanup EXIT

if ! "${ADB_BIN}" devices | grep -q "emulator-"; then
  echo "==> Booting Android Emulator (${AVD_NAME})..."
  "${EMULATOR_BIN}" -avd "${AVD_NAME}" -no-window -no-audio -no-boot-anim -gpu host >/tmp/ogrewm_android_emu.log 2>&1 &
  EMU_PID=$!
fi

echo "==> Waiting for Android device boot_completed..."
"${ADB_BIN}" wait-for-device
for _ in $(seq 1 90); do
  if [ "$("${ADB_BIN}" shell getprop sys.boot_completed 2>/dev/null | tr -d '\r')" = "1" ]; then
    break
  fi
  sleep 2
done
sleep 3

echo "==> Installing ${APK_PATH}..."
"${ADB_BIN}" logcat -c
"${ADB_BIN}" install -r "${APK_PATH}"

echo "==> Launching org.ogrewm.mobile/.MainActivity..."
"${ADB_BIN}" shell am start -W -n org.ogrewm.mobile/.MainActivity
sleep 4

echo "==> Checking process liveness & OgreWM logs..."
"${ADB_BIN}" shell pidof org.ogrewm.mobile || echo "WARNING: app process not running"
echo "--- OgreWM TAG LOGS ---"
"${ADB_BIN}" logcat -d -s OgreWM:V || true
echo "--- CRASH / RUNTIME ERRORS ---"
"${ADB_BIN}" logcat -d -s AndroidRuntime:E DEBUG:F | head -n 30 || true

echo "==> Capturing Android screenshot to ${SCREENSHOT_OUT}..."
"${ADB_BIN}" exec-out screencap -p > "${SCREENSHOT_OUT}"
ls -lh "${SCREENSHOT_OUT}"
