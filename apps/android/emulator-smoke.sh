#!/bin/sh
# Installs the debug APK on the one running emulator or device (adb) and checks
# the inbox starts: the activity launches, the process stays up, the native
# library loads, and nothing crashes. Leaves a screenshot and the log in
# build/. It does not pair a machine or answer anything.
#
# Needs: adb, a booted emulator or device, and build/agent-caller-debug.apk
# (build-apk.sh).
set -eu
here=$(cd "$(dirname "$0")" && pwd)
cd "$here"
apk=build/agent-caller-debug.apk
pkg=dev.agentcaller.inbox
[ -f "$apk" ] || { echo "no $apk: run build-apk.sh first" >&2; exit 1; }
adb wait-for-device
adb logcat -c
adb install -r "$apk"
adb shell am start -W -n "$pkg/.MainActivity"
# Long enough for the JNI library to load and the first view to render.
sleep 15
adb logcat -d > build/emulator-logcat.txt
adb exec-out screencap -p > build/emulator.png || true
if grep -E "FATAL EXCEPTION|UnsatisfiedLinkError|Process: $pkg" build/emulator-logcat.txt; then
  echo "the inbox crashed on start (build/emulator-logcat.txt)" >&2
  exit 1
fi
pid=$(adb shell pidof "$pkg" | tr -d '\r')
[ -n "$pid" ] || { echo "the inbox is not running after start" >&2; exit 1; }
echo "the inbox runs (pid $pid); screenshot build/emulator.png"
