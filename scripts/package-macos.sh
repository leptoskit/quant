#!/bin/bash
set -euo pipefail

app_id=dev.leptoskit.quant
daemon_id=dev.leptoskit.quant.daemon
script_dir="$(cd "$(dirname "$0")" && pwd)"
platform_dir="$(cd "$script_dir/../platforms/macos" && pwd)"
root_dir="$(cd "$platform_dir/../.." && pwd)"
# shellcheck source=scripts/release-common.sh
. "$script_dir/release-common.sh"

die() {
  echo "package-macos: $*" >&2
  exit 1
}

build_number=$(read_build_number "$root_dir/build.json") ||
  die "build.json must contain a single positive integer build"
workspace_version=$(read_workspace_version "$root_dir/Cargo.toml") ||
  die "Cargo.toml workspace.package.version is missing"

expect_plist() {
  local plist=$1 key=$2 type=$3 expected=$4
  [[ "$(plutil -extract "$key" raw -expect "$type" -o - "$plist")" == "$expected" ]] ||
    die "$plist must set $key to $expected"
}

verify_code() {
  local path=$1 id=$2 requirements details
  requirements="identifier \"$id\""
  if [[ $mode == release ]]; then
    # Apple's Developer ID Application requirement, restricted to the release team.
    requirements+=" and anchor apple generic"
    requirements+=" and certificate 1[field.1.2.840.113635.100.6.2.6] exists"
    requirements+=" and certificate leaf[field.1.2.840.113635.100.6.1.13] exists"
    requirements+=" and certificate leaf[subject.OU] = \"$team_id\""
  fi
  codesign --verify --strict --verbose=2 -R="$requirements" "$path"
  details=$(codesign --display --verbose=4 "$path" 2>&1)
  if [[ $mode == release ]]; then
    grep -Eq '^CodeDirectory .*flags=0x[[:xdigit:]]+\([^)]*runtime' <<< "$details" ||
      die "$path must use the hardened runtime"
    grep -q '^Timestamp=' <<< "$details" || die "$path needs a secure timestamp"
  else
    grep -qx 'Signature=adhoc' <<< "$details" || die "$path must be ad-hoc signed"
  fi
}

verify_entitlements() {
  local path=$1 expected=$2
  codesign --display --entitlements - --xml "$path" > "$scratch/entitlements.plist"
  plutil -convert json -r -o "$scratch/entitlements.json" "$scratch/entitlements.plist"
  plutil -convert json -r -o "$scratch/expected.json" "$expected"
  diff -u "$scratch/expected.json" "$scratch/entitlements.json" ||
    die "$path has unexpected entitlements"
}

