#!/usr/bin/env bash
# Build the signed Quant phone release with the supported LeptosKit Gradle
# build, verify the artifact, and stage only that artifact outside the checkout.
# --dry-run validates the package/version/build contract without credentials,
# signing or a build.
set -euo pipefail
if [[ -n ${OP_SERVICE_ACCOUNT_TOKEN+x} ]]; then
	printf 'build-and-verify.sh: refusing to run with OP_SERVICE_ACCOUNT_TOKEN present in the build environment\n' >&2
	exit 1
fi
umask 077

script_dir=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
# shellcheck source=scripts/store/android/common.sh
source "$script_dir/common.sh"

usage() {
	echo "usage: build-and-verify.sh [--dry-run] <play|solana> <output-directory>" >&2
	exit 64
}

dry_run=false
if [[ ${1:-} == --dry-run ]]; then
	dry_run=true
	shift
fi
[[ $# -eq 2 ]] || usage
target=$1
output_dir=$2
case "$target" in
play | solana) ;;
*) usage ;;
esac

root=$(android_store_root)
[[ -d $root ]] || android_store_die "repository root does not exist: $root"
android_store_assert_outside_repo "$root" "$output_dir"
if [[ -e $output_dir || -L $output_dir ]]; then
	[[ -d $output_dir && ! -L $output_dir ]] ||
		android_store_die "output path exists and is not a directory: $output_dir"
	[[ -z $(find "$output_dir" -mindepth 1 -maxdepth 1 -print) ]] ||
		android_store_die "output directory must be empty to avoid duplicate artifacts: $output_dir"
else
	mkdir -p "$output_dir"
fi

if ! app_version=$(android_store_app_version "$root"); then
	android_store_die "leptoskit.toml does not describe the stable whelmo Android package"
fi
build_number=$(android_store_build_number "$root")
version_code=$(android_store_version_code "$build_number")
android_store_assert_clean_commit "$root"

gradle="$root/platforms/android/app/build.gradle.kts"
android_store_regular_file "$gradle" "Android Gradle build file"
for required in \
	'LEPTOSKIT_ANDROID_KEYSTORE' \
	'leptoskit.versionCode' \
	'applicationId = "dev.leptoskit.quant"' \
	'namespace = "dev.leptoskit.quant"' \
	'minSdk = 26' \
	'targetSdk = 36' \
	'compileSdk = 36'; do
	grep -Fq -- "$required" "$gradle" ||
		android_store_die "platforms/android/app/build.gradle.kts no longer supports the required release signing/build contract ($required)"
done

if [[ $dry_run == true ]]; then
	value=""
	for name in \
		LEPTOSKIT_ANDROID_KEYSTORE \
		LEPTOSKIT_ANDROID_KEYSTORE_BASE64 \
		LEPTOSKIT_ANDROID_KEYSTORE_PASSWORD \
		LEPTOSKIT_ANDROID_KEY_ALIAS \
		LEPTOSKIT_ANDROID_KEY_PASSWORD \
		LEPTOSKIT_SOLANA_KEYSTORE_BASE64 \
		LEPTOSKIT_SOLANA_KEYSTORE_PASSWORD \
		LEPTOSKIT_SOLANA_KEY_ALIAS \
		LEPTOSKIT_SOLANA_KEY_PASSWORD \
		OP_SERVICE_ACCOUNT_TOKEN; do
		eval "value=\${$name:-}"
		[[ -z $value ]] ||
			android_store_die "unsigned dry run must not receive credential variable $name"
	done
	printf 'Dry run (unsigned): package=%s version=%s versionCode=%s target=%s; validated contract only, no build, signing or artifact staging executed\n' \
		"$ANDROID_STORE_PACKAGE" "$app_version" "$version_code" "$target"
	exit 0
fi

require_nonempty() {
	local name=$1 value
	eval "value=\${$name:-}"
	[[ -n $value ]] || android_store_die "missing required credential input: $name"
}

require_base64() {
	local name=$1 value cleaned
	eval "value=\${$name:-}"
	require_nonempty "$name"
	cleaned=$(printf '%s' "$value" | tr -d '[:space:]')
	[[ $cleaned =~ ^[A-Za-z0-9+/]{4,}={0,2}$ ]] ||
		android_store_die "$name must be base64-encoded keystore bytes"
	printf '%s' "$cleaned" | android_store_base64_decode >/dev/null 2>&1 ||
		android_store_die "$name is not valid base64"
}

require_alias() {
	local name=$1 value
	eval "value=\${$name:-}"
	require_nonempty "$name"
	if [[ $(android_store_lowercase "$value") == androiddebugkey ]]; then
		android_store_die "$name names Android's debug key, which no store accepts"
	fi
}

