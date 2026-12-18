#!/usr/bin/env bash
# Require a published stable main release before any Android signing credential
# is exposed, or allow a main-only unsigned dry run for manual dispatch.
set -euo pipefail

script_dir=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
# shellcheck source=scripts/store/android/common.sh
source "$script_dir/common.sh"

root=$(android_store_root)
if [[ ${1:-} == --root ]]; then
	[[ $# -eq 2 ]] || android_store_die "usage: validate-release.sh [--root DIR]"
	root=$2
	shift 2
fi
[[ $# -eq 0 ]] || android_store_die "usage: validate-release.sh [--root DIR]"
[[ -d $root ]] || android_store_die "repository root does not exist: $root"

event=${GITHUB_EVENT_NAME:-}
sha=${GITHUB_SHA:-}
ref=${GITHUB_REF:-}
ref_type=${GITHUB_REF_TYPE:-}
ref_name=${GITHUB_REF_NAME:-}
release_tag=${RELEASE_TAG:-}
release_draft=${RELEASE_DRAFT:-}
release_prerelease=${RELEASE_PRERELEASE:-}
default_branch=${DEFAULT_BRANCH:-main}

[[ -n $sha ]] || android_store_die "GITHUB_SHA is required"
[[ -n $default_branch ]] || android_store_die "DEFAULT_BRANCH is required"
[[ $default_branch =~ ^[A-Za-z0-9._/-]+$ ]] || android_store_die "DEFAULT_BRANCH has unexpected characters"

if ! app_version=$(android_store_app_version "$root"); then
	android_store_die "leptoskit.toml does not describe the stable whelmo Android package"
fi
build_number=$(android_store_build_number "$root")
version_code=$(android_store_version_code "$build_number")

android_store_assert_clean_commit "$root" "$sha"

origin_main="refs/remotes/origin/$default_branch"
git -C "$root" rev-parse --verify "$origin_main^{commit}" >/dev/null 2>&1 ||
	android_store_die "missing $origin_main; check out the full history and default branch"

case "$event" in
release)
	[[ $release_draft == false ]] || android_store_die "only published (non-draft) releases may run the store workflow"
	[[ $release_prerelease == false ]] || android_store_die "only stable (non-prerelease) releases may run the store workflow"
	[[ $release_tag =~ ^v([0-9]+\.[0-9]+\.[0-9]+)$ ]] ||
		android_store_die "RELEASE_TAG must be a stable vMAJOR.MINOR.PATCH tag"
	[[ $release_tag == "v$app_version" ]] ||
		android_store_die "release tag $release_tag does not match app.version v$app_version"
	[[ $ref_type == tag && $ref == "refs/tags/$release_tag" && $ref_name == "$release_tag" ]] ||
		android_store_die "release event ref does not name the published tag $release_tag"
	tag_commit=$(git -C "$root" rev-parse --verify "refs/tags/$release_tag^{commit}" 2>/dev/null) ||
		android_store_die "release tag $release_tag is not present in the checkout"
	[[ $tag_commit == "$sha" ]] ||
		android_store_die "release tag $release_tag resolves to $tag_commit, not the event commit $sha"
	git -C "$root" merge-base --is-ancestor "$sha" "$origin_main" ||
		android_store_die "release tag $release_tag does not point to a commit carried by $default_branch"

	upload_cert=$(android_store_normalize_sha256 "${UPLOAD_CERT_SHA256:-}")
	solana_cert=$(android_store_normalize_sha256 "${SOLANA_UPLOAD_CERT_SHA256:-}")
	[[ $upload_cert != "$solana_cert" ]] ||
		android_store_die "the Solana dApp Store signing key must be distinct from the Google Play upload key (fingerprints are equal)"
	dry_run=false
	signing=true
	;;
workflow_dispatch)
	[[ ${INPUT_DRY_RUN:-} == true ]] ||
		android_store_die "manual workflow_dispatch runs are dry-run only and unsigned credential-free; publish a stable GitHub release to sign"
	[[ $ref_type == branch && $ref == "refs/heads/$default_branch" && $ref_name == "$default_branch" ]] ||
		android_store_die "manual dry runs must start from refs/heads/$default_branch"
	main_commit=$(git -C "$root" rev-parse --verify "$origin_main^{commit}") ||
		android_store_die "missing $origin_main; check out the full history and default branch"
	[[ $sha == "$main_commit" ]] ||
		android_store_die "manual dry-run commit $sha is not the current $default_branch commit $main_commit"
	dry_run=true
	signing=false
	;;
*)
	android_store_die "unsupported event '$event'; expected a published release or a main-only manual dry run"
	;;
esac

if [[ -n ${GITHUB_OUTPUT:-} ]]; then
	{
		printf 'dry_run=%s\n' "$dry_run"
		printf 'signing=%s\n' "$signing"
		printf 'app_version=%s\n' "$app_version"
		printf 'version_code=%s\n' "$version_code"
		printf 'package=%s\n' "$ANDROID_STORE_PACKAGE"
	} >>"$GITHUB_OUTPUT"
fi

printf 'release guard passed: package=%s version=%s versionCode=%s dry_run=%s signing=%s commit=%s\n' \
	"$ANDROID_STORE_PACKAGE" "$app_version" "$version_code" "$dry_run" "$signing" "$sha"
