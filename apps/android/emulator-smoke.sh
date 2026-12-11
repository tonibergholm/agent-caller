#!/bin/sh
# Installs the debug APK on the one running emulator or device (adb) and checks
# the inbox starts: the native library loads and initializes, and the first
# screen draws the native view ("No machine paired yet." on a fresh install).
# A start error ("Cannot start: ...", which the activity shows instead of
# crashing), a crash or a dead process fails it. Leaves the window hierarchy
# (the app is FLAG_SECURE, so a screenshot is blank) and the log in build/.
# It does not pair a machine or answer anything.
#
# Needs: adb, a booted emulator or device, and build/agent-caller-debug.apk
# (build-apk.sh).
set -eu
here=$(cd "$(dirname "$0")" && pwd)
cd "$here"
apk=build/agent-caller-debug.apk
pkg=dev.agentcaller.inbox
ui=build/emulator-ui.xml
[ -f "$apk" ] || { echo "no $apk: run build-apk.sh first" >&2; exit 1; }
adb wait-for-device
adb logcat -c
adb install -r "$apk"
adb shell am start -W -n "$pkg/.MainActivity"
# Poll the window: init runs on a worker thread, then the view is drawn.
ready=
for _ in $(seq 1 30); do
  sleep 2
  # To a device file, then back: `exec-out` has no terminal for /dev/tty.
  # Remove the last dump first, so a failed dump cannot pass on an old one.
  adb shell rm -f /data/local/tmp/ui.xml
  adb shell uiautomator dump /data/local/tmp/ui.xml >/dev/null 2>&1 || true
  adb exec-out cat /data/local/tmp/ui.xml > "$ui" 2>/dev/null || true
  if grep -q "Cannot start" "$ui"; then break; fi
  if grep -q "No machine paired yet" "$ui"; then ready=1; break; fi
done
adb logcat -d > build/emulator-logcat.txt
# A crash logs "Process: <package>," after FATAL EXCEPTION; other apps' crashes do
# not count. A failed native load needs no check here: the activity catches it and
# shows "Cannot start", which fails the run above.
if grep -F "Process: $pkg," build/emulator-logcat.txt; then
  echo "the inbox crashed on start (build/emulator-logcat.txt)" >&2
  exit 1
fi
if [ -z "$ready" ]; then
  grep -o 'text="[^"]*"' "$ui" | head -20 >&2 || true
  echo "the inbox did not reach its first screen ($ui)" >&2
  exit 1
fi
# Android 15+ draws a targetSdk 35+ app edge to edge: the first screen must start
# below the action bar, not under it. Bounds in the dump read "[x1,y1][x2,y2]".
bounds() { grep -o "<node [^>]*$1[^>]*>" "$ui" | head -1 | sed -n 's/.*bounds="\[[0-9]*,\([0-9]*\)\]\[[0-9]*,\([0-9]*\)\]".*/\1 \2/p'; }
text_top=$(bounds 'text="No machine paired yet\.' | cut -d' ' -f1)
bar_bottom=$(bounds 'id/action_bar_container"' | cut -d' ' -f2)
if [ -z "$text_top" ] || [ -z "$bar_bottom" ] || [ "$text_top" -lt "$bar_bottom" ]; then
  echo "the first screen is drawn under the action bar (text top ${text_top:-?}, bar bottom ${bar_bottom:-?}; $ui)" >&2
  exit 1
fi
pid=$(adb shell pidof "$pkg" | tr -d '\r')
[ -n "$pid" ] || { echo "the inbox is not running after start" >&2; exit 1; }
echo "the inbox started and drew its first screen (pid $pid); window: $ui"
