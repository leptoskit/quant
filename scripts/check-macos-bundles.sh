#!/bin/bash
set -euo pipefail
cd "$(dirname "$0")/.."

generated=.leptoskit/macos
app=$generated/App.app
plist=$app/Contents/Info.plist
host=$app/Contents/MacOS/App
guest=$app/Contents/Resources/app.wasm
rust=$generated/registrant.rs
swift=$generated/Sources/GeneratedPlugins.swift
. scripts/release-common.sh
version=$(read_workspace_version Cargo.toml || true)
build=$(read_build_number build.json || true)

fail() { echo "check-macos-bundles: $*" >&2; exit 1; }

expect_key() {
  local key=$1 type=$2 expected=$3 actual
  actual=$(plutil -extract "$key" raw -expect "$type" -o - "$plist")
  [[ $actual == "$expected" ]] || fail "$target $key is $actual, expected $expected"
  printf '%s=%s\n' "$key" "$actual"
}

expect_absent() {
  local pattern=$1
  shift
  local status=0
  LC_ALL=C grep -Ea -q "$pattern" "$@" || status=$?
  [[ $status == 1 ]] || fail "$target expected no match for $pattern in $*"
}

symbols=$(mktemp)
trap 'rm -f "$symbols"' EXIT
[[ -n $version ]] || fail "workspace version is missing"
[[ -n $build ]] || fail "build.json must contain a single positive integer build"
for target in desktop-preview desktop; do
  scripts/build-macos.sh "$target" "$@"
  if [[ $target == desktop ]]; then
    id=dev.leptoskit.quant
    name=whelmo
  else
    id=dev.leptoskit.quant.preview
    name='whelmo Preview'
  fi
  echo "Verifying $target"
  codesign --verify --deep --strict --verbose=2 -R="identifier \"$id\"" "$app"
  expect_key CFBundleIdentifier string "$id"
  expect_key CFBundleName string "$name"
  expect_key CFBundleDisplayName string "$name"
  expect_key CFBundleExecutable string App
  expect_key CFBundlePackageType string APPL
  expect_key CFBundleShortVersionString string "$version"
  expect_key CFBundleVersion string "$build"
  expect_key LSMinimumSystemVersion string 14.0
  expect_key NSPrincipalClass string NSApplication
  expect_key NSHighResolutionCapable bool true
  expect_key CFBundleIconFile string AppIcon
  [[ -s $app/Contents/Resources/AppIcon.icns && -x $host && -s $guest ]] ||
    fail "$target is missing its icon, executable or guest"
  strings -a "$host" > "$symbols"

  if [[ $target == desktop ]]; then
    expect_key LSUIElement bool true
    grep -F 'app.register("quant"' "$rust"
    grep -F 'dispatcher.register(DeviceKeysPlugin' "$swift"
    grep -q 'quant_service' "$symbols"
    grep -q 'DeviceKeysPlugin' "$symbols"
    expect_absent 'UI PREVIEW · ILLUSTRATIVE DATA' "$guest"
  else
    if plutil -extract LSUIElement raw -o - "$plist" >/dev/null 2>&1; then
      fail "$target declares LSUIElement"
    fi
    echo 'LSUIElement=absent'
    expect_absent 'quant_service|app\.register\("quant"|DeviceKeysPlugin' "$rust" "$swift" "$symbols"
    LC_ALL=C grep -a -q -F 'UI PREVIEW · ILLUSTRATIVE DATA' "$guest"
  fi
  shasum -a 256 "$plist" "$host" "$guest"
  echo "Verified $target bundle and registrants"
done