verify_bundle() {
  local app=$1 contents=$1/Contents info=$1/Contents/Info.plist
  local host=$contents/MacOS/App quant=$contents/MacOS/quant
  local guest=$contents/Resources/app.wasm
  local arch item kind version purpose key
  local daemon_plist=$scratch/daemon.plist

  for item in "$info" "$guest" "$host" "$quant"; do
    [[ -s $item && -f $item && ! -L $item ]] || die "missing bundle file $item"
  done
  [[ -x $host && -x $quant ]] || die "App and quant must be executable"
  [[ "$(file -b "$guest")" == WebAssembly* ]] || die "app.wasm must be a WebAssembly guest"
  expect_plist "$info" CFBundleIdentifier string "$app_id"
  expect_plist "$info" CFBundleExecutable string App
  expect_plist "$info" CFBundlePackageType string APPL
  expect_plist "$info" LSUIElement bool true
  version=$(plutil -extract CFBundleShortVersionString raw -expect string -o - "$info")
  [[ -n $version ]] || die "App bundle version is missing"
  [[ $version == "$workspace_version" ]] ||
    die "App bundle version $version does not match Cargo.toml workspace.package.version $workspace_version"
  expect_plist "$info" CFBundleVersion string "$build_number"

  arch=$(lipo -archs "$host")
  [[ $arch == arm64 || $arch == x86_64 ]] || die "unsupported app architecture: $arch"
  [[ "$(lipo -archs "$quant")" == "$arch" ]] || die "App and quant must target the same architecture"

  # This bundle has two Mach-O files. New executable code needs its own signing policy.
  find "$contents" -type f -print0 > "$scratch/files"
  while IFS= read -r -d '' item; do
    [[ $item == "$host" || $item == "$quant" || $item == "$guest" ]] && continue
    kind=$(file -b "$item")
    [[ ! -x $item && $kind != Mach-O* ]] || die "unexpected executable code: $item"
  done < "$scratch/files"

  codesign --verify --deep --strict --verbose=2 "$app"
  verify_code "$app" "$app_id"
  verify_code "$quant" "$daemon_id"

  xcrun segedit "$quant" -extract __TEXT __info_plist "$daemon_plist"
  expect_plist "$daemon_plist" CFBundleIdentifier string "$daemon_id"
  expect_plist "$daemon_plist" CFBundleExecutable string quant
  expect_plist "$daemon_plist" CFBundleName string whelmo
  expect_plist "$daemon_plist" CFBundleShortVersionString string "$version"
  expect_plist "$daemon_plist" CFBundleVersion string "$version"
  for key in NSMicrophoneUsageDescription NSSpeechRecognitionUsageDescription; do
    purpose=$(plutil -extract "$key" raw -expect string -o - "$daemon_plist")
    [[ $purpose == *[![:space:]]* ]] || die "$key is blank in the CLI Info.plist"
  done

  if [[ $mode == release ]]; then
    verify_entitlements "$app" "$scratch/App.entitlements"
    verify_entitlements "$quant" "$platform_dir/Daemon.entitlements"
    security cms -D -i "$contents/embedded.provisionprofile" -o "$scratch/profile.plist"
    expect_plist "$scratch/profile.plist" ProvisionsAllDevices bool true
    expect_plist "$scratch/profile.plist" 'Entitlements.com\.apple\.application-identifier' string "$team_id.$app_id"
    expect_plist "$scratch/profile.plist" 'Entitlements.com\.apple\.developer\.team-identifier' string "$team_id"
  else
    [[ "$("$quant" --version)" == "quant $version" ]] || die "quant --version does not match the bundle"
  fi
  echo "Verified $mode Quant.app and quant ($arch, $version)"
}

mode=${1:-}
case $mode:$# in
  dev:4) output=$4 ;;
  release:4)
    team_id=$2
    [[ $team_id =~ ^[A-Z0-9]{10}$ ]] || die "expected the release Apple Team ID"
    output=$4
    ;;
  *) die "usage: $0 dev STAGED_APP QUANT_BINARY OUTPUT-dev.zip | release TEAM_ID SIGNED_Quant.app OUTPUT.zip" ;;
esac
[[ $output == *.zip && ! -e $output && ! -L $output ]] || die "expected a new .zip path"
[[ $output == /* ]] || output="./$output"
scratch=$(mktemp -d "${TMPDIR:-/tmp}/quant-package.XXXXXX")
trap 'rm -rf "$scratch"' EXIT

if [[ $mode == dev ]]; then
  [[ $output == *-dev.zip ]] || die "use an output name ending in -dev.zip"
  [[ -d $2/Contents/MacOS && -f $3 && -x $3 ]] || die "expected Leptoskit App.app and quant binary"
  [[ ! -e $2/Contents/embedded.provisionprofile ]] || die "development input includes a provisioning profile"
  app=$scratch/Quant.app
  ditto "$2" "$app"
  [[ ! -L $app/Contents && ! -L $app/Contents/MacOS ]] || die "expected a standard app bundle"
  [[ ! -e $app/Contents/MacOS/quant && ! -L $app/Contents/MacOS/quant ]] || die "staged app already contains quant"
  cp "$3" "$app/Contents/MacOS/quant"
  codesign --force --sign - --identifier "$daemon_id" "$app/Contents/MacOS/quant"
  codesign --force --sign - "$app"
else
  [[ $output != *-dev.zip ]] || die "release archive cannot use a development name"
  app=${3%/}
  [[ $app == /* ]] || app="./$app"
  [[ ${app##*/} == Quant.app && -d $app && ! -L $app ]] || die "expected a signed Quant.app directory"
  sed "s/@TEAM_ID@/$team_id/g" "$platform_dir/App.entitlements" > "$scratch/App.entitlements"
fi

verify_bundle "$app"
ditto -c -k --sequesterRsrc --keepParent "$app" "$scratch/Quant.zip"
ditto -x -k "$scratch/Quant.zip" "$scratch/expanded"
verify_bundle "$scratch/expanded/Quant.app"
mv -n "$scratch/Quant.zip" "$output"
[[ ! -e $scratch/Quant.zip ]] || die "archive already exists at $output"
shasum -a 256 "$output"
