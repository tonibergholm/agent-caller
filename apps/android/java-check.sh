#!/bin/sh
# Compiles the Android shell's Java (java/) against a platform android.jar,
# the way build-apk.sh does, without the NDK, dex or signing: a type check
# for the activity code that no other check builds.
#
# Needs: a JDK and an android.jar (API 23 or later). Set ANDROID_JAR, or have
# /usr/lib/android-sdk/platforms/android-23/android.jar (apt:
# android-sdk-platform-23) or $ANDROID_HOME/platforms/android-*.
set -eu
here=$(cd "$(dirname "$0")" && pwd)
cd "$here"
command -v javac >/dev/null 2>&1 || { echo "missing tool: javac (a JDK)" >&2; exit 1; }
jar=${ANDROID_JAR:-}
if [ -z "$jar" ]; then
  for c in /usr/lib/android-sdk/platforms/android-23/android.jar \
           "${ANDROID_HOME:-/nonexistent}"/platforms/android-*/android.jar; do
    [ -f "$c" ] && jar=$c && break
  done
fi
[ -f "$jar" ] || { echo "no android.jar: set ANDROID_JAR" >&2; exit 1; }
out=$(mktemp -d)
trap 'rm -rf "$out"' EXIT
# shellcheck disable=SC2046 # one argument per source file
javac -encoding UTF-8 -source 8 -target 8 -Xlint:-options -bootclasspath "$jar" -d "$out" \
  $(find java -name '*.java')
echo "android java: $(find "$out" -name '*.class' | wc -l | tr -d ' ') classes"
