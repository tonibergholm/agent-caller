# Android client

A foreground inbox for the agent-caller daemon (`acd`) on Android, reached over
Tailscale. Roadmap cut-line item, first milestone of
[the feasibility study](research/2026-11-03-windows-android-feasibility.md)
(section E, step 3). CI builds the debug APK with a real NDK and
starts it on an API 36 x86_64 emulator. A [physical tablet](#oneplus-pad-go-check)
paired and answered a demo over Tailscale. Android 14 (API 34) or later. Read
[What was not verified](#what-was-not-verified) before relying on any of it.

Scope: pair a machine by pasting the `acd://` line from `acd pair` (a QR code
is the same text; this app has no camera, so decode it elsewhere and paste),
list the cards, answer a request. No push notifications (the relay is a
separate change), no background work, no `local` machine, no panel, hotkey or
voice. The app is only live while it is on screen.

## Layout

| Path | What |
|---|---|
| `crates/acd-app-core/src/wrapped.rs` | The Android secret store: `KeyWrap` trait, `WrappedFileSecrets`, `install()`. Compiled and tested on every platform. |
| `crates/acd-app-core/src/nostore.rs` | `platform_secrets()` returns the installed store on Android (refusing until installed). Windows keeps the refusing store. |
| `apps/android/` | The shell. Its own Cargo workspace, outside the root workspace, like `apps/ios`. |
| `apps/android/src/model.rs` | The screen model, decided in Rust: which options exist and are enabled, or the read-only hint. |
| `apps/android/src/bridge.rs` | Opens the inbox over the store; pairing import, pick, answer, mark seen, remove. |
| `apps/android/src/jni_glue.rs` | JNI exports (strings in, JSON out, no logging, panics caught) and the Keystore cipher behind `KeyWrap`. |
| `apps/android/java/` | `MainActivity` (draws the model), `KeystoreCipher` (Android Keystore AES-GCM), `Native` (the JNI declarations). |
| `apps/android/build-apk.sh` | Debug APK build. |
| `apps/android/emulator-smoke.sh` | Installs the APK on a running emulator or device and checks it starts. |
| `apps/android/java-check.sh` | Compiles `java/` against a platform `android.jar` (no NDK, dex or signing): a quick local check. CI builds the whole APK (the `android-apk` job). |
| `apps/android/tools/` | `sandbox-ndk.sh` and `bionic-symbols.txt`: a stand-in link environment for a machine with no NDK. |
| `apps/android/jvm-test.sh`, `jvm-test/` | Runs the real JNI exports on a host JVM. |

## Why this is not a Tauri mobile app

`apps/ios` is a Tauri 2 shell. Tauri's Android target generates a Gradle
project that needs the Android Gradle Plugin (AGP), the SDK and the NDK. None
of the three could be installed in the sandbox this was written in. Probed on
2026-11-04, from a Linux x86_64 sandbox behind an egress proxy that allows a
fixed list of hosts:

| Needed for | Host | Result |
|---|---|---|
| SDK command-line tools, NDK, platforms, build-tools, emulator, system images | `dl.google.com` | CONNECT 403 (policy denial) |
| AGP, aapt2, R8, AndroidX | `maven.google.com` | answers 200 for the index, but every artifact 301-redirects to `dl.google.com/dl/android/maven2/...`, which is 403 |
| A bionic sysroot from elsewhere | `mirror.bazel.build`, `packages.termux.dev`, `android.googlesource.com` | unreachable |
| Docker images that bundle an SDK (`ghcr.io/cirruslabs/android-sdk:*-ndk`) | `ghcr.io` answers, the blob host `pkg-containers.githubusercontent.com` is 403; Docker Hub is rate-limited; no Docker daemon runs in the sandbox | blocked |
| NDK from package managers | Ubuntu `google-android-ndk-*-installer` downloads from `dl.google.com`; conda-forge has only `rust-std-*-android`; PyPI has no NDK; `ziglang` (installed and tried) cannot provide Android's libc (`unable to provide libc for target aarch64-linux...android`) | no NDK |

What is reachable: the Ubuntu archive, Maven Central, `plugins.gradle.org`,
crates.io, `static.rust-lang.org`, PyPI, conda-forge, npm.

So the fallback in the task applies: a Rust library, JNI, and a small activity.
The activity is Java, not Kotlin. The Kotlin compiler jars are on Maven Central
(a first fetch returned HTTP 429, a retry later returned 200), but the only
dex tool available here is Debian's `dx` 10.0.0, which does not desugar, and
current Kotlin emits `invokedynamic` lambdas and a standard library that needs
desugaring or `d8`. I did not try it. Nothing in the activity needs Kotlin; it
is written without lambdas for the same reason. The UI is plain
`android.widget` views: no WebView, no Svelte, no resources.

If the network policy changes, the shell crate is the part to keep: moving to
Tauri mobile means adding a Tauri `lib.rs` beside the bridge, as `apps/ios`
does (`acd_app_core::wrapped` is already shared).

## Build

Every step I ran, in order. All commands from the repository root unless noted.

```sh
# Toolchain (Ubuntu 24.04; apt versions in brackets)
apt-get install -y aapt zipalign apksigner dalvik-exchange android-sdk-platform-23 \
    lld libc6-dev-arm64-cross dexdump libandroid-json-org-java
#   aapt 1:14~beta1-2build3, zipalign 1:10.0.0+r36-1ubuntu2, apksigner 31.0.2-1ubuntu1,
#   dalvik-exchange 10.0.0+r36-4 (dx), android-sdk-platform-23 6.0.1+r72-6ubuntu1 (android.jar, API 23)
#   JDK 21.0.12, clang 18.1.3, rustc 1.97.0
rustup target add aarch64-linux-android x86_64-linux-android
rustup component add rust-src          # LLVM libunwind source, for the stand-in sysroot

# Stand-in for the NDK (sandbox only, see below)
apps/android/tools/sandbox-ndk.sh /path/to/ndk-standin

# The APK
ACD_SANDBOX_NDK=/path/to/ndk-standin just android-apk
#   = apps/android/build-apk.sh  ->  apps/android/build/agent-caller-debug.apk
```

On a machine with a real NDK (r26 or later) the stand-in is not needed:

```sh
ANDROID_NDK_HOME=/path/to/ndk just android-apk
```

That path sets the NDK's clang as compiler and linker for both targets. CI's
`android-apk` job builds it this way on pull requests and non-Dependabot
branch pushes and starts the result on
an API 36 emulator (the `targetSdk`) with `apps/android/emulator-smoke.sh`: the native library
loads and initializes and the first screen shows "No machine paired yet."; a
start error, a crash or a dead process fails it. The window hierarchy (the app
is `FLAG_SECURE`, so screenshots are blank) and the log are a job artifact. To run
the smoke test yourself, boot an emulator or connect a device and run
`apps/android/emulator-smoke.sh` after the build. It expects a fresh install:
`adb install -r` keeps app data, so on a device where the inbox is already
paired, run `adb uninstall dev.agentcaller.inbox` first (this deletes the
pairing).

`build-apk.sh` does: `cargo build --release --locked` for `aarch64-linux-android`
(`arm64-v8a`) and `x86_64-linux-android` (`x86_64`); `javac -source 8 -target 8
-bootclasspath android.jar`; `dalvik-exchange --dex` (or `d8` if on `PATH`, also
untested); `aapt package` and `aapt add` (manifest, `classes.dex`, the two
`.so` files); `zipalign -f 4`; `apksigner sign` with a debug key that
`keytool` creates in `apps/android/build/` (git-ignored; no key is in the
repository, and no release signing is set up). The version name is the crate
version, kept in step with the workspace by `scripts/check-version.sh`.

Manifest: `minSdk` 34, `targetSdk` 36, only the `INTERNET` permission,
`allowBackup=false`, `usesCleartextTraffic=false`. `minSdk` 34 (Android 14) is
the oldest Android that still gets security updates: the app holds machine
pairing secrets and answers agents' permission requests, so unpatched
versions are out. Raise it as Android drops versions from its security
bulletins. `targetSdk` 36 is the current Play target. 37 is not yet: an app
that targets Android 17 cannot reach the local network until the user grants
`ACCESS_LOCAL_NETWORK`, and whether Tailscale's `100.64.0.0/10` counts as
local network needs an Android 17 phone on a tailnet to find out. The Java
compiles against the API 23 `android.jar`, which only narrows the API it can
call; `build-apk.sh` uses the `minSdk` for the dex, the signature and, with a
real NDK, the NDK API level (the sandbox stand-in still links at 23). The
window is `FLAG_SECURE`, so the pairing line stays out of screenshots and the
recents screen. Android 15 and later draw an app that targets 35 or later edge
to edge; the scroll view sets `fitsSystemWindows`, so it is padded for the
system bars. `emulator-smoke.sh` checks that the first screen starts below the
action bar; the navigation bar and keyboard padding are not checked.

### The stand-in sysroot (`tools/sandbox-ndk.sh`)

Not an NDK. It exists so that `rustc` can link a `cdylib` for Android where the
NDK cannot be downloaded:

- `libc.so`, `libdl.so`, `libm.so`, `liblog.so`: stub shared libraries that
  export the symbols in `tools/bionic-symbols.txt` and nothing else. The linker
  records them as `NEEDED` and leaves the symbols undefined; Android's dynamic
  linker resolves them against the real bionic at load time. Nothing is
  resolved against glibc.
- `libunwind.a`: LLVM libunwind from the `rust-src` component, compiled by the
  host clang for the Android target. Rust's Android std links `-lunwind`.
  glibc's `__errno_location` is renamed to bionic's `__errno` on the command line.
- `crt_so.o`: defines the hidden `__dso_handle` that std refers to, as the NDK's
  `crtbegin_so.o` does.
- C headers for `ring`'s C and assembly code come from the host's glibc
  (declarations only).

`bionic-symbols.txt` is the list of C library symbols the library imports
today. It was produced from the linked library and **not checked against a real
bionic**: every name is one I recognise as a bionic export, and none is
glibc-specific, but that is judgement, not a check. A new dependency that needs
another symbol fails the link with `undefined symbol`; add it to the list.
`getrandom` (bionic API 28) and `gettid` are weak imports in the linked
library; every supported Android (14 and later) has both.

## Secrets

`SecretStore` on Android is `WrappedFileSecrets` over a `KeyWrap`. The shell
installs it once at start (`wrapped::install(filesDir/secrets, cipher)`); until
then `platform_secrets()` returns a store that refuses every call. Each secret
is one file in the app's private directory, named by the hex of its key. The
file is `ACDW\x01` followed by `IV(12) || AES-256-GCM ciphertext || tag(16)`. The AES key is created
on first use in the Android Keystore under the alias
`dev.agentcaller.inbox.secrets.v1` and never leaves it. The GCM associated data
is `dev.agentcaller.secret.v1\0` followed by the key name, so a blob copied to
another machine's file does not open.

Fail closed, all tested:

- A missing file is `Ok(None)`. A file the cipher refuses, a damaged or foreign
  file, a bad header, a Keystore that cannot be used, or a key that is gone is
  an `Err`; the machine shows "The saved pairing cannot be read here. Remove
  this machine and pair it again." and is never taken for "not paired" or
  online.
- Recovery needs the shell's help. `Inbox::remove_machine` and a re-pairing
  both read the old secret first and refuse when that read fails, so the
  message above would be a dead end. `Bridge::remove_machine` therefore deletes
  a secret whose status is `Unreadable` before removing the machine (the file is
  unusable anyway; `delete` never calls the cipher). The test
  `the_recovery_the_message_promises_works` failed ("Could not read machine
  credentials") before that change, for a damaged file and for an unavailable
  Keystore. `acd-client` itself is unchanged: the same dead end exists in the
  other clients' flows for an unreadable secret, noted as a residual.
- **Explicit secure-store reset.** A key the platform reports as permanently
  unusable (`KeyPermanentlyInvalidatedException` or `UnrecoverableKeyException`,
  anywhere in the cause chain; `KeystoreCipher.keyState()`) is replaced, because
  removing a machine deletes ciphertext but not the dead alias and every
  re-pairing would wrap with it again. `WrappedFileSecrets::reset_if_key_unusable`
  deletes all ciphertext first (a file that cannot be deleted stops the reset
  with the key untouched), then `KeystoreCipher.resetKey()` deletes the alias
  and generates a fresh key. It runs at start, before any secret is read, and
  once when a pairing fails (the pairing is then tried again). The screen shows
  a notice naming the machines that must be paired again. Nothing falls back to
  plaintext. Any other failure, a provider error included, is "unknown": nothing
  is deleted, the read fails closed and is retried later. A persistent provider
  error that is not one of the two exceptions is therefore not auto-reset; the
  user's remaining recourse is clearing the app's storage in Android settings.
  Tested with a fake `KeyWrap` that simulates invalidation (`bridge.rs`,
  `wrapped.rs`) and through the JNI on a host JVM (`jvm-test.sh` run 5).
  - *Serialised.* `Bridge::import_pairing` holds one lock (`pairing`) across
    the first import, the key-state check, the reset, the cache invalidation
    and the retry, so two taps on Pair cannot both see the dead key (one would
    re-pair, the other then delete its fresh ciphertext and replace the good
    key). The activity also ignores a tap while a pairing runs (`pairing`
    flag, UI thread). Test: `two_pairings_that_both_hit_a_dead_key_do_not_undo_each_other`
    parks the first thread inside its recovery and releases it on an event
    (the second thread reaching the dead key fails the test; the hook fires
    only after `try_lock` found the lock held, so a missing lock is always
    seen); no sleep, no timeout. The Java flag has no host test (the activity needs
    the Android runtime); the Rust lock does not depend on it.
  - *Restartable.* Before anything is deleted, `reset_if_key_unusable` writes
    `secrets/recovery-pending` (the lost machine keys, hex, one per line; no
    secret). Order: record, ciphertext, key. The record is cleared only by
    `Bridge::notice_shown(text)` (JNI `Native.noticeShown`), which the activity
    calls off the main thread when the user taps Dismiss on the notice while
    the activity is resumed (`NoticeTracker`; drawing a notice, also one drawn
    after `onPause()`, acknowledges nothing), and only when `text` is the
    current recovery notice. A successful acknowledgement drops the notice from
    the view too. A record with a usable key
    (the alias was deleted and generating the new one failed, or the app was
    closed first) is reported as `Pending`: nothing is deleted again, since
    ciphertext present then belongs to the new key. A record with a key state
    of "unknown" touches nothing and fails. Tests: `wrapped.rs`
    `the_record_is_written_before_anything_is_deleted`,
    `a_failure_after_the_alias_was_deleted_is_reported_on_the_next_start`,
    `a_crash_between_the_delete_and_the_key_replacement_is_finished_on_restart`,
    `a_pending_record_never_deletes_ciphertext_written_under_the_new_key`,
    `a_pending_record_with_an_unknown_key_state_touches_nothing`; `bridge.rs`
    `a_reset_that_fails_after_the_alias_was_deleted_is_reported_on_the_next_launch`,
    `a_notice_that_was_never_shown_is_shown_again_on_the_next_launch`; and
    `jvm-test.sh` run 5 through the JNI. Residual: if a reset fails in a
    running app after deleting the files, the in-memory cache can still hold
    the lost secrets until the process ends (the cache cannot be dropped
    without also deleting a file a fresh pairing may have just written).
- A failed read is remembered for 5 seconds (`FAILURE_BACKOFF`, tested with a
  controlled clock) so the one-second refresh does not go back to a slow
  provider. A write, a delete or a reset clears it.
- A write that fails keeps the old file (temp file, `sync_all`, rename). A
  pairing whose secret cannot be stored commits no machine and writes no
  settings.
- Errors carry constant text (and an `io::ErrorKind` at most): never a secret,
  a key name or a path. The JNI layer and the activity log nothing.
- The Java side never throws across JNI: `null` means the Keystore cannot be
  used, an empty array means the cipher refused.
- The PR #79 platform rule stays: `acd-securefs` owner checks are off on
  Android (`owner_checks` is unix except Android). App-private storage is the
  boundary there.

The Keystore key is not bound to user authentication. A device with a
compromised OS or root can use the key while the app's data is readable; the
wrap protects against backups, file exfiltration and other apps, not against
code running as the app. `allowBackup=false` keeps the files out of cloud
backups. A device-to-device transfer (a new phone set up from the old one)
still copies them, because the app targets Android 12 or later; the key stays
in the old phone's Keystore, so the copy does not open and the machine shows
the "cannot be read here" message above until it is removed and paired again.
Not checked on a device.

## Test plan (no device, no emulator)

```sh
cargo test -p acd-app-core --locked                      # the store, with a fake Keystore
(cd apps/android && cargo test --locked)                 # view model, bridge, pairing import
(cd apps/android && cargo clippy --all-targets --locked -- -D warnings)
ORG_JSON_JAR=/usr/share/java/json-latest.jar just android-test   # also runs the host JNI test
just android-java-check                                  # MainActivity and friends against android.jar (apt: android-sdk-platform-23)
```

- `wrapped.rs`: round trip; the file does not hold the plaintext; a missing
  file is `None`; a blob moved to another key's file is refused (**this test
  fails with the AAD removed**: tried); damaged, truncated, empty and foreign
  files are errors, never `None`; an unavailable Keystore fails reads and
  writes and keeps the old file; non-UTF-8 plaintext is an error; keys cannot
  name a path; errors never echo values, keys or paths; `install` keeps the
  first store.
- `pairing.rs`: with the Android "not installed" store a pairing commits
  nothing and keeps the line (a second case beside the Windows one).
- `model.rs`: options only on a live answerable card, a disabled option shows
  "Not supported here", a missing `answer` capability / `none` answer path /
  unparsed / not-open / offline request has no options and says where to
  answer; busy cards show neither; free text only when answerable; unusable
  secrets override the machine status. The cards come from the client's own
  `build_view`, so the answerable rule under test is the client's.
- `bridge.rs`: pairing from pasted text (whitespace trimmed); bad lines and
  LAN addresses refused without echoing; a pairing survives a restart through
  the wrapped store and the token is in no plain file; an unavailable Keystore
  commits nothing; a machine whose secret cannot be opened says so.
- `jvm-test.sh`: the real library, built for the host, loaded by a JVM through
  the real `Java_dev_agentcaller_inbox_Native_*` exports, with a software
  AES-GCM double of `KeystoreCipher` (same contract). Five runs against one
  data directory: pair (bad line, LAN line, good line, Keystore unavailable,
  another Java thread, unknown card/action refusals); restart and read the
  secret back; restart with the Keystore unavailable; restart after damaging
  the secret file; restart after the key is invalidated (reset, notice, record
  cleared only after a Dismiss on a resumed screen). Waits are on the view's change
  notification (`Native.waitForMachines`), not on a clock. A sixth run
  compiles the real `KeystoreCipher.java` against a fake `AndroidKeyStore` JCA
  provider and `android.*` stubs (`jvm-test-keystore/`): the permanent versus
  unknown classification (direct, in the cause chain, `KeyPermanentlyInvalidatedException`
  on use), the real alias deletion in `resetKey`, a failed regeneration after
  deletion, and the null/empty contract of `wrap` and `unwrap`. Changing the
  classification, the cause-chain walk, the alias deletion or the unwrap error
  mapping makes it fail (each tried by hand). It is still not the real
  provider: that the platform throws these exceptions in these places is the
  assumption. This exercises the JNI argument handling, `JniKeyWrap`
  (global ref, byte-array round trips, null/empty contract) and the store
  together. It does not exercise a native worker thread attaching to the VM:
  the client reads secrets only on the calling thread today, so that path
  (`attach_current_thread`) is written but unexercised.

On the APK itself:

```sh
aapt dump badging apps/android/build/agent-caller-debug.apk
aapt dump xmltree apps/android/build/agent-caller-debug.apk AndroidManifest.xml
apksigner verify --verbose --print-certs apps/android/build/agent-caller-debug.apk
zipalign -c -v 4 apps/android/build/agent-caller-debug.apk
unzip -l apps/android/build/agent-caller-debug.apk
for abi in arm64-v8a x86_64; do
  unzip -p apps/android/build/agent-caller-debug.apk lib/$abi/libagent_caller_android.so > /tmp/x.so
  readelf -h /tmp/x.so | grep Machine; readelf -d /tmp/x.so | grep NEEDED
  readelf --dyn-syms -W /tmp/x.so | grep -c GLIBC      # must print 0
done
```

`apkanalyzer` is part of the Android command-line tools and is not available in
the sandbox, so it was not run; `aapt dump` and `dexdump` stand in for it.

## What was verified

In the sandbox, 2026-11-04:

- All Rust tests above pass; clippy is clean for the workspace and for
  `apps/android`; `cargo check -p acd-app-core --target aarch64-linux-android`
  passes (the Android cfg branch of `platform_secrets()` compiles).
- `build-apk.sh` produces `agent-caller-debug.apk` (about 3.8 MB): manifest,
  `classes.dex` (DEX 035, all activity, cipher and `Native` classes present per
  `dexdump`), and `lib/arm64-v8a` and `lib/x86_64`.
- `aapt dump badging`: package `dev.agentcaller.inbox`, version 0.9.0
  (code 900), `sdkVersion` 23, `targetSdkVersion` 28, only
  `android.permission.INTERNET`, launchable `MainActivity`, `native-code:
  'arm64-v8a' 'x86_64'`.
- `apksigner verify`: valid v1, v2 and v3 signatures from the debug key.
  `zipalign -c -v 4`: verified.
- Both `.so` files: right ELF machine (AArch64, x86-64); `NEEDED` is only
  `libdl.so`, `libm.so`, `libc.so`; no `GLIBC` symbols; LOAD segments aligned
  to 16 KiB; the eight `Java_dev_agentcaller_inbox_Native_*` exports present.
- `jvm-test.sh`: all six runs pass.
- `scripts/check-version.sh` and `scripts/tests/run.sh` pass with the new
  `apps/android` checks (the two new drift tests fail without the check).

## OnePlus Pad Go check

On 2026-12-13, a OnePlus Pad Go (OPD2304, Android 14) ran the
[CI debug APK](https://github.com/tonibergholm/agent-caller/actions/runs/49021763339)
from `f47066b2` (minSdk 34, targetSdk 36). The downloaded ZIP matched
GitHub’s SHA-256 digest. Android rejected an in-place update because the
old debug signing key differed. This was a fresh install.

- An isolated macOS `acd` from the same commit served `acd demo` over
  Tailscale IPv4. The tablet paired and showed online again after the app
  was relaunched. No USB port forward was active for this build.
- Tapping **Undo** cancelled Blue. The request stayed open beyond the countdown.
  Selecting Green delivered only Green. The producer printed the choice
  and `Receipt accepted by acd. No command was run.` A separate run
  delivered Blue.
- Stopping the daemon showed offline and guidance to check the connection
  and the host. The tablet reconnected after restart without re-pairing.
  A new Green answer showed **Answer confirmed** and **Mark seen** cleared
  the card.

A synthetic Claude Bash permission sent through the real socket hook
showed `$ printf mobile-check`. Tapping **No** returned `deny` to the shim.
The card stayed in Needs you until the matching synthetic Stop event.

A test producer received the typed answer `blue` but gave no acknowledgement.
Withdrawing the item showed **Not confirmed. Check the terminal.** Ending
the lease directly made the card disappear on `f47066b2`. Repeating the
same DELETE with the updated daemon and unchanged APK showed the warning
with no open request. No live coding provider or permission grant was tested.

In the [two-tablet check](../apps/ios/README.md#ipad-mini-check), the OnePlus
showed **Answered from another inbox** after the iPad answered Green.

## What was not verified

- API 35 and 37, 16 KiB alignment on a 16 KiB-page device and the sandbox
  stand-in link against the real bionic ABI. CI uses the real NDK.
- Pairing and reconnecting after relaunch exercised the Android Keystore.
  Key invalidation after a lock-screen reset was tested with a fake on a
  host JVM only. `keyState()` and `resetKey()` and the
  exception classification run against a fake `AndroidKeyStore` provider
  (`jvm-test.sh` run 6), not a real one.
- The tablet used a matching pin. Rejection of a wrong pin was not tested
  on the tablet.
- The `d8` path of `build-apk.sh` (CI uses `dalvik-exchange`).
- Keystore calls are off the UI thread now (`MainActivity` runs `Native.init`
  and `Native.view()` on one worker thread and draws the result on the UI
  thread; a refresh already running is not started again). Not measured on a
  device.
- `model.rs` re-checks `card.live` although the client's `answerable` already
  includes it. Removing that check is not caught by a test; it is kept as an
  intentional redundant guard.
- Edge to edge: on the API 36 emulator the content starts below the status bar
  and the action bar (y 80 of 640; at y 0, under both, without
  `fitsSystemWindows`). The navigation bar and keyboard padding were not
  checked.
- Screen sizes, dark mode, rotation (the activity handles `configChanges`
  itself and redraws from the model).
- Removing a paired machine on the tablet.
- Play Store requirements (64-bit, signing, 16 KiB pages for a `targetSdk` 35
  or later app).

## Follow-ups

- Owner: install on a phone and check the list in the iOS README's "Checked on
  a real device" section (pair, hold a request, answer allow, answer after a
  relaunch, daemon stopped).
- CI does not run `jvm-test.sh` (the JNI exports on a host JVM); run it with
  `just android-test`.
- `targetSdk` 37: request `ACCESS_LOCAL_NETWORK` if Android 17 treats
  Tailscale addresses as local network, after a check on an Android 17 phone.
- A Gradle or Tauri-mobile build once `dl.google.com` is reachable, for
  Kotlin, AndroidX and proper resources/icon.
- A QR scanner (CameraX or ML Kit) feeding the same `importPairing`.
- FCM wake-up after the relay lands (feasibility doc, section D).

## Answer buttons

Each option is drawn from `OptionRow.text`: the label, then the description on
the next line, so "Yes, always" shows its rule (`Bash(npm test:*)`). The button
wraps and is never ellipsized. A card whose text cannot be drawn as sent (a
control character or a bidirectional override in the title, detail, a question,
an option label or description) is read-only with no options: whole or
read-only, as on iOS and the desktop panel.
