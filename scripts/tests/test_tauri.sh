#!/bin/sh
. "$(dirname "$0")/lib.sh"

test_rejects_mismatched_shell_even_with_consistent_lock() {
	for shell in app apps/ios; do
		mkdir -p "$WORK/$shell/src-tauri"
		cp "$ROOT/$shell"/package*.json "$WORK/$shell/"
		cp "$ROOT/$shell/src-tauri"/Cargo.* "$WORK/$shell/src-tauri/"
	done
	cd "$WORK" || fail "cannot enter fixture"
	python3 "$ROOT/scripts/check-tauri.py" || fail "current pins must agree"
	for shell in app apps/ios; do
		python3 - "$shell/src-tauri" <<'PY'
import pathlib, sys, tomllib
shell = pathlib.Path(sys.argv[1])
manifest, lock = shell / "Cargo.toml", shell / "Cargo.lock"
pin = tomllib.loads(manifest.read_text())["dependencies"]["tauri"]["version"]
manifest.write_text(manifest.read_text().replace(pin, "=99.0.0"))
key = 'name = "tauri"\nversion = "'
lock.write_text(lock.read_text().replace(key + pin.lstrip("="), key + "99.0.0"))
PY
		run_capture R python3 "$ROOT/scripts/check-tauri.py"
		assert_eq "$R_RC" 1
		assert_contains "$R_ERR" "$shell/src-tauri: tauri =99.0.0 must match @tauri-apps/api"
		cp "$ROOT/$shell/src-tauri"/Cargo.* "$shell/src-tauri/"
	done
}

run_tests "$0"
