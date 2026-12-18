#!/usr/bin/env bash
# Offline CI drift checks for the release version, build counter and store wiring.
# Uses Bash, awk, jq and cargo metadata only; no builds, network or new Python.
set -euo pipefail

ROOT=$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)
cd "$ROOT"
WORK=$(mktemp -d "${TMPDIR:-/tmp}/quant-release-sync.XXXXXX")
trap 'rm -rf "$WORK"' EXIT

fail() { printf 'FAIL: %s\n' "$*" >&2; exit 1; }
pass() { printf 'ok - %s\n' "$*"; }
for tool in cargo jq awk grep git sh; do
	command -v "$tool" >/dev/null 2>&1 || fail "required tool is missing: $tool"
done
sh -n scripts/release-common.sh || fail "scripts/release-common.sh must be POSIX sh syntax"
sh -n platforms/macos/quant-macos-info || fail "quant-macos-info must be POSIX sh syntax"
[ ! -e scripts/tests/test_release_sync.py ] || fail "no Python drift test is allowed"

# shellcheck source=scripts/release-common.sh
. "$ROOT/scripts/release-common.sh"

version=$(awk -F '"' '
	/^\[workspace\.package\]$/ { in_workspace = 1; next }
	/^\[/ { in_workspace = 0 }
	in_workspace && $0 ~ /^[[:space:]]*version[[:space:]]*=/ { print $2; exit }
' Cargo.toml)
[[ $version =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]] || fail "Cargo.toml workspace.package.version must be stable X.Y.Z"
app_version=$(awk -F '"' '/^\[app\]$/{s=1;next} /^\[/{s=0} s && $0 ~ /^[[:space:]]*version[[:space:]]*=/{print $2; exit}' leptoskit.toml)
[ "$app_version" = "$version" ] || fail "leptoskit.toml app.version must match Cargo.toml workspace.package.version"
build=$(jq -er '
	if type == "object" and keys == ["build"] and (.build | type == "number") and
		(.build == (.build | floor)) and .build >= 1
	then .build else error("invalid build.json") end
' build.json) || fail "build.json must contain only a positive integer build"
[[ $build =~ ^[1-9][0-9]*$ ]] || fail "build.json build must be a positive integer"
[ "$(read_build_number build.json)" = "$build" ] || fail "shared read_build_number must read build.json"
pass "workspace/app versions and build.json counter are synchronized"

metadata=$(cargo metadata --no-deps --locked --offline --format-version 1)
package_count=$(jq -r '.packages | length' <<<"$metadata")
[ "$package_count" -gt 0 ] || fail "cargo metadata found no workspace packages"
jq -e --arg v "$version" 'all(.packages[]; .version == $v)' <<<"$metadata" >/dev/null ||
	fail "every Cargo workspace package must inherit version $version"
jq -r '.packages[] | [.name, .version, .manifest_path] | @tsv' <<<"$metadata" >"$WORK/packages.tsv"
[ "$(wc -l <"$WORK/packages.tsv" | tr -d ' ')" -eq "$package_count" ] ||
	fail "cargo metadata package names are not unique"
while IFS=$'\t' read -r name pkg_version manifest; do
	[ -f "$manifest" ] || fail "workspace manifest is missing: $manifest"
	grep -Eq '^[[:space:]]*version\.workspace[[:space:]]*=[[:space:]]*true[[:space:]]*$|^[[:space:]]*version[[:space:]]*=[[:space:]]*\{[[:space:]]*workspace[[:space:]]*=[[:space:]]*true[[:space:]]*\}[[:space:]]*$' "$manifest" ||
		fail "$manifest must inherit the workspace version"
done <"$WORK/packages.tsv"
jq -r '.packages[] | [.name, .version] | @tsv' <<<"$metadata" | LC_ALL=C sort >"$WORK/expected-lock.tsv"

if ! awk '
	function finish() {
		if (name == "") return
		if (name ~ /^(quant_[a-z0-9_]+|landing(_[a-z0-9_]+)?|relay(_db)?)$/) {
			if (seen[name]) duplicate = 1
			seen[name] = 1
			print name "\t" version
			if (after != "dependencies" && after != "blank") bad_after = 1
		}
		name = ""; version = ""; after = ""; have_version = 0
	}
	/^\[\[package\]\]$/ { finish(); next }
	/^name = "/ { name = $0; sub(/^name = "/, "", name); sub(/"$/, "", name); next }
	/^version = "/ { version = $0; sub(/^version = "/, "", version); sub(/"$/, "", version); have_version = 1; next }
	/^dependencies = / { if (have_version && after == "") after = "dependencies"; next }
	/^source = / { if (have_version && after == "") after = "source"; next }
	/^$/ { if (have_version && after == "") after = "blank"; next }
	END {
		finish()
		if (duplicate || bad_after) exit 1
	}
' Cargo.lock | LC_ALL=C sort >"$WORK/lock-local.tsv"; then
	fail "Cargo.lock local entries must be unique and have dependencies or a blank line after version"
fi
if ! diff -u "$WORK/expected-lock.tsv" "$WORK/lock-local.tsv" >"$WORK/lock.diff"; then
	cat "$WORK/lock.diff" >&2
	fail "Cargo.lock local entries must match cargo metadata workspace packages with no third-party names"
fi
[ "$(wc -l <"$WORK/lock-local.tsv" | tr -d ' ')" -eq "$package_count" ] ||
	fail "Cargo.lock local entry count must match cargo metadata ($package_count)"
pass "cargo metadata, workspace inheritance and Cargo.lock local entries match ($package_count packages)"

[ "$(grep -E '^\[package\.[A-Za-z0-9_-]+\]$' monochange.toml)" = '[package.quant_app]' ] ||
	fail "monochange.toml must declare only the quant_app release owner"
for required in \
	'path = "crates/quant_app"' \
	'type = "cargo"' \
	'version_format = "primary"' \
	'tag = true' \
	'release = true' \
	'fields = ["workspace.package.version"]' \
	'fields = ["app.version"]' \
	'enabled = false' \
	'file = "build.json"' \
	'field = "build"' \
	'on_release = "increment"' \
	'reset = "never"'; do
	grep -Fq -- "$required" monochange.toml || fail "monochange.toml is missing $required"
done
grep -Fq 'version = "(?<version>\d+\.\d+\.\d+)"\n(?:dependencies =|\n)' monochange.toml ||
	fail "Cargo.lock versioned_files regex must require dependencies or a blank line after version"
grep -Fxq '/.monochange/local/' .gitignore || fail ".gitignore must ignore .monochange/local/"
pass "monochange config is minimal and protects Cargo.lock regex from third-party matches"

for script in \
	scripts/check-macos-bundles.sh \
	scripts/package-macos.sh \
	scripts/store/android/common.sh \
	scripts/store/ios/build.sh \
	scripts/store/ios/verify.sh \
	scripts/store/macos/build.sh \
	scripts/store/macos/sign.sh \
	scripts/store/macos/verify.sh \
	platforms/macos/quant-macos-info; do
	[ -f "$script" ] || fail "release script is missing: $script"
	grep -Fq 'release-common.sh' "$script" || fail "$script must source scripts/release-common.sh"
	if grep -Eq '^[[:space:]]*read_build_number\(\)' "$script"; then
		fail "$script must not redefine read_build_number"
	fi
done
grep -Eq '^read_build_number\(\)' scripts/release-common.sh || fail "shared read_build_number helper is missing"
grep -Eq '^require_workspace_version\(\)' scripts/release-common.sh || fail "shared workspace version helper is missing"
grep -Fq 'android_store_build_number' scripts/store/android/common.sh || fail "Android build-number wrapper is missing"
for script in scripts/store/android/validate-release.sh scripts/store/android/build-and-verify.sh scripts/store/android/package-artifacts.sh; do
	grep -Fq 'android_store_build_number' "$script" || fail "$script must use the checked-in build counter"
done
for test in scripts/tests/test-ios-store.sh scripts/tests/test-macos-store.sh scripts/tests/test-android-store.sh; do
	grep -Fq 'cp "$ROOT/scripts/release-common.sh"' "$test" ||
		fail "$test must copy scripts/release-common.sh into its fixture repository"
done
! grep -Fq 'PHONE_VERSION_CODE' scripts/store/android/validate-release.sh ||
	fail "Android scripts must not read retired version-code variables"
pass "shared release helper is wired into scripts and copied into test fixtures"

for wf in .github/workflows/ios-store.yml .github/workflows/macos-store.yml; do
	for required in 'build.json' 'workspace.package.version' 'reject_multiline'; do
		grep -Fq "$required" "$wf" || fail "$wf is missing $required"
	done
	for forbidden in run_number RUN_NUMBER INPUT_BUILD_NUMBER inputs.build_number '--build-number'; do
		! grep -Fq -- "$forbidden" "$wf" || fail "$wf still uses retired build input $forbidden"
	done
done
for required in 'git merge-base --is-ancestor' 'reject_multiline' 'write_output commit'; do
	grep -Fq -- "$required" .github/workflows/ios-store.yml || fail "ios-store workflow guard is missing $required"
	grep -Fq -- "$required" .github/workflows/macos-store.yml || fail "macos-store workflow guard is missing $required"
done
for forbidden in PHONE_VERSION_CODE ANDROID_PHONE_VERSION_CODE phone_version_code vars.ANDROID_PHONE; do
	! grep -Fq "$forbidden" .github/workflows/android-store.yml ||
		fail "android-store workflow still uses retired version-code variable $forbidden"
done
grep -Fq 'build.json' docs/store/android-ci.md || fail "android-ci docs are missing build.json"
! grep -Fq '<key>CFBundleVersion</key><string>1</string>' platforms/macos/quant-macos-info ||
	fail "macOS generator must not hardcode CFBundleVersion 1"
! grep -Fq 'CFBundleVersion string 1' scripts/check-macos-bundles.sh ||
	fail "macOS bundle check must not hardcode CFBundleVersion 1"
pass "workflows, guards, docs and generator consume the checked-in build counter"

for required in \
	'Changeset' 'Prepare' 'Tag' 'Manual replacement increments' 'Apple 1.0 exception' \
	'Play code history' 'monochange preview' 'monochange prepare' 'quant_app' \
	'build.json' 'Wear OS' 'separate Wear OS codes' 'Never retag an existing release'; do
	grep -Fq -- "$required" docs/release.md || fail "docs/release.md is missing $required"
done
grep -Fq 'release.md' docs/deployment-plan.md || fail "deployment-plan must link release.md"
for doc in docs/store/ios-ci.md docs/store/macos-ci.md docs/store/android-ci.md; do
	grep -Fq 'build.json' "$doc" || fail "$doc is missing build.json"
done
! grep -Fq 'ANDROID_PHONE_VERSION_CODE' docs/store/android-ci.md ||
	fail "android-ci docs must not claim a retired version-code variable"
pass "release runbook documents Apple baseline, Play history, separate Wear OS codes and no retagging"

printf 'all release sync tests passed\n'
