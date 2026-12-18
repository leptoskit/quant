#!/usr/bin/env bash
# Shared checks for the scripts under scripts/store/android/.
# This file is sourced; it holds no credentials and makes no network calls.

# shellcheck source=scripts/release-common.sh
source "$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)/../../release-common.sh"

# These names are consumed by the other scripts that source this file.
# shellcheck disable=SC2034
ANDROID_STORE_PACKAGE="dev.leptoskit.quant"
# shellcheck disable=SC2034
ANDROID_STORE_MIN_SDK=26
# shellcheck disable=SC2034
ANDROID_STORE_TARGET_SDK=36
# shellcheck disable=SC2034
ANDROID_STORE_ABI="arm64-v8a"
ANDROID_STORE_MAX_VERSION_CODE=2100000000

android_store_die() {
	printf '%s: %s\n' "${0##*/}" "$*" >&2
	exit 1
}

android_store_root() {
	if [[ -n ${QUANT_ROOT:-} ]]; then
		printf '%s\n' "$QUANT_ROOT"
		return
	fi
	local here
	here=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
	cd "$here/../../.." && pwd
}

android_store_normalize_sha256() {
	local raw=${1:-} normalized
	normalized=$(printf '%s' "$raw" | LC_ALL=C tr -d '[:space:]:' | LC_ALL=C tr 'A-F' 'a-f')
	[[ $normalized =~ ^[0-9a-f]{64}$ ]] ||
		android_store_die "expected a 64-hex SHA-256 fingerprint (optionally colon-separated)"
	printf '%s\n' "$normalized"
}

android_store_build_number() {
	local root=${1:-} file
	[[ -n $root ]] || android_store_die "repository root is missing"
	file="$root/build.json"
	android_store_regular_file "$file" "build.json"
	read_build_number "$file" ||
		android_store_die "build.json must contain a single positive integer build"
}

