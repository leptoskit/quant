#!/usr/bin/env bash
# Reject unreadable archives, duplicate entries, path traversal and signing
# material in an AAB or APK. Uses the JDK jar tool to enumerate entries.
set -euo pipefail

script_dir=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
# shellcheck source=scripts/store/android/common.sh
source "$script_dir/common.sh"

usage() {
	echo "usage: check-archive.sh <artifact.aab|artifact.apk>" >&2
	exit 64
}

[[ $# -eq 1 ]] || usage
artifact=$1
android_store_regular_file "$artifact" "archive"

jar_bin=${JAR_BIN:-jar}
command -v "$jar_bin" >/dev/null 2>&1 ||
	android_store_die "the JDK jar tool is required as $jar_bin"

if ! listing=$("$jar_bin" --list --file "$artifact" 2>/dev/null); then
	android_store_die "archive-check: $artifact is not a readable ZIP/JAR archive"
fi
[[ -n $listing ]] || android_store_die "archive-check: $artifact has no entries"

entries=()
while IFS= read -r entry; do
	entries+=("$entry")
done <<<"$listing"
duplicates=$(printf '%s\n' "${entries[@]}" | LC_ALL=C sort | uniq -d | head -n 10 | paste -sd ',' -)
[[ -z $duplicates ]] ||
	android_store_die "archive-check: $artifact has duplicate entries: $duplicates"

forbidden=()
for name in "${entries[@]}"; do
	if [[ $name == /* || $name =~ (^|/)\.\.(/|$) ]]; then
		forbidden+=("$name (path traversal)")
		continue
	fi
	base=$(android_store_lowercase "${name##*/}")
	case "$base" in
	.env | keystore.properties | local.properties | signing.properties | id_rsa | id_ed25519)
		forbidden+=("$name (signing material)")
		;;
	*.jks | *.keystore | *.p12 | *.pfx | *.pem | *.key)
		forbidden+=("$name (signing material)")
		;;
	esac
done

if [[ ${#forbidden[@]} -gt 0 ]]; then
	summary=$(printf '%s\n' "${forbidden[@]}" | LC_ALL=C sort -u | head -n 10 | paste -sd ',' -)
	android_store_die "archive-check: $artifact contains forbidden entries: $summary"
fi

printf 'archive ok: %d entries, no duplicates, no signing material\n' "${#entries[@]}"
