#!/usr/bin/env bash
# Add release checksums and secret-free metadata to a verified artifact, and
# refuse to package anything except the single expected signed artifact.
set -euo pipefail

script_dir=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
# shellcheck source=scripts/store/android/common.sh
source "$script_dir/common.sh"

usage() {
	echo "usage: package-artifacts.sh <play|solana> <stage-directory>" >&2
	exit 64
}

[[ $# -eq 2 ]] || usage
target=$1
stage_dir=$2
case "$target" in
play | solana) ;;
*) usage ;;
esac

root=$(android_store_root)
[[ -d $root ]] || android_store_die "repository root does not exist: $root"
root=$(cd "$root" && pwd -P)
[[ -d $stage_dir && ! -L $stage_dir ]] ||
	android_store_die "stage directory must be a real directory: $stage_dir"
stage_real=$(cd "$stage_dir" && pwd -P)
if [[ $stage_real == "$root" || $stage_real == "$root"/* ]]; then
	android_store_die "stage directory must be outside the repository checkout: $stage_dir"
fi

value=""
for name in $(compgen -e | grep -E '^(LEPTOSKIT_(ANDROID|SOLANA)_|OP_SERVICE_ACCOUNT_TOKEN$)' || true); do
	eval "value=\${$name:-}"
	[[ -z $value ]] ||
		android_store_die "refusing to package while secret environment variable $name is present"
done

if ! app_version=$(android_store_app_version "$root"); then
	android_store_die "leptoskit.toml does not describe the stable whelmo Android package"
fi
build_number=$(android_store_build_number "$root")
version_code=$(android_store_version_code "$build_number")
if [[ $target == play ]]; then
	cert=$(android_store_normalize_sha256 "${UPLOAD_CERT_SHA256:-}")
	artifact_name="quant-$app_version-$version_code.aab"
	signing_kind="google-play-upload"
else
	cert=$(android_store_normalize_sha256 "${SOLANA_UPLOAD_CERT_SHA256:-}")
	artifact_name="quant-$app_version-$version_code.apk"
	signing_kind="solana-dapp-store"
fi

if [[ -n $(find "$stage_dir" -mindepth 1 -type l -print) ]]; then
	android_store_die "stage directory must not contain symlinks"
fi
if [[ -n $(find "$stage_dir" -mindepth 1 ! -type f -print) ]]; then
	android_store_die "stage directory must contain only regular files"
fi

actual_entries=$(find "$stage_dir" -mindepth 1 -maxdepth 1 -type f -exec basename {} \; | LC_ALL=C sort)
if [[ $actual_entries != "$artifact_name" ]]; then
	android_store_die "stage directory must contain only $artifact_name before packaging; found: $actual_entries"
fi

artifact="$stage_dir/$artifact_name"
android_store_regular_file "$artifact" "staged artifact"

commit=${EXPECTED_COMMIT:-${GITHUB_SHA:-}}
if [[ -z $commit ]]; then
	commit=$(git -C "$root" rev-parse --verify HEAD 2>/dev/null) ||
		android_store_die "cannot record the release commit: set EXPECTED_COMMIT or GITHUB_SHA"
fi
[[ $commit =~ ^[0-9a-f]{40}$ ]] ||
	android_store_die "release commit must be a 40-hex SHA, got '$commit'"
release_name=${RELEASE_TAG:-}
if [[ -z $release_name && ${GITHUB_EVENT_NAME:-} == release ]]; then
	release_name=${GITHUB_REF_NAME:-}
fi
release_name=${release_name:-dry-run}
[[ $release_name =~ ^(dry-run|v[0-9]+\.[0-9]+\.[0-9]+)$ ]] ||
	android_store_die "unexpected release tag value: $release_name"

sha=$(android_store_sha256 "$artifact")
printf '%s  %s\n' "$sha" "$artifact_name" >"$stage_dir/SHA256SUMS"
jq -n \
	--arg package "$ANDROID_STORE_PACKAGE" \
	--arg app_version "$app_version" \
	--argjson version_code "$version_code" \
	--arg artifact "$artifact_name" \
	--arg sha256 "$sha" \
	--arg signing "$signing_kind" \
	--arg certificate_sha256 "$cert" \
	--arg commit "$commit" \
	--arg release "$release_name" \
	--arg event "${GITHUB_EVENT_NAME:-local}" \
	'{
		schema: 1,
		package: $package,
		app_version: $app_version,
		version_code: $version_code,
		artifact: $artifact,
		sha256: $sha256,
		signing: $signing,
		certificate_sha256: $certificate_sha256,
		commit: $commit,
		release: $release,
		event: $event
	}' >"$stage_dir/metadata.json"

if [[ -n $(find "$stage_dir" -mindepth 1 -type l -print) ]]; then
	android_store_die "stage directory gained a symlink while packaging"
fi
actual_entries=$(find "$stage_dir" -mindepth 1 -maxdepth 1 -type f -exec basename {} \; | LC_ALL=C sort)
expected_entries=$(printf '%s\n' metadata.json SHA256SUMS "$artifact_name" | LC_ALL=C sort)
[[ $actual_entries == "$expected_entries" ]] ||
	android_store_die "stage directory contains unexpected files after packaging: $actual_entries"
android_store_sha256sum_check "$stage_dir" SHA256SUMS >/dev/null ||
	android_store_die "SHA256SUMS verification failed for $stage_dir"

printf 'Packaged %s artifact %s (sha256=%s, release=%s)\n' "$target" "$artifact_name" "$sha" "$release_name"