android_store_version_code() {
	local raw=${1:-} value
	[[ $raw =~ ^[1-9][0-9]{0,9}$ ]] ||
		android_store_die "version code must be a positive integer without leading zeroes"
	value=$((10#$raw))
	(( value >= 1 && value <= ANDROID_STORE_MAX_VERSION_CODE )) ||
		android_store_die "version code must be between 1 and $ANDROID_STORE_MAX_VERSION_CODE"
	printf '%s\n' "$value"
}

android_store_lowercase() {
	printf '%s' "$1" | LC_ALL=C tr '[:upper:]' '[:lower:]'
}

android_store_sha256() {
	local file=$1
	if command -v sha256sum >/dev/null 2>&1; then
		sha256sum "$file" | awk '{print $1}'
	elif command -v shasum >/dev/null 2>&1; then
		shasum -a 256 "$file" | awk '{print $1}'
	elif command -v openssl >/dev/null 2>&1; then
		openssl dgst -sha256 "$file" | awk '{print $NF}'
	else
		android_store_die "no SHA-256 tool found (expected sha256sum, shasum or openssl)"
	fi
}

android_store_sha256sum_check() {
	local directory=$1 manifest=${2:-SHA256SUMS}
	local line expected name actual status=0
	[[ -f $directory/$manifest && ! -L $directory/$manifest ]] ||
		android_store_die "checksum manifest is missing: $directory/$manifest"
	while IFS= read -r line || [[ -n $line ]]; do
		[[ -n $line ]] || continue
		case "$line" in
		*'  '*) ;;
		*) android_store_die "malformed checksum entry: $line" ;;
		esac
		expected=${line%%  *}
		name=${line#*  }
		[[ $name != */* && $name != . && $name != .. ]] ||
			android_store_die "unexpected checksum path: $name"
		actual=$(android_store_sha256 "$directory/$name")
		if [[ $actual != "$expected" ]]; then
			printf '%s: FAILED\n' "$name" >&2
			status=1
		fi
	done <"$directory/$manifest"
	return "$status"
}

android_store_base64_decode() {
	if printf '' | base64 -d >/dev/null 2>&1; then
		base64 -d
	else
		base64 -D
	fi
}

# Read a single basic-string value from an exact TOML section with awk and
# Bash only. The repository manifest uses simple section/key entries, so reject
# anything that is not one unambiguous quoted string.
android_store_toml_string() {
	local file=$1 section=$2 key=$3
	awk -v section="$section" -v key="$key" '
		BEGIN { in_section = 0; count = 0; value = "" }
		{
			line = $0
			sub(/\r$/, "", line)
			if (line ~ /^[[:space:]]*$/ || line ~ /^[[:space:]]*#/) next
			if (line ~ /^[[:space:]]*\[/) {
				header = line
				sub(/^[[:space:]]*\[/, "", header)
				sub(/\].*$/, "", header)
				gsub(/[[:space:]]/, "", header)
				in_section = (header == section)
				next
			}
			if (!in_section) next
			if (line ~ ("^[[:space:]]*" key "[[:space:]]*=")) {
				sub(("^[[:space:]]*" key "[[:space:]]*=[[:space:]]*"), "", line)
				if (line !~ /^"[^"\\]*"/) exit 2
				rest = substr(line, 2)
				end = index(rest, "\"")
				if (end == 0) exit 2
				value = substr(rest, 1, end - 1)
				tail = substr(rest, end + 1)
				if (tail !~ /^[[:space:]]*(#.*)?$/) exit 2
				count++
			}
		}
		END {
			if (count != 1) exit 3
			print value
		}
	' "$file"
}

android_store_app_version() {
	local root=${1:-} toml workspace_toml version workspace_version workspace_status platform package
	[[ -n $root ]] || android_store_die "repository root is missing"
	toml="$root/leptoskit.toml"
	android_store_regular_file "$toml" "leptoskit.toml"
	workspace_toml="$root/Cargo.toml"
	android_store_regular_file "$workspace_toml" "Cargo.toml"
	if ! version=$(android_store_toml_string "$toml" app version); then
		android_store_die "leptoskit.toml has no single [app].version string"
	fi
	if [[ ! $version =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]]; then
		android_store_die "leptoskit.toml [app].version must be a stable X.Y.Z version: $version"
	fi
	workspace_status=0
	workspace_version=$(require_workspace_version "$workspace_toml" "$version") ||
		workspace_status=$?
	case "$workspace_status" in
	0) ;;
	2)
		android_store_die "Cargo.toml [workspace.package].version $workspace_version does not match leptoskit.toml [app].version $version"
		;;
	*)
		android_store_die "Cargo.toml has no single [workspace.package].version string"
		;;
	esac
	if ! platform=$(android_store_toml_string "$toml" targets.android platform); then
		android_store_die "leptoskit.toml has no single [targets.android].platform string"
	fi
	[[ $platform == android ]] ||
		android_store_die "leptoskit.toml [targets.android].platform must be android"
	if ! package=$(android_store_toml_string "$toml" targets.android.native package_id); then
		android_store_die "leptoskit.toml has no single [targets.android.native].package_id string"
	fi
	[[ $package == "$ANDROID_STORE_PACKAGE" ]] ||
		android_store_die "targets.android.native.package_id must be $ANDROID_STORE_PACKAGE, got '$package'"
	printf '%s\n' "$version"
}

android_store_regular_file() {
	local path=$1 label=${2:-file}
	[[ -f $path && ! -L $path ]] || android_store_die "$label must be a regular, non-symlink file: $path"
	[[ -s $path ]] || android_store_die "$label is empty: $path"
}

android_store_assert_clean_commit() {
	local root=$1 expected=${2:-${EXPECTED_COMMIT:-}} head
	head=$(git -C "$root" rev-parse --verify HEAD) || android_store_die "repository has no HEAD commit"
	if [[ -n $expected && $head != "$expected" ]]; then
		android_store_die "checked-out commit $head does not match the validated commit $expected"
	fi
	if ! git -C "$root" diff --quiet --; then
		android_store_die "working tree is not clean: tracked files have local modifications; refusing to build or advertise unrelated changes"
	fi
	if [[ -n $(git -C "$root" status --porcelain --untracked-files=all) ]]; then
		android_store_die "working tree is not clean; refusing to build or advertise unrelated changes"
	fi
}

android_store_resolve_path() {
	local path=$1 dir suffix="" base resolved
	[[ -n $path ]] || return 1
	if [[ $path != /* ]]; then
		path="$PWD/$path"
	fi
	dir=$path
	while [[ ! -e $dir && ! -L $dir ]]; do
		base=${dir##*/}
		if [[ $dir == / ]]; then
			break
		fi
		suffix="/$base$suffix"
		dir=${dir%/*}
		[[ -n $dir ]] || dir=/
	done
	if [[ -d $dir ]]; then
		resolved=$(cd "$dir" 2>/dev/null && pwd -P) || return 1
		printf '%s%s\n' "$resolved" "$suffix"
	elif [[ -e $dir || -L $dir ]]; then
		resolved=$(cd "$(dirname "$dir")" 2>/dev/null && pwd -P) || return 1
		printf '%s/%s%s\n' "$resolved" "$(basename "$dir")" "$suffix"
	else
		printf '%s%s\n' "$dir" "$suffix"
	fi
}

android_store_assert_outside_repo() {
	local root=$1 destination=$2 root_real destination_real
	root_real=$(cd "$root" && pwd -P)
	destination_real=$(android_store_resolve_path "$destination") ||
		android_store_die "could not resolve destination path: $destination"
	if [[ $destination_real == "$root_real" || $destination_real == "$root_real"/* ]]; then
		android_store_die "destination must be outside the repository checkout: $destination"
	fi
}