if [[ $target == play ]]; then
	[[ -z ${LEPTOSKIT_SOLANA_KEYSTORE_BASE64:-} &&
		-z ${LEPTOSKIT_SOLANA_KEYSTORE_PASSWORD:-} &&
		-z ${LEPTOSKIT_SOLANA_KEY_ALIAS:-} &&
		-z ${LEPTOSKIT_SOLANA_KEY_PASSWORD:-} ]] ||
		android_store_die "Play build profile must not receive Solana signing credentials"
	require_base64 LEPTOSKIT_ANDROID_KEYSTORE_BASE64
	require_nonempty LEPTOSKIT_ANDROID_KEYSTORE_PASSWORD
	require_alias LEPTOSKIT_ANDROID_KEY_ALIAS
	require_nonempty LEPTOSKIT_ANDROID_KEY_PASSWORD
	[[ -z ${LEPTOSKIT_ANDROID_KEYSTORE:-} ]] ||
		android_store_die "use LEPTOSKIT_ANDROID_KEYSTORE_BASE64 rather than a keystore path"
	cert=$(android_store_normalize_sha256 "${UPLOAD_CERT_SHA256:-}")
	artifact_rel="app/build/outputs/bundle/release/app-release.aab"
	artifact_ext=aab
	verify_kind=aab
else
	[[ -z ${LEPTOSKIT_ANDROID_KEYSTORE_BASE64:-} &&
		-z ${LEPTOSKIT_ANDROID_KEYSTORE_PASSWORD:-} &&
		-z ${LEPTOSKIT_ANDROID_KEY_ALIAS:-} &&
		-z ${LEPTOSKIT_ANDROID_KEY_PASSWORD:-} &&
		-z ${LEPTOSKIT_ANDROID_KEYSTORE:-} ]] ||
		android_store_die "Solana build must use its own isolated signing key, not the Play signing environment"
	require_base64 LEPTOSKIT_SOLANA_KEYSTORE_BASE64
	require_nonempty LEPTOSKIT_SOLANA_KEYSTORE_PASSWORD
	require_alias LEPTOSKIT_SOLANA_KEY_ALIAS
	require_nonempty LEPTOSKIT_SOLANA_KEY_PASSWORD
	cert=$(android_store_normalize_sha256 "${SOLANA_UPLOAD_CERT_SHA256:-}")
	artifact_rel="app/build/outputs/apk/release/app-release.apk"
	artifact_ext=apk
	verify_kind=apk
fi

leptoskit_bin=${LEPTOSKIT_BIN:-leptoskit}
command -v "$leptoskit_bin" >/dev/null 2>&1 ||
	android_store_die "the pinned LeptosKit CLI is not available as $leptoskit_bin"

if [[ $target == solana ]]; then
	# Gradle's generated script reads the LEPTOSKIT_ANDROID_* names. Pass the
	# dApp Store key to this one child process under those names without
	# placing the values on a command line. The Play variables stay absent.
	(
		export LEPTOSKIT_ANDROID_KEYSTORE_BASE64=$LEPTOSKIT_SOLANA_KEYSTORE_BASE64
		export LEPTOSKIT_ANDROID_KEYSTORE_PASSWORD=$LEPTOSKIT_SOLANA_KEYSTORE_PASSWORD
		export LEPTOSKIT_ANDROID_KEY_ALIAS=$LEPTOSKIT_SOLANA_KEY_ALIAS
		export LEPTOSKIT_ANDROID_KEY_PASSWORD=$LEPTOSKIT_SOLANA_KEY_PASSWORD
		unset LEPTOSKIT_SOLANA_KEYSTORE_BASE64 LEPTOSKIT_SOLANA_KEYSTORE_PASSWORD
		unset LEPTOSKIT_SOLANA_KEY_ALIAS LEPTOSKIT_SOLANA_KEY_PASSWORD
		cd "$root"
		"$leptoskit_bin" --app-target android build --release --build-number "$version_code"
	)
else
	(
		cd "$root"
		"$leptoskit_bin" --app-target android build --release --build-number "$version_code"
	)
fi
android_store_assert_clean_commit "$root"

artifact="$root/platforms/android/$artifact_rel"
android_store_regular_file "$artifact" "built $verify_kind artifact"
if [[ -e $root/platforms/android/app/build/outputs/apk/release/app-release-unsigned.apk ]]; then
	android_store_die "Gradle produced an unsigned release APK; the signing contract is broken"
fi

bash "$script_dir/verify-artifacts.sh" "$verify_kind" "$artifact" "$version_code" "$app_version" "$cert"

staged="$output_dir/quant-$app_version-$version_code.$artifact_ext"
[[ ! -e $staged && ! -L $staged ]] || android_store_die "staged artifact already exists: $staged"
install -m 0644 "$artifact" "$staged"
android_store_regular_file "$staged" "staged $verify_kind artifact"
cmp -s "$artifact" "$staged" || android_store_die "staged artifact differs from the verified build output"
printf 'Staged %s artifact: %s\n' "$target" "$staged"
