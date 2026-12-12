# Releases

This page covers how to cut a release, which secrets the pipeline reads,
and what the release binaries mean for users.

The pipeline is [`.github/workflows/release.yml`](../.github/workflows/release.yml).
On a `v*` tag it runs the same tests as `ci.yml`, builds the artifacts and
creates a draft pre-release. The owner reviews the draft and publishes it.
A `workflow_dispatch` run builds the same artifacts and uploads them to the
run. It creates no release.

## Artifacts

| Artifact | Built on | Contents |
|---|---|---|
| `acd-<version>-aarch64-apple-darwin.tar.gz` | `macos-latest` | `acd`, `LICENSE` |
| `acd-<version>-x86_64-apple-darwin.tar.gz` | `macos-latest`, cross-compiled | `acd`, `LICENSE` |
| `acd-<version>-x86_64-unknown-linux-gnu.tar.gz` | `ubuntu-22.04` | `acd`, `acd-inbox`, `LICENSE` |
| `acd-<version>-aarch64-unknown-linux-gnu.tar.gz` | `ubuntu-22.04-arm` | `acd`, `acd-inbox`, `LICENSE` |
| `agent-caller-<version>-aarch64-apple-darwin.dmg` | `macos-latest` | The Agent Caller app |
| `SHA256SUMS` | `checksums` job | SHA-256 of every archive and the dmg |

The `checksums` job also uploads all of these files as one artifact,
`dist-all`. The dry run and the publish job both use that artifact. The same
job attests the build provenance of the archives, the dmg and `SHA256SUMS`
(`actions/attest-build-provenance`; the job alone has `id-token: write` and
`attestations: write`). `release-linux.yml` does the same for its archives.

Notes on the choices:

- The Linux builds run on native runners. Allow for glibc 2.35 (the
  Ubuntu 22.04 build environment) and the GCC runtime `libgcc_s.so.1`.
  Both [v0.10.0 Linux archives](research/2026-12-12-paired-versions.md#linux-architectures)
  require that library. `acd-inbox` uses the Rust crate `zbus` and does
  not link `libdbus`.
- The dmg covers Apple silicon only. `app/src-tauri/build.rs` builds the
  Swift voice bridge for the host architecture and passes no target triple.
  An x86_64 app build is therefore untested. Add it after a build succeeds.
- The Intel `acd` is cross-compiled on the Apple silicon runner. It has no
  Swift code.

## Updating Tauri

The Mac and iOS shells share the JavaScript API in `app/`. Update the
API and both Rust `tauri` pins together, including the Mac test dependency.
Their major and minor versions must agree. Keep the two npm CLI pins
identical. Refresh the affected npm and Cargo locks.

Dependabot groups all npm and Cargo updates for these two shells into
one weekly PR. Review the other dependencies in that PR too. Restricting
the group to Tauri packages would skip routine updates for the rest.

The [first group](https://github.com/tonibergholm/agent-caller/pull/176)
updated both Rust shells and the shared frontend. It also changed a
dependency in `crates/acd-app-core`. When that happens, check the root
and `apps/android` Cargo locks too. Run `npm ci` in `app` to catch peer
conflicts such as a TypeScript major that `svelte-check` cannot use.

Run `python3 scripts/check-tauri.py` from the root with Python 3.11+.
This catches drift before compilation in the portability job. The Mac
job still runs the CLI's own version check during `tauri build` at the
end of `npm run verify`. A successful Mac bundle does not qualify iOS.
Follow the [iOS build guide](../apps/ios/README.md) separately.

## Cutting a release

1. Merge the release changes to `main`, with CI green.
2. Choose the version `X.Y.Z`. Set it in these files, which
   `scripts/check-version.sh` reads:
   - `Cargo.toml`, `[workspace.package] version`
   - `Cargo.lock` (root): the `version` of every `acd*` crate. Run
     `cargo build --locked` after the bump, or `cargo update -w`, and commit
     the lock file. The check script fails when a crate entry is stale.
   - `app/src-tauri/Cargo.toml`, `[package] version`, and the
     `agent-caller-app` entry in `app/src-tauri/Cargo.lock`
   - `app/package.json` and the two `version` fields in
     `app/package-lock.json`
   - `app/src-tauri/tauri.conf.json`
   - `apps/ios/src-tauri/Cargo.toml`, the `agent-caller-ios` entry in
     `apps/ios/src-tauri/Cargo.lock`, `apps/ios/src-tauri/tauri.conf.json`
     and `apps/ios/package.json`
   - `apps/android/Cargo.toml` and the `agent-caller-android` entry in
     `apps/android/Cargo.lock` (the APK's version name is read from
     `Cargo.toml` by `apps/android/build-apk.sh`)
   - `clients/omarchy/manifest.json`
3. In `CHANGELOG.md`, add a `## [X.Y.Z] - YYYY-MM-DD` section above the
   entries in `[Unreleased]`, and move those entries into it.
4. Run `scripts/check-version.sh vX.Y.Z`. It prints the version when every
   file agrees, the tag matches and the CHANGELOG has the section. With
   Python 3.11+ and `jq` on your PATH, run `scripts/tests/run.sh` for the
   installer, version, release notes and Tauri checks. CI runs them too.
5. Dry run: in the Actions tab, run the Release workflow from `main` with
   **Run workflow**. Download the `dist-all` artifact from the run and unzip
   it into an empty folder. That folder holds every archive, the dmg and
   `SHA256SUMS`. Then test the installer against it:

   ```sh
   HOME=$(mktemp -d) ACD_INSTALL_SKIP_PROVENANCE=1 \
     sh scripts/install.sh --version X.Y.Z --from-dir /path/to/dist-all
   ```

   A dry run's attestations name the branch, not the tag, so the provenance
   check would refuse them: skip it here, and check provenance on the draft in
   step 8. The throwaway `HOME` keeps the test from replacing your installed
   `acd`. See [Installing a release](#installing-a-release) for what the
   script checks.
6. Tag the tested commit and push the tag:

   ```sh
   git tag -a vX.Y.Z -m "agent-caller X.Y.Z"
   git push origin vX.Y.Z
   ```

7. The `prepare` and `ci` jobs run first. A failing test stops the release. The build
   jobs run next, and the publish job creates a **draft** pre-release with
   the artifacts, `SHA256SUMS` and the CHANGELOG section as notes. If a run
   fails part way, re-run it. The publish job deletes an existing draft for
   the tag and creates a new one from the run's files. It refuses to touch a
   published release. Re-running therefore discards any edits made to the
   draft in the GitHub UI. Put release-note changes in `CHANGELOG.md` and
   re-run instead of editing the draft.
8. Review the draft: the asset list, the checksums and the notes. Download
   its assets into an empty folder and run the installer against them with
   `gh` signed in (2.102.0 or later) and without the skip. It must print
   `Provenance OK`:

   ```sh
   sh scripts/install.sh --version X.Y.Z --from-dir /path/to/draft \
     --bin-dir "$(mktemp -d)"
   ```

   The throwaway `--bin-dir` keeps your installed `acd`; a throwaway `HOME`
   would sign `gh` out and skip the check. The installer checks only this
   machine's archive, so check every asset too; each must pass:

   ```sh
   cd /path/to/draft && shasum -a 256 -c SHA256SUMS
   for f in acd-*.tar.gz *.dmg SHA256SUMS; do
     gh attestation verify "$f" --repo tonibergholm/agent-caller \
       --signer-workflow tonibergholm/agent-caller/.github/workflows/release.yml \
       --source-ref refs/tags/vX.Y.Z >/dev/null || echo "FAILED: $f"
   done
   ```

   Then publish it from the GitHub release page, or with
   `gh release edit vX.Y.Z --draft=false`. Keep the pre-release flag.
9. Install from the published release on a Mac and on a Linux machine.

The tag and the manifests must agree. The `prepare` job checks them. It runs
in parallel with `ci`, and the build jobs need both. A mismatch fails
`prepare`, so the build jobs never start. A pre-release such as `v0.2.0-rc.1`
needs the manifests to read `0.2.0-rc.1`.

## Secrets

Set these under **Settings, Secrets and variables, Actions** in the
repository. None is needed for an ad-hoc build.

| Secret | Purpose |
|---|---|
| `APPLE_CERTIFICATE` | Base64 `.p12` export of a Developer ID Application certificate. Setting it turns on Developer ID signing. |
| `APPLE_CERTIFICATE_PASSWORD` | Password of the `.p12` file. |
| `APPLE_SIGNING_IDENTITY` | Identity name, for example `Developer ID Application: Name (TEAMID)`. Optional. When it is unset, the identity comes from the certificate: Tauri 2.12 reads it from `APPLE_CERTIFICATE` (`crates/tauri-bundler/src/bundle/macos/sign.rs`, tag `tauri-v2.12.1`), and `scripts/apple-keychain.sh` reads it for `acd`. |
| `APPLE_ID` | Apple ID email used for notarization. |
| `APPLE_PASSWORD` | App-specific password for that Apple ID. |
| `APPLE_TEAM_ID` | The 10-character team ID. |

The pipeline chooses a mode from these values:

- No `APPLE_CERTIFICATE`: ad-hoc signing with the identity `-`. Nothing is
  notarized. This is the default.
- `APPLE_CERTIFICATE` set, and `APPLE_ID`, `APPLE_PASSWORD` or
  `APPLE_TEAM_ID` missing: Developer ID signing without notarization. The
  job logs a warning.
- `APPLE_CERTIFICATE`, `APPLE_CERTIFICATE_PASSWORD`, `APPLE_ID`,
  `APPLE_PASSWORD` and `APPLE_TEAM_ID` all set: Developer ID signing and
  notarization. `APPLE_SIGNING_IDENTITY` is optional, as described above.
  Tauri staples the notarization ticket to the app. The `acd` binary is
  notarized as a zip, and a bare binary cannot be stapled.
- `APPLE_CERTIFICATE` set with an empty `APPLE_CERTIFICATE_PASSWORD`: the
  job fails with an error. Nothing is signed.

The decision step receives only booleans (is each secret set), never values.
Each secret value is set only on the steps that use it: the certificate
import, the signing and notarization steps, and the step that bundles the
dmg. No job sets secrets
at job level. The Rust build, the npm install and the Linux jobs get no Apple
secrets. The app binary is compiled in a separate step
(`tauri build --no-bundle`) before the bundle step runs, so Cargo build
scripts never see them. The Tauri bundler reads the certificate variables
itself. For `acd`, `scripts/apple-keychain.sh` imports the certificate into a
temporary keychain. It passes the identity and the keychain path to later
steps as step outputs, not as environment variables, so upload steps never
see them. The job deletes that keychain at the end. The notary command
receives the password as an argument, and the runner masks it in the log.

## What ad-hoc signing means for users

Ad-hoc signing (`codesign --sign -`) gives the code a valid signature
without an Apple identity. Apple silicon requires a signature, so the app
and `acd` run. Gatekeeper cannot tell who built them, and the app is not
notarized. A downloaded file also carries a quarantine flag, which makes
macOS check it on first launch.

First launch of the app:

- Open System Settings, then Privacy & Security. Find the message about
  "Agent Caller" and choose **Open Anyway**. Since macOS 15, Control-click
  on the app no longer bypasses the check.
- Or remove the quarantine flag in Terminal:

  ```sh
  xattr -dr com.apple.quarantine "/Applications/Agent Caller.app"
  ```

For `acd` extracted in Finder from a browser download, remove the flag from
the binary:

```sh
xattr -d com.apple.quarantine ~/.local/bin/acd
```

Extracting with `tar` in Terminal does not add the flag, and
`scripts/install.sh` downloads with `curl`, which does not add it either.

macOS ties a privacy grant to the exact build of an ad-hoc signed app. If
you granted a permission to an earlier build with the same bundle ID, such
as a dev build, System Settings can show Agent Caller as enabled while the
app reports the permission as Denied. Toggling it off and on does not fix
this. Reset the old entry and grant it again (checked on 2026-10-13 for Input
Monitoring on 0.8.0):

```sh
osascript -e 'quit app "Agent Caller"'
tccutil reset ListenEvent dev.agentcaller.inbox
open "/Applications/Agent Caller.app"
```

Use `Microphone` or `SpeechRecognition` in place of `ListenEvent` for those
permissions. Then click **Open System Settings** when macOS asks, turn the
app on, and relaunch it.

Check a download against the published checksums:

```sh
shasum -a 256 acd-0.10.0-aarch64-apple-darwin.tar.gz
grep acd-0.10.0-aarch64-apple-darwin.tar.gz SHA256SUMS
```

The two hashes must match. `scripts/install.sh` runs this check for you.

`SHA256SUMS` comes from the same release as the archive, so it does not show
who built it. The build attestation does. With the GitHub CLI installed and
signed in (`gh auth login`); use gh 2.102.0 or later for a manual check,
because earlier versions match `--signer-workflow` as a prefix
(GHSA-wjmr-j3rp-mh2g):

```sh
gh attestation verify acd-0.10.0-aarch64-apple-darwin.tar.gz \
  --repo tonibergholm/agent-caller \
  --signer-workflow tonibergholm/agent-caller/.github/workflows/release.yml \
  --source-ref refs/tags/v0.10.0
```

`--repo` alone accepts an attestation from any workflow run in the
repository, including a `workflow_dispatch` from a branch. The two other
flags pin the signer to `release.yml` and the ref to the release tag. Every
`acd-<version>-<target>.tar.gz` comes from `release.yml` on a `vX.Y.Z` tag,
for Linux too. `release-linux.yml` builds `agent-caller-linux-*` archives on
`linux-vX.Y.Z` tags, which `install.sh` does not install; to verify one of
those, use its own workflow file and `--source-ref refs/tags/linux-vX.Y.Z`.
`scripts/install.sh` passes these flags itself.

It fails when the file was not built by that workflow on that tag.
Releases cut before the attestation step have none, and the check fails for them.

## Keychain and privacy permissions

The app stores remote machine credentials in the login Keychain
(`app/src-tauri/src/keychain.rs`). The `acd` CLI keeps its tokens in
owner-only files and does not use the Keychain.

The Keychain and the privacy permissions (Microphone, Speech Recognition,
Input Monitoring and Notifications) are tied to the app's code identity.
An ad-hoc signature has no team identity, so each new build has a new
identity. After an update, expect:

- Keychain prompts for access to the remote credentials. Allow them again.
- The privacy prompts may come back. If voice stops working after an
  update, remove Agent Caller from the relevant list in System Settings and
  allow it again.

Developer ID signing gives every build the same identity (team ID and
bundle ID), so grants and Keychain access survive updates.

Local builds work the same way. `just app-install` uses
`APPLE_SIGNING_IDENTITY` when it is set, for the same reason.

## Installing a release

`scripts/install.sh` installs `acd`, and `acd-inbox` on Linux, into
`~/.local/bin`. It needs `curl`, `tar`, and `sha256sum` or `shasum`. It
never uses sudo. It checks the archive against `SHA256SUMS` before it
extracts anything, and it stops without installing when the check fails.
If `gh` is installed and signed in, it also runs `gh attestation verify` on
the archive, pinned to `release.yml` and the `vX.Y.Z` tag, and stops when
that fails. It also requires one verified attestation whose
`buildSignerURI` is exactly `release.yml` at `refs/tags/vX.Y.Z`, so the pin
holds on a `gh` with the prefix bug too. Without `gh`, or with `gh` signed
out, it prints that the provenance was not checked. Set
`ACD_INSTALL_SKIP_PROVENANCE=1` to skip the check for an archive you built
yourself or a release made before attestations.

```sh
curl -fsSLO https://raw.githubusercontent.com/tonibergholm/agent-caller/vX.Y.Z/scripts/install.sh
sh install.sh --tag vX.Y.Z
```

To install from files you already downloaded, put the archive and
`SHA256SUMS` in one directory and run:

```sh
sh scripts/install.sh --version X.Y.Z --from-dir /path/to/downloads
```

## Limits of this pipeline

- No x86_64 app dmg (see above).
- The arm64 Linux job uses a GitHub-hosted arm runner. Those runners are
  free only for public repositories. A private repository needs a paid
  runner for that job.
- `ubuntu-22.04` will be retired by GitHub at some point. When that
  happens, move the Linux jobs to a newer image and update the glibc floor
  in this page.
- The pipeline does not yet produce SBOMs.
- Re-runs: every upload sets `overwrite: true`, so a re-run replaces the
  artifacts of an earlier attempt instead of failing with "artifact already
  exists". The upload-artifact README documents `overwrite` and the failure
  without it. The behavior of a "re-run all jobs" attempt on GitHub has not
  been tested.
- The Linux binaries are unsigned. Only the macOS binaries are signed.
