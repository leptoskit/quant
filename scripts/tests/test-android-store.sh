#!/usr/bin/env bash
# Offline tests for the Quant Android signing/verification workflow, scripts
# and MonoSecret manifest. No network calls, downloads, builds, credentials or
# repository edits. Fixtures use Bash, jq and JDK tools only.
set -euo pipefail

ROOT=$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)
WORKFLOW="$ROOT/.github/workflows/android-store.yml"
MANIFEST="$ROOT/scripts/store/android/monosecret.toml"
DOC="$ROOT/docs/store/android-ci.md"
VALIDATE="$ROOT/scripts/store/android/validate-release.sh"
VERIFY="$ROOT/scripts/store/android/verify-artifacts.sh"
BUILD="$ROOT/scripts/store/android/build-and-verify.sh"
PACKAGE="$ROOT/scripts/store/android/package-artifacts.sh"
ARCHIVE_CHECK="$ROOT/scripts/store/android/check-archive.sh"

for tool in java javac jar jq git; do
	command -v "$tool" >/dev/null 2>&1 || {
		printf 'FAIL: required test tool is missing: %s\n' "$tool" >&2
		exit 1
	}
done
if command -v sha256sum >/dev/null 2>&1; then
	sha256_tool=sha256sum
	sha256_path=$(command -v sha256sum)
elif command -v shasum >/dev/null 2>&1; then
	sha256_tool=shasum
	sha256_path=$(command -v shasum)
elif command -v openssl >/dev/null 2>&1; then
	sha256_tool=openssl
	sha256_path=$(command -v openssl)
else
	printf 'FAIL: required SHA-256 tool is missing (need sha256sum, shasum or openssl)\n' >&2
	exit 1
fi

WORK=$(mktemp -d)
trap 'rm -rf "$WORK"' EXIT
FAKEBIN="$WORK/fakebin"
mkdir -p "$WORK/tmp" "$WORK/home" "$FAKEBIN" "$WORK/logs" "$WORK/zipfixture"
TEST_PATH="$FAKEBIN:$PATH"

fail() {
	printf 'FAIL: %s\n' "$*" >&2
	exit 1
}

pass() {
	printf 'ok - %s\n' "$*"
}

assert_status() {
	[ "$STATUS" -eq "$1" ] || fail "$2 (status $STATUS, output: $OUTPUT)"
}

assert_contains() {
	case "$1" in
	*"$2"*) ;;
	*) fail "$3 (missing '$2' in: $1)" ;;
	esac
}

assert_not_contains() {
	case "$1" in
	*"$2"*) fail "$3 (found '$2')" ;;
	*) ;;
	esac
}

assert_file_contains() {
	grep -Fq -- "$2" "$1" || fail "$3 ($1 missing '$2')"
}

assert_file_not_contains() {
	if grep -Fq -- "$2" "$1"; then
		fail "$3 ($1 contains '$2')"
	fi
}

sha_of() {
	case "$sha256_tool" in
	sha256sum) "$sha256_path" "$1" | awk '{print $1}' ;;
	shasum) "$sha256_path" -a 256 "$1" | awk '{print $1}' ;;
	openssl) "$sha256_path" dgst -sha256 "$1" | awk '{print $NF}' ;;
	esac
}

stage_entry_names() {
	find "$1" -mindepth 1 -maxdepth 1 -type f -exec basename {} \; | LC_ALL=C sort
}

cert_a=$(printf 'a%.0s' {1..64})
cert_b=$(printf 'b%.0s' {1..64})
bundletool_sha256=a099cfa1543f55593bc2ed16a70a7c67fe54b1747bb7301f37fdfd6d91028e29
bundletool_metadata_url=https://api.github.com/repos/google/bundletool/releases/tags/1.18.3
play_signing_fields=(
	LEPTOSKIT_ANDROID_KEYSTORE_BASE64
	LEPTOSKIT_ANDROID_KEYSTORE_PASSWORD
	LEPTOSKIT_ANDROID_KEY_ALIAS
	LEPTOSKIT_ANDROID_KEY_PASSWORD
)
solana_signing_fields=(
	LEPTOSKIT_SOLANA_KEYSTORE_BASE64
	LEPTOSKIT_SOLANA_KEYSTORE_PASSWORD
	LEPTOSKIT_SOLANA_KEY_ALIAS
	LEPTOSKIT_SOLANA_KEY_PASSWORD
)

run_env() {
	set +e
	OUTPUT=$(env -i \
		PATH="$TEST_PATH" \
		HOME="$WORK/home" \
		XDG_CONFIG_HOME="$WORK/home/.config" \
		XDG_DATA_HOME="$WORK/home/.local/share" \
		LANG=C \
		LC_ALL=C \
		TMPDIR="$WORK/tmp" \
		GIT_CONFIG_GLOBAL=/dev/null \
		"$@" 2>&1)
	STATUS=$?
	set -e
}

# Create generic ZIP fixtures, including duplicates, with a tiny JDK helper so
# the tests do not depend on a scripting interpreter.
cat >"$WORK/ZipFixture.java" <<'JAVA'
import java.io.*;
import java.nio.charset.StandardCharsets;
import java.util.*;
import java.util.zip.*;

public class ZipFixture {
    static void le(DataOutputStream out, int value) throws IOException {
        out.writeInt(Integer.reverseBytes(value));
    }

    static void se(DataOutputStream out, int value) throws IOException {
        out.writeShort(Short.reverseBytes((short) value));
    }

    public static void main(String[] args) throws Exception {
        if (args.length < 2) {
            System.err.println("usage: ZipFixture FILE ENTRY...");
            System.exit(64);
        }
        List<byte[]> names = new ArrayList<>();
        for (int i = 1; i < args.length; i++) {
            names.add(args[i].getBytes(StandardCharsets.UTF_8));
        }
        byte[] data = "fixture".getBytes(StandardCharsets.UTF_8);
        CRC32 crc = new CRC32();
        crc.update(data);
        long crcValue = crc.getValue();
        try (DataOutputStream out = new DataOutputStream(new FileOutputStream(args[0]))) {
            List<Integer> offsets = new ArrayList<>();
            for (byte[] name : names) {
                offsets.add(out.size());
                le(out, 0x04034b50);
                se(out, 20);
                se(out, 0);
                se(out, 0);
                se(out, 0);
                se(out, 0);
                le(out, (int) crcValue);
                le(out, data.length);
                le(out, data.length);
                se(out, name.length);
                se(out, 0);
                out.write(name);
                out.write(data);
            }
            int centralStart = out.size();
            for (int i = 0; i < names.size(); i++) {
                byte[] name = names.get(i);
                le(out, 0x02014b50);
                se(out, 20);
                se(out, 20);
                se(out, 0);
                se(out, 0);
                se(out, 0);
                se(out, 0);
                le(out, (int) crcValue);
                le(out, data.length);
                le(out, data.length);
                se(out, name.length);
                se(out, 0);
                se(out, 0);
                se(out, 0);
                se(out, 0);
                le(out, 0);
                le(out, offsets.get(i));
                out.write(name);
            }
            int centralSize = out.size() - centralStart;
            le(out, 0x06054b50);
            se(out, 0);
            se(out, 0);
            se(out, names.size());
            se(out, names.size());
            le(out, centralSize);
            le(out, centralStart);
            se(out, 0);
        }
    }
}
JAVA
javac -d "$WORK/zipfixture" "$WORK/ZipFixture.java"

make_zip() {
	local path=$1
	shift
	if [[ $# -eq 0 ]]; then
		set -- base/manifest/AndroidManifest.xml
	fi
	rm -f "$path"
	java -cp "$WORK/zipfixture" ZipFixture "$path" "$@"
}

# ---------------------------------------------------------------------------
# Synthetic tools. They log invocations and never touch the network.
# ---------------------------------------------------------------------------
cat >"$FAKEBIN/fake-java" <<'EOF'
#!/usr/bin/env bash
set -euo pipefail
printf '%s\n' "$*" >>"${FAKE_JAVA_LOG:?}"
if [[ ${FAKE_JAVA_FAIL:-0} == 1 ]]; then
	echo "Bundle verification failed: synthetic failure" >&2
	exit 1
fi
count=$#
[[ $count -eq 7 ]] || { echo "fake java: unexpected argc $count: $*" >&2; exit 2; }
[[ $1 == -cp && $3 == */scripts/VerifyAndroidBundle.java && $4 == android ]] ||
	{ echo "fake java: unexpected verifier args: $*" >&2; exit 2; }
artifact=$5
code=$6
cert=$7
actual_cert=${FAKE_JAVA_ACTUAL_CERT:-$cert}
if [[ $cert != "$actual_cert" ]]; then
	echo "Bundle verification failed: Unexpected signing certificate" >&2
	exit 1
fi
if command -v sha256sum >/dev/null 2>&1; then
	sha=$(sha256sum "$artifact" | awk '{print $1}')
elif command -v shasum >/dev/null 2>&1; then
	sha=$(shasum -a 256 "$artifact" | awk '{print $1}')
else
	sha=$(openssl dgst -sha256 "$artifact" | awk '{print $NF}')
fi
pkg=${FAKE_JAVA_PACKAGE:-dev.leptoskit.quant}
version=${FAKE_JAVA_VERSION:-0.1.0}
abi=${FAKE_JAVA_ABI:-arm64-v8a}
if [[ ${FAKE_JAVA_CERT_MISMATCH:-0} == 1 ]]; then
	cert=$(printf 'c%.0s' {1..64})
fi
if [[ ${FAKE_JAVA_BAD_SHA:-0} == 1 ]]; then
	sha=$(printf '0%.0s' {1..64})
fi
printf 'Verified android AAB: package=%s version=%s code=%s minSdk=26 targetSdk=36 debuggable=false abi=%s guest=app.wasm\n' \
	"$pkg" "$version" "$code" "$abi"
printf 'certificateSHA256=%s\n' "$cert"
printf 'artifactSHA256=%s\n' "$sha"
EOF
chmod 0755 "$FAKEBIN/fake-java"

cat >"$FAKEBIN/apksigner" <<'EOF'
#!/usr/bin/env bash
set -euo pipefail
printf '%s\n' "$*" >>"${FAKE_APKSIGNER_LOG:?}"
if [[ ${FAKE_APKSIGNER_FAIL:-0} == 1 ]]; then
	echo "DOES NOT VERIFY"
	exit 1
fi
v2=${FAKE_APKSIGNER_V2:-true}
cert=${FAKE_APKSIGNER_CERT:-$(printf 'b%.0s' {1..64})}
if [[ ${FAKE_APKSIGNER_BAD_CERT:-0} == 1 ]]; then
	cert=$(printf 'c%.0s' {1..64})
fi
printf 'Verifies\n'
printf 'Verified using v2 scheme (APK Signature Scheme v2): %s\n' "$v2"
printf 'Verified using v3 scheme (APK Signature Scheme v3): %s\n' "$v2"
printf 'Signer #1 certificate SHA-256 digest: %s\n' "$cert"
if [[ ${FAKE_APKSIGNER_MULTI:-0} == 1 ]]; then
	printf 'Signer #2 certificate SHA-256 digest: %s\n' "$cert"
fi
EOF
chmod 0755 "$FAKEBIN/apksigner"

cat >"$FAKEBIN/aapt2" <<'EOF'
#!/usr/bin/env bash
set -euo pipefail
printf '%s\n' "$*" >>"${FAKE_AAPT2_LOG:?}"
if [[ ${FAKE_AAPT2_FAIL:-0} == 1 ]]; then
	echo "badging failed"
	exit 1
fi
pkg=${FAKE_APK_PACKAGE:-dev.leptoskit.quant}
code=${FAKE_APK_CODE:-123}
version=${FAKE_APK_VERSION:-0.1.0}
min=${FAKE_APK_MIN:-26}
target=${FAKE_APK_TARGET:-36}
abi=${FAKE_APK_ABI:-arm64-v8a}
printf "package: name='%s' versionCode='%s' versionName='%s' compileSdkVersion='36' compileSdkVersionCodename='16'\n" \
	"$pkg" "$code" "$version"
printf "sdkVersion:'%s'\n" "$min"
printf "targetSdkVersion:'%s'\n" "$target"
if [[ ${FAKE_APK_DEBUGGABLE:-0} == 1 ]]; then
	printf 'application-debuggable\n'
fi
printf "native-code: '%s'\n" "$abi"
EOF
chmod 0755 "$FAKEBIN/aapt2"

cat >"$FAKEBIN/leptoskit" <<'EOF'
#!/usr/bin/env bash
set -euo pipefail
printf '%s\n' "$*" >>"${FAKE_LEPTOSKIT_LOG:?}"
{
	printf 'KEYSTORE_BASE64=%s\n' "${LEPTOSKIT_ANDROID_KEYSTORE_BASE64:-}"
	printf 'KEYSTORE_PASSWORD=%s\n' "${LEPTOSKIT_ANDROID_KEYSTORE_PASSWORD:-}"
	printf 'KEY_ALIAS=%s\n' "${LEPTOSKIT_ANDROID_KEY_ALIAS:-}"
	printf 'KEY_PASSWORD=%s\n' "${LEPTOSKIT_ANDROID_KEY_PASSWORD:-}"
	printf 'SOLANA_KEYSTORE_BASE64=%s\n' "${LEPTOSKIT_SOLANA_KEYSTORE_BASE64:-}"
} >"${FAKE_LEPTOSKIT_ENV_LOG:?}"
if [[ ${FAKE_LEPTOSKIT_FAIL:-0} == 1 ]]; then
	echo "synthetic leptoskit failure" >&2
	exit 1
fi
code=""
args=("$@")
for ((i = 0; i < ${#args[@]}; i++)); do
	if [[ ${args[i]} == --build-number ]]; then
		code=${args[i + 1]:-}
	fi
done
[[ -n $code ]] || { echo "fake leptoskit: missing --build-number" >&2; exit 1; }
rm -rf platforms/android/app/build/outputs/bundle/release platforms/android/app/build/outputs/apk/release
mkdir -p platforms/android/app/build/outputs/bundle/release platforms/android/app/build/outputs/apk/release
java -cp "${FAKE_ZIP_FIXTURE_CLASSES:?}" ZipFixture \
	"$PWD/platforms/android/app/build/outputs/bundle/release/app-release.aab" \
	base/manifest/AndroidManifest.xml
java -cp "${FAKE_ZIP_FIXTURE_CLASSES:?}" ZipFixture \
	"$PWD/platforms/android/app/build/outputs/apk/release/app-release.apk" \
	base/manifest/AndroidManifest.xml
if [[ ${FAKE_LEPTOSKIT_UNSIGNED:-0} == 1 ]]; then
	touch platforms/android/app/build/outputs/apk/release/app-release-unsigned.apk
fi
EOF
chmod 0755 "$FAKEBIN/leptoskit"

# ---------------------------------------------------------------------------
# Workflow, config and docs invariants.
# ---------------------------------------------------------------------------
workflow=$(cat "$WORKFLOW")
for required in \
	'release:' \
	'types: [published]' \
	'workflow_dispatch:' \
	'dry_run:' \
	'default: true' \
	'permissions:' \
	'contents: read' \
	'concurrency:' \
	'group: android-store' \
	'cancel-in-progress: false' \
	'environment: android-play-review' \
	'environment: android-solana' \
	'actions/checkout@11d5960a326750d5838078e36cf38b85af677262' \
	'actions/setup-java@cf277c60eb25467037889841efdb72551f06f6c3' \
	'actions/upload-artifact@ea165f8d65b6e75b540449e92b4886f43607fa02' \
	'scripts/install-leptoskit-cli.sh' \
	'bundletool-all-1.18.3.jar' \
	"$bundletool_sha256" \
	"$bundletool_metadata_url" \
	'scripts/store/android/install-monosecret.sh' \
	'build.json' \
	'monosecret --file scripts/store/android/monosecret.toml' \
	'run --profile play_build' \
	'run --profile solana_build' \
	'--reason ' \
	'Trusted inline verify published stable release tag resolves to main' \
	'RELEASE_DRAFT' \
	'RELEASE_PRERELEASE' \
	'merge-base --is-ancestor' \
	"refs/tags/\$RELEASE_TAG" \
	'workflow_dispatch' \
	'build-and-verify.sh --dry-run play' \
	'build-and-verify.sh --dry-run solana' \
	"needs.validate.outputs.dry_run == 'true'" \
	"needs.validate.outputs.dry_run == 'false'" \
	"secrets.OP_SERVICE_ACCOUNT_TOKEN" \
	'persist-credentials: false' \
	"ref: \${{ github.sha }}" \
	'fetch-depth: 0' \
	'fetch-tags: true'; do
	assert_contains "$workflow" "$required" "workflow"
done
for forbidden in \
	'pull_request' \
	'pull_request_target' \
	'push:' \
	'workflow_call' \
	'schedule' \
	'contents: write' \
	'pull-requests:' \
	'packages:' \
	'id-token:' \
	'PHONE_VERSION_CODE' \
	'ANDROID_PHONE_VERSION_CODE' \
	'phone_version_code' \
	'secrets.LEPTOSKIT' \
	'--include OP_SERVICE_ACCOUNT_TOKEN' \
	'--include=OP_SERVICE_ACCOUNT_TOKEN' \
	'androidpublisher' \
	'oauth2.googleapis' \
	'changesNotSentForReview' \
	'tracks/production' \
	'status: completed' \
	'status: inProgress' \
	'if-no-files-found: ignore' \
	'set -x' \
	'lk cloud secret' \
	'cargo install'; do
	assert_not_contains "$workflow" "$forbidden" "workflow"
done

# Every action use is pinned to a full commit SHA, not a tag or branch.
uses_count=0
while IFS= read -r line; do
	uses_count=$((uses_count + 1))
	if [[ ! $line =~ ^[[:space:]]*(-[[:space:]]+)?uses:[[:space:]]+[^@[:space:]]+@[0-9a-f]{40}([[:space:]]+#\ .+)?$ ]]; then
		fail "workflow action is not pinned to a full SHA: $line"
	fi
done < <(grep -E '^[[:space:]]*(-[[:space:]]+)?uses:' "$WORKFLOW")
[[ $uses_count -ge 8 ]] || fail "expected pinned action uses, found $uses_count"
[[ $(grep -c 'uses: actions/checkout@' "$WORKFLOW") -eq 4 ]] || fail "expected 4 checkout steps"
[[ $(grep -c 'persist-credentials: false' "$WORKFLOW") -eq 4 ]] || fail "checkout must disable persisted credentials"
[[ $(grep -c 'environment: ' "$WORKFLOW") -eq 2 ]] || fail "expected two protected environments"
[[ $(grep -oE 'secrets\.[A-Za-z0-9_]+' "$WORKFLOW" | grep -c '^secrets\.OP_SERVICE_ACCOUNT_TOKEN$') -eq 2 ]] ||
	fail "expected exactly two OP_SERVICE_ACCOUNT_TOKEN references"
other_secrets=$(grep -oE 'secrets\.[A-Za-z0-9_]+' "$WORKFLOW" | grep -v '^secrets\.OP_SERVICE_ACCOUNT_TOKEN$' || true)
[[ -z $other_secrets ]] || fail "workflow references unexpected GitHub secrets: $other_secrets"
upload_count=$(grep -c 'uses: actions/upload-artifact@' "$WORKFLOW")
[[ $upload_count -eq 2 ]] || fail "expected two upload-artifact steps"
# shellcheck disable=SC2016
[[ $(grep -c 'path: \${{ runner.temp }}/android-store/' "$WORKFLOW") -eq 2 ]] || fail "artifacts must come from the temp staging directory"
[[ $(grep -c 'if-no-files-found: error' "$WORKFLOW") -eq 2 ]] || fail "artifact upload must fail when missing"
[[ $(grep -Fc -- "$bundletool_sha256" "$WORKFLOW") -eq 2 ]] ||
	fail "both build jobs must pin the bundletool SHA-256"
[[ $(grep -Fc -- "$bundletool_metadata_url" "$WORKFLOW") -eq 2 ]] ||
	fail "both build jobs must read the bundletool GitHub release metadata"

# Signing field names may appear only in the explicit --include lists, never
# as environment assignments or secret references.
while IFS= read -r line; do
	[[ $line =~ ^[[:space:]]+--include[[:space:]]+(LEPTOSKIT_(ANDROID|SOLANA)_(KEYSTORE_BASE64|KEYSTORE_PASSWORD|KEY_ALIAS|KEY_PASSWORD))[[:space:]]*\\?$ ]] ||
		fail "signing field names may appear in workflow only as --include flags: $line"
done < <(grep 'LEPTOSKIT_' "$WORKFLOW")

extract_job_block() {
	local job=$1
	awk -v job="$job" '
		$0 == "  " job ":" { in_job = 1; print; next }
		in_job && /^  [^ ]/ { exit }
		in_job { print }
	' "$WORKFLOW"
}

assert_job_includes() {
	local job=$1 profile=$2
	shift 2
	local block includes expected
	block=$(extract_job_block "$job")
	[[ -n $block ]] || fail "workflow job $job was not found"
	assert_contains "$block" "monosecret --file scripts/store/android/monosecret.toml" "$job monosecret manifest invocation"
	assert_contains "$block" "run --profile $profile" "$job monosecret profile"
	includes=$(grep -oE -- '--include [A-Z0-9_]+' <<<"$block" | awk '{print $2}' | LC_ALL=C sort)
	expected=$(printf '%s\n' "$@" | LC_ALL=C sort)
	[[ $includes == "$expected" ]] ||
		fail "$job must explicitly include exactly its intended signing fields (got: $includes)"
	assert_not_contains "$block" "--include OP_SERVICE_ACCOUNT_TOKEN" "$job monosecret include list"
}

assert_job_includes build-play play_build "${play_signing_fields[@]}"
assert_job_includes build-solana solana_build "${solana_signing_fields[@]}"

# The token is supplied only as step env for the two monosecret invocations,
# never in a --include list or any other workflow location.
[[ $(grep -c '^[[:space:]]*--include ' "$WORKFLOW") -eq 8 ]] ||
	fail "expected exactly four explicit --include flags in each build job"

# No checkout may reference a tag, branch or workflow input.
while IFS= read -r line; do
	trimmed=$(printf '%s' "$line" | sed 's/^[[:space:]]*//')
	[[ $trimmed == "ref: \${{ github.sha }}" ]] ||
		fail "checkout must use the immutable event SHA only: $line"
done < <(grep -E '^[[:space:]]+ref:' "$WORKFLOW")

precheck_line=$(grep -n 'Refuse non-main or non-dry-run manual dispatch' "$WORKFLOW" | head -n 1 | cut -d: -f1)
first_checkout_line=$(grep -n 'uses: actions/checkout@' "$WORKFLOW" | head -n 1 | cut -d: -f1)
guard_line=$(grep -n 'Trusted inline verify published stable release tag resolves to main' "$WORKFLOW" | head -n 1 | cut -d: -f1)
validate_line=$(grep -n 'bash scripts/store/android/validate-release.sh' "$WORKFLOW" | head -n 1 | cut -d: -f1)
first_script_line=$(grep -n 'bash scripts/' "$WORKFLOW" | head -n 1 | cut -d: -f1)
[[ -n $precheck_line && -n $first_checkout_line && -n $guard_line && -n $validate_line ]] ||
	fail "workflow guard steps were not found"
((precheck_line < first_checkout_line)) || fail "manual dispatch ref guard must run before checkout"
((first_checkout_line < guard_line)) || fail "trusted inline guard must run before repository scripts"
((guard_line < validate_line)) || fail "trusted inline guard must run before validate-release.sh"
((validate_line == first_script_line)) || fail "no repository script may execute before the trusted inline guard"

dry_block=$(awk '
	/^  dry-run:/ { flag = 1 }
	flag && /^  [a-zA-Z0-9_-]+:/ && !/^  dry-run:/ { exit }
	flag { print }
' "$WORKFLOW")
[[ -n $dry_block ]] || fail "dry-run job was not found"
assert_contains "$dry_block" "if: github.event_name == 'workflow_dispatch'" "dry-run job condition"
assert_contains "$dry_block" "github.ref == 'refs/heads/main'" "dry-run job main restriction"
assert_contains "$dry_block" 'build-and-verify.sh --dry-run play' "dry-run job play contract"
assert_contains "$dry_block" 'build-and-verify.sh --dry-run solana' "dry-run job Solana contract"
for forbidden in 'environment:' 'secrets.' 'monosecret' 'run --profile' 'OP_SERVICE_ACCOUNT_TOKEN' 'setup-java' 'sdkmanager' 'install-leptoskit-cli.sh' 'upload-artifact'; do
	assert_not_contains "$dry_block" "$forbidden" "dry-run job must be credential-free and unsigned"
done

validate_block=$(awk '
	/^  validate:/ { flag = 1 }
	flag && /^  [a-zA-Z0-9_-]+:/ && !/^  validate:/ { exit }
	flag { print }
' "$WORKFLOW")
[[ -n $validate_block ]] || fail "validate job was not found"
for forbidden in 'environment:' 'secrets.' 'monosecret' 'OP_SERVICE_ACCOUNT_TOKEN'; do
	assert_not_contains "$validate_block" "$forbidden" "validate job must not receive credentials"
done
pass "workflow structure, pins, protected environments, inline guard and credential-free dry run"

# ---------------------------------------------------------------------------
# Bundletool release metadata and SHA-256 verification tests.
# ---------------------------------------------------------------------------
extract_bundletool_step() {
	local job=$1 output=$2
	awk -v job="$job" '
		$0 == "  " job ":" { in_job = 1; next }
		in_job && /^  [^ ]/ { exit }
		in_job && /^      - name: Install pinned bundletool verifier$/ { in_step = 1; next }
		in_step && /^        run: \|$/ { in_run = 1; next }
		in_run && /^          / { sub(/^          /, ""); print; next }
		in_run { exit }
	' "$WORKFLOW" >"$output"
	[[ -s $output ]] || fail "workflow job $job has no bundletool verification step"
}

bundletool_bin="$WORK/bundletool-bin"
mkdir -p "$bundletool_bin"
cat >"$bundletool_bin/curl" <<'EOF'
#!/usr/bin/env bash
set -euo pipefail
printf '%s\n' "$*" >>"${FAKE_CURL_LOG:?}"
output=""
url=""
while [[ $# -gt 0 ]]; do
	case "$1" in
	--fail | --location | --silent | --show-error)
		shift
		;;
	--retry)
		shift 2
		;;
	--output)
		output=$2
		shift 2
		;;
	http://* | https://*)
		url=$1
		shift
		;;
	*)
		echo "fake curl: unexpected argument $1" >&2
		exit 2
		;;
	esac
done
[[ -n $url ]] || { echo "fake curl: missing URL" >&2; exit 2; }
case "$url" in
https://api.github.com/repos/google/bundletool/releases/tags/1.18.3)
	source_file=${FAKE_BUNDLETOOL_METADATA:?}
	;;
https://github.com/google/bundletool/releases/download/1.18.3/bundletool-all-1.18.3.jar)
	source_file=${FAKE_BUNDLETOOL_JAR:?}
	;;
*)
	echo "fake curl: unexpected URL $url" >&2
	exit 1
	;;
esac
if [[ -n $output ]]; then
	cp "$source_file" "$output"
else
	cat "$source_file"
fi
EOF
chmod 0755 "$bundletool_bin/curl"

cat >"$bundletool_bin/java" <<'EOF'
#!/usr/bin/env bash
set -euo pipefail
printf '%s\n' "$*" >>"${FAKE_JAVA_LOG:?}"
if [[ ${1:-} == -jar && ${3:-} == version && $# -eq 3 ]]; then
	printf '%s\n' "${FAKE_BUNDLETOOL_JAVA_VERSION:-1.18.3}"
	exit 0
fi
echo "fake java: unexpected invocation $*" >&2
exit 2
EOF
chmod 0755 "$bundletool_bin/java"

cat >"$bundletool_bin/sha256sum" <<EOF
#!/usr/bin/env bash
set -euo pipefail
if [[ -n \${FAKE_SHA256SUM_OUTPUT:-} ]]; then
	printf '%s  %s\n' "\$FAKE_SHA256SUM_OUTPUT" "\${1:-}"
	exit 0
fi
if [[ $sha256_tool == sha256sum ]]; then
	exec "$sha256_path" "\$@"
elif [[ $sha256_tool == shasum ]]; then
	exec "$sha256_path" -a 256 "\$@"
else
	file=\${1:?}
	hash=\$("$sha256_path" dgst -sha256 "\$file" | awk '{print \$NF}')
	printf '%s  %s\n' "\$hash" "\$file"
fi
EOF
chmod 0755 "$bundletool_bin/sha256sum"

bundletool_metadata="$WORK/bundletool-metadata.json"
bundletool_jar_fixture="$WORK/bundletool-fixture.jar"
bundletool_curl_log="$WORK/logs/bundletool-curl.log"
bundletool_java_log="$WORK/logs/bundletool-java.log"
printf 'fixture bundletool jar bytes\n' >"$bundletool_jar_fixture"
write_bundletool_metadata() {
	local digest=$1
	cat >"$bundletool_metadata" <<EOF
{
  "tag_name": "1.18.3",
  "assets": [
    {
      "name": "bundletool-all-1.18.3.jar",
      "digest": "$digest"
    }
  ]
}
EOF
}

run_bundletool_step() {
	local script=$1
	shift
	: >"$bundletool_curl_log"
	: >"$bundletool_java_log"
	rm -rf "$WORK/runner-temp"
	mkdir -p "$WORK/runner-temp"
	: >"$WORK/github-env"
	set +e
	OUTPUT=$(env -i \
		PATH="$bundletool_bin:$PATH" \
		HOME="$WORK/home" \
		LANG=C \
		LC_ALL=C \
		TMPDIR="$WORK/tmp" \
		RUNNER_TEMP="$WORK/runner-temp" \
		GITHUB_ENV="$WORK/github-env" \
		FAKE_CURL_LOG="$bundletool_curl_log" \
		FAKE_BUNDLETOOL_METADATA="$bundletool_metadata" \
		FAKE_BUNDLETOOL_JAR="$bundletool_jar_fixture" \
		FAKE_JAVA_LOG="$bundletool_java_log" \
		"$@" \
		bash "$script" 2>&1)
	STATUS=$?
	set -e
}

for job in build-play build-solana; do
	step_script="$WORK/bundletool-step-$job.sh"
	extract_bundletool_step "$job" "$step_script"
	assert_file_contains "$step_script" "$bundletool_metadata_url" "$job bundletool release metadata URL"
	assert_file_contains "$step_script" "$bundletool_sha256" "$job bundletool SHA-256 pin"
	java_line=$(grep -n 'java -jar' "$step_script" | head -n 1 | cut -d: -f1)
	check_line=$(grep -n 'expected_sha256' "$step_script" | head -n 1 | cut -d: -f1)
	[[ -n $java_line && -n $check_line && $check_line -lt $java_line ]] ||
		fail "$job must verify the bundletool SHA-256 before invoking java"

	write_bundletool_metadata "sha256:0000000000000000000000000000000000000000000000000000000000000000"
	run_bundletool_step "$step_script"
	[ "$STATUS" -ne 0 ] || fail "$job accepted mismatched bundletool release metadata digest"
	assert_contains "$OUTPUT" "does not match" "$job bundletool metadata mismatch error"
	[ ! -s "$bundletool_java_log" ] || fail "$job invoked java after bundletool metadata mismatch"
	assert_file_contains "$bundletool_curl_log" "$bundletool_metadata_url" "$job fetched bundletool release metadata"
	assert_file_not_contains "$bundletool_curl_log" "bundletool-all-1.18.3.jar" "$job downloaded jar after metadata mismatch"

	write_bundletool_metadata "sha256:$bundletool_sha256"
	run_bundletool_step "$step_script"
	[ "$STATUS" -ne 0 ] || fail "$job accepted mismatched bundletool jar SHA-256"
	assert_contains "$OUTPUT" "SHA-256" "$job bundletool jar mismatch error"
	[ ! -s "$bundletool_java_log" ] || fail "$job invoked java after bundletool jar mismatch"
	assert_file_contains "$bundletool_curl_log" \
		"https://github.com/google/bundletool/releases/download/1.18.3/bundletool-all-1.18.3.jar" \
		"$job downloaded bundletool jar"

	write_bundletool_metadata "sha256:$bundletool_sha256"
	run_bundletool_step "$step_script" FAKE_SHA256SUM_OUTPUT="$bundletool_sha256"
	assert_status 0 "$job bundletool verification"
	assert_file_contains "$bundletool_java_log" \
		"-jar $WORK/runner-temp/bundletool-all-1.18.3.jar version" \
		"$job invokes java only after verifying bundletool"
	assert_file_contains "$WORK/github-env" \
		"BUNDLETOOL_JAR=$WORK/runner-temp/bundletool-all-1.18.3.jar" \
		"$job exports the verified bundletool jar"
done
pass "both build jobs verify bundletool release metadata and SHA-256 before java runs"

# Docs structural checks.
doc=$(cat "$DOC")
for required in \
	'scripts/store/android/monosecret.toml' \
	'android-play-review' \
	'android-solana' \
	'OP_SERVICE_ACCOUNT_TOKEN' \
	'build.json' \
	'checked-in' \
	'Play code history' \
	'ANDROID_UPLOAD_CERT_SHA256' \
	'ANDROID_SOLANA_UPLOAD_CERT_SHA256' \
	'LEPTOSKIT_ANDROID_KEYSTORE_BASE64' \
	'LEPTOSKIT_SOLANA_KEYSTORE_BASE64' \
	'play_build' \
	'solana_build' \
	'Trusted inline guard' \
	'published stable release tag' \
	'resolves to main' \
	'github.sha' \
	'workflow_dispatch' \
	'dry_run' \
	'unsigned credential-free dry run' \
	'env-only' \
	'ephemeral = true' \
	'--include' \
	'scrubs it from the build subprocess' \
	'never calls a Google Play or Solana store API' \
	'does not create a Play draft' \
	'check-archive.sh' \
	'bash scripts/tests/test-android-store.sh' \
	'eligibility' \
	'no Solana functionality'; do
	assert_contains "$doc" "$required" "android store docs"
done
pass "docs describe signing/verification only, isolated scopes, trusted guard and unsigned dry run"

manifest=$(cat "$MANIFEST")
for required in \
	'name = "quant-android-store"' \
	'revision = "1.0"' \
	'require_reason = true' \
	'agent_access = "run_only"' \
	'quant = "onepassword+token://quant"' \
	'[profiles.play_build.defaults]' \
	'[profiles.solana_build.defaults]' \
	'inherit = false' \
	'required = true' \
	'providers = ["quant"]' \
	'item = "android-store"'; do
	assert_contains "$manifest" "$required" "monosecret manifest"
done
[[ $(grep -c '^inherit = false$' "$MANIFEST") -eq 2 ]] || fail "expected two isolated MonoSecret scopes"
[[ $(grep -c '^required = true$' "$MANIFEST") -eq 2 ]] || fail "expected two required MonoSecret scopes"
profiles=$(awk -F'[][]' '/^\[profiles\./ { split($2, parts, "."); print parts[2] }' "$MANIFEST" | LC_ALL=C sort -u)
[[ $profiles == $'play_build\nsolana_build' ]] || fail "unexpected MonoSecret profiles: $profiles"
for profile_fields in \
	'play_build:LEPTOSKIT_ANDROID_KEYSTORE_BASE64' \
	'play_build:LEPTOSKIT_ANDROID_KEYSTORE_PASSWORD' \
	'play_build:LEPTOSKIT_ANDROID_KEY_ALIAS' \
	'play_build:LEPTOSKIT_ANDROID_KEY_PASSWORD' \
	'solana_build:LEPTOSKIT_SOLANA_KEYSTORE_BASE64' \
	'solana_build:LEPTOSKIT_SOLANA_KEYSTORE_PASSWORD' \
	'solana_build:LEPTOSKIT_SOLANA_KEY_ALIAS' \
	'solana_build:LEPTOSKIT_SOLANA_KEY_PASSWORD'; do
	profile=${profile_fields%%:*}
	field=${profile_fields#*:}
	assert_contains "$manifest" "[profiles.$profile.$field]" "monosecret field section $profile/$field"
	assert_contains "$manifest" "ref = { vault = \"quant\", item = \"android-store\", field = \"$field\" }" "monosecret field ref $profile/$field"
done
for profile in play_build solana_build; do
	token_section=$(awk -v header="[profiles.$profile.OP_SERVICE_ACCOUNT_TOKEN]" '
		$0 == header { flag = 1; next }
		flag && /^\[/ { exit }
		flag { print }
	' "$MANIFEST")
	[[ -n $token_section ]] || fail "missing optional env-only ephemeral token declaration for $profile"
	assert_contains "$token_section" 'providers = ["env"]' "monosecret $profile token env-only provider"
	assert_contains "$token_section" 'required = false' "monosecret $profile token optional"
	assert_contains "$token_section" 'ephemeral = true' "monosecret $profile token ephemeral"
	assert_not_contains "$token_section" 'ref =' "monosecret $profile token must not reference 1Password"
done
[[ $(grep -c '^providers = \["env"\]$' "$MANIFEST") -eq 2 ]] || fail "expected two env-only token declarations"
[[ $(grep -c '^required = false$' "$MANIFEST") -eq 2 ]] || fail "expected two optional token declarations"
[[ $(grep -c '^ephemeral = true$' "$MANIFEST") -eq 2 ]] || fail "expected two ephemeral token declarations"
if command -v monosecret >/dev/null 2>&1; then
	run_env monosecret --file "$MANIFEST" schema --config project
	assert_status 0 "Monosecret manifest schema validation"
fi
pass "isolated two-scope MonoSecret manifest"

if command -v monosecret >/dev/null 2>&1; then
	ms_fixture="$WORK/monosecret-env-fixture"
	mkdir -p "$ms_fixture"
	cat >"$ms_fixture/monosecret.toml" <<'TOML'
[project]
name = "quant-android-store-offline-fixture"
revision = "1.0"
require_reason = true
agent_access = "run_only"

[profiles.play_build.defaults]
inherit = false
required = true
providers = ["env"]

[profiles.play_build.OP_SERVICE_ACCOUNT_TOKEN]
description = "Dummy env-only service account token fixture"
providers = ["env"]
required = false
ephemeral = true

[profiles.play_build.LEPTOSKIT_ANDROID_KEYSTORE_BASE64]
description = "Dummy Play keystore fixture"
providers = ["env"]

[profiles.play_build.LEPTOSKIT_ANDROID_KEYSTORE_PASSWORD]
description = "Dummy Play keystore password fixture"
providers = ["env"]

[profiles.play_build.LEPTOSKIT_ANDROID_KEY_ALIAS]
description = "Dummy Play key alias fixture"
providers = ["env"]

[profiles.play_build.LEPTOSKIT_ANDROID_KEY_PASSWORD]
description = "Dummy Play key password fixture"
providers = ["env"]

[profiles.solana_build.defaults]
inherit = false
required = true
providers = ["env"]

[profiles.solana_build.OP_SERVICE_ACCOUNT_TOKEN]
description = "Dummy env-only service account token fixture"
providers = ["env"]
required = false
ephemeral = true

[profiles.solana_build.LEPTOSKIT_SOLANA_KEYSTORE_BASE64]
description = "Dummy Solana keystore fixture"
providers = ["env"]

[profiles.solana_build.LEPTOSKIT_SOLANA_KEYSTORE_PASSWORD]
description = "Dummy Solana keystore password fixture"
providers = ["env"]

[profiles.solana_build.LEPTOSKIT_SOLANA_KEY_ALIAS]
description = "Dummy Solana key alias fixture"
providers = ["env"]

[profiles.solana_build.LEPTOSKIT_SOLANA_KEY_PASSWORD]
description = "Dummy Solana key password fixture"
providers = ["env"]
TOML
	cat >"$ms_fixture/check-child.sh" <<'SH'
#!/usr/bin/env bash
set -euo pipefail
profile=$1
case "$profile" in
play)
	expected=(
		'LEPTOSKIT_ANDROID_KEYSTORE_BASE64=fixture-play-keystore-b64'
		'LEPTOSKIT_ANDROID_KEYSTORE_PASSWORD=fixture-play-keystore-password'
		'LEPTOSKIT_ANDROID_KEY_ALIAS=fixture-play-alias'
		'LEPTOSKIT_ANDROID_KEY_PASSWORD=fixture-play-key-password'
	)
	;;
solana)
	expected=(
		'LEPTOSKIT_SOLANA_KEYSTORE_BASE64=fixture-solana-keystore-b64'
		'LEPTOSKIT_SOLANA_KEYSTORE_PASSWORD=fixture-solana-keystore-password'
		'LEPTOSKIT_SOLANA_KEY_ALIAS=fixture-solana-alias'
		'LEPTOSKIT_SOLANA_KEY_PASSWORD=fixture-solana-key-password'
	)
	;;
*)
	echo "fixture child: unknown profile $profile" >&2
	exit 2
	;;
esac
for spec in "${expected[@]}"; do
	name=${spec%%=*}
	value=${spec#*=}
	if [[ -z ${!name+x} ]]; then
		printf '%s=unset\n' "$name"
	elif [[ ${!name} == "$value" ]]; then
		printf '%s=present\n' "$name"
	else
		printf '%s=wrong\n' "$name"
	fi
done
if [[ -n ${OP_SERVICE_ACCOUNT_TOKEN+x} ]]; then
	printf 'OP_SERVICE_ACCOUNT_TOKEN=present\n'
else
	printf 'OP_SERVICE_ACCOUNT_TOKEN=unset\n'
fi
printf 'AMBIENT=%s\n' "${AMBIENT:-unset}"
SH
	chmod 0755 "$ms_fixture/check-child.sh"

	ms_dummy_token=fixture-ephemeral-service-account-token
	run_env \
		XDG_STATE_HOME="$WORK/monosecret-state-play" \
		OP_SERVICE_ACCOUNT_TOKEN="$ms_dummy_token" \
		LEPTOSKIT_ANDROID_KEYSTORE_BASE64=fixture-play-keystore-b64 \
		LEPTOSKIT_ANDROID_KEYSTORE_PASSWORD=fixture-play-keystore-password \
		LEPTOSKIT_ANDROID_KEY_ALIAS=fixture-play-alias \
		LEPTOSKIT_ANDROID_KEY_PASSWORD=fixture-play-key-password \
		AMBIENT=fixture-ambient \
		monosecret --file "$ms_fixture/monosecret.toml" \
		--reason "offline Play fixture" \
		run --profile play_build \
		--include LEPTOSKIT_ANDROID_KEYSTORE_BASE64 \
		--include LEPTOSKIT_ANDROID_KEYSTORE_PASSWORD \
		--include LEPTOSKIT_ANDROID_KEY_ALIAS \
		--include LEPTOSKIT_ANDROID_KEY_PASSWORD \
		-- bash "$ms_fixture/check-child.sh" play
	assert_status 0 "real MonoSecret Play env-only fixture"
	for field in "${play_signing_fields[@]}"; do
		assert_contains "$OUTPUT" "$field=present" "real MonoSecret Play fixture must inject $field"
	done
	assert_contains "$OUTPUT" "OP_SERVICE_ACCOUNT_TOKEN=unset" "real MonoSecret Play fixture must scrub excluded token"
	assert_contains "$OUTPUT" "AMBIENT=fixture-ambient" "real MonoSecret fixture preserves ambient environment"
	assert_not_contains "$OUTPUT" "$ms_dummy_token" "real MonoSecret fixture output leaks excluded token"

	run_env \
		XDG_STATE_HOME="$WORK/monosecret-state-solana" \
		OP_SERVICE_ACCOUNT_TOKEN="$ms_dummy_token" \
		LEPTOSKIT_SOLANA_KEYSTORE_BASE64=fixture-solana-keystore-b64 \
		LEPTOSKIT_SOLANA_KEYSTORE_PASSWORD=fixture-solana-keystore-password \
		LEPTOSKIT_SOLANA_KEY_ALIAS=fixture-solana-alias \
		LEPTOSKIT_SOLANA_KEY_PASSWORD=fixture-solana-key-password \
		AMBIENT=fixture-ambient \
		monosecret --file "$ms_fixture/monosecret.toml" \
		--reason "offline Solana fixture" \
		run --profile solana_build \
		--include LEPTOSKIT_SOLANA_KEYSTORE_BASE64 \
		--include LEPTOSKIT_SOLANA_KEYSTORE_PASSWORD \
		--include LEPTOSKIT_SOLANA_KEY_ALIAS \
		--include LEPTOSKIT_SOLANA_KEY_PASSWORD \
		-- bash "$ms_fixture/check-child.sh" solana
	assert_status 0 "real MonoSecret Solana env-only fixture"
	for field in "${solana_signing_fields[@]}"; do
		assert_contains "$OUTPUT" "$field=present" "real MonoSecret Solana fixture must inject $field"
	done
	assert_contains "$OUTPUT" "OP_SERVICE_ACCOUNT_TOKEN=unset" "real MonoSecret Solana fixture must scrub excluded token"
	assert_contains "$OUTPUT" "AMBIENT=fixture-ambient" "real MonoSecret Solana fixture preserves ambient environment"
	assert_not_contains "$OUTPUT" "$ms_dummy_token" "real MonoSecret Solana fixture output leaks excluded token"

	run_env \
		XDG_STATE_HOME="$WORK/monosecret-state-optional" \
		LEPTOSKIT_SOLANA_KEYSTORE_BASE64=fixture-solana-keystore-b64 \
		LEPTOSKIT_SOLANA_KEYSTORE_PASSWORD=fixture-solana-keystore-password \
		LEPTOSKIT_SOLANA_KEY_ALIAS=fixture-solana-alias \
		LEPTOSKIT_SOLANA_KEY_PASSWORD=fixture-solana-key-password \
		AMBIENT=fixture-ambient \
		monosecret --file "$ms_fixture/monosecret.toml" \
		--reason "offline optional-token fixture" \
		run --profile solana_build \
		--include LEPTOSKIT_SOLANA_KEYSTORE_BASE64 \
		--include LEPTOSKIT_SOLANA_KEYSTORE_PASSWORD \
		--include LEPTOSKIT_SOLANA_KEY_ALIAS \
		--include LEPTOSKIT_SOLANA_KEY_PASSWORD \
		-- bash "$ms_fixture/check-child.sh" solana
	assert_status 0 "real MonoSecret optional token fixture without token"
	assert_contains "$OUTPUT" "OP_SERVICE_ACCOUNT_TOKEN=unset" "real MonoSecret optional token fixture keeps token unset"
	pass "real MonoSecret env-only fixture scrubs excluded ephemeral token from child environment"
fi

# ---------------------------------------------------------------------------
# Release guard tests.
# ---------------------------------------------------------------------------
BUILD_TEMPLATE="$WORK/build-template"
mkdir -p "$BUILD_TEMPLATE/platforms/android/app" "$BUILD_TEMPLATE/scripts"
sed 's/^version = "1\.0\.0"$/version = "0.1.0"/' "$ROOT/leptoskit.toml" >"$BUILD_TEMPLATE/leptoskit.toml"
printf '[workspace]\nmembers = []\n\n[workspace.package]\nversion = "0.1.0"\n' >"$BUILD_TEMPLATE/Cargo.toml"
printf '{"build": 123}\n' >"$BUILD_TEMPLATE/build.json"
cp "$ROOT/scripts/release-common.sh" "$BUILD_TEMPLATE/scripts/release-common.sh"
cp "$ROOT/platforms/android/app/build.gradle.kts" "$BUILD_TEMPLATE/platforms/android/app/build.gradle.kts"
cp "$ROOT/scripts/VerifyAndroidBundle.java" "$BUILD_TEMPLATE/scripts/VerifyAndroidBundle.java"
cp "$ROOT/.gitignore" "$BUILD_TEMPLATE/.gitignore"
git -C "$BUILD_TEMPLATE" init -q
git -C "$BUILD_TEMPLATE" config user.name "Quant Test"
git -C "$BUILD_TEMPLATE" config user.email "test@example.invalid"
git -C "$BUILD_TEMPLATE" add -A
git -C "$BUILD_TEMPLATE" commit -q -m fixture
git -C "$BUILD_TEMPLATE" branch -M main
git -C "$BUILD_TEMPLATE" update-ref refs/remotes/origin/main HEAD
git -C "$BUILD_TEMPLATE" tag v0.1.0
MAIN_SHA=$(git -C "$BUILD_TEMPLATE" rev-parse HEAD)

make_validate_repo() {
	local repo=$1
	cp -a "$BUILD_TEMPLATE" "$repo"
}

V_EVENT=release
V_SHA=$MAIN_SHA
V_REF=refs/tags/v0.1.0
V_REF_TYPE=tag
V_REF_NAME=v0.1.0
V_TAG=v0.1.0
V_DRAFT=false
V_PRERELEASE=false
V_DRY_RUN=""
V_PLAY_CERT=$cert_a
V_SOLANA_CERT=$cert_b

reset_validate_vars() {
	V_EVENT=release
	V_SHA=$MAIN_SHA
	V_REF=refs/tags/v0.1.0
	V_REF_TYPE=tag
	V_REF_NAME=v0.1.0
	V_TAG=v0.1.0
	V_DRAFT=false
	V_PRERELEASE=false
	V_DRY_RUN=""
	V_PLAY_CERT=$cert_a
	V_SOLANA_CERT=$cert_b
}

run_validate() {
	local repo=$1
	local gh_output="$WORK/github-output"
	: >"$gh_output"
	run_env \
		GITHUB_EVENT_NAME="$V_EVENT" \
		GITHUB_SHA="$V_SHA" \
		GITHUB_REF="$V_REF" \
		GITHUB_REF_TYPE="$V_REF_TYPE" \
		GITHUB_REF_NAME="$V_REF_NAME" \
		RELEASE_TAG="$V_TAG" \
		RELEASE_DRAFT="$V_DRAFT" \
		RELEASE_PRERELEASE="$V_PRERELEASE" \
		DEFAULT_BRANCH=main \
		INPUT_DRY_RUN="$V_DRY_RUN" \
		UPLOAD_CERT_SHA256="$V_PLAY_CERT" \
		SOLANA_UPLOAD_CERT_SHA256="$V_SOLANA_CERT" \
		GITHUB_OUTPUT="$gh_output" \
		bash "$VALIDATE" --root "$repo"
}

make_validate_variant() {
	local repo=$1 file=$2 content=$3
	make_validate_repo "$repo"
	if [ "$content" = DELETE ]; then
		rm -f "$repo/$file"
	else
		printf '%s' "$content" >"$repo/$file"
	fi
	git -C "$repo" add -A
	git -C "$repo" commit -q -m variant
	local sha
	sha=$(git -C "$repo" rev-parse HEAD)
	git -C "$repo" tag -f v0.1.0 "$sha" >/dev/null
	git -C "$repo" update-ref refs/remotes/origin/main "$sha"
	printf '%s\n' "$sha"
}

validate_repo="$WORK/validate-repo"
make_validate_repo "$validate_repo"
run_validate "$validate_repo"
assert_status 0 "valid release guard"
assert_contains "$OUTPUT" "dry_run=false" "release guard output"
assert_contains "$OUTPUT" "signing=true" "release guard signing output"
assert_contains "$OUTPUT" "versionCode=123" "release guard version code"
assert_file_contains "$WORK/github-output" "dry_run=false" "release guard GitHub output"
assert_file_contains "$WORK/github-output" "signing=true" "release guard GitHub signing output"
assert_file_contains "$WORK/github-output" "app_version=0.1.0" "release guard app version"

reset_validate_vars
V_DRAFT=true
run_validate "$validate_repo"
[ "$STATUS" -ne 0 ] || fail "draft release was accepted"
assert_contains "$OUTPUT" "draft" "draft release rejection"

reset_validate_vars
V_PRERELEASE=true
run_validate "$validate_repo"
[ "$STATUS" -ne 0 ] || fail "prerelease was accepted"
assert_contains "$OUTPUT" "prerelease" "prerelease rejection"

reset_validate_vars
V_TAG=v0.2.0
V_REF=refs/tags/v0.2.0
V_REF_NAME=v0.2.0
run_validate "$validate_repo"
[ "$STATUS" -ne 0 ] || fail "wrong version tag was accepted"
assert_contains "$OUTPUT" "does not match app.version" "version tag rejection"

reset_validate_vars
V_TAG=v0.1.0-rc.1
V_REF=refs/tags/v0.1.0-rc.1
V_REF_NAME=v0.1.0-rc.1
run_validate "$validate_repo"
[ "$STATUS" -ne 0 ] || fail "prerelease tag was accepted"
assert_contains "$OUTPUT" "stable vMAJOR.MINOR.PATCH" "prerelease tag rejection"

for variant in \
	'missing-build|build.json|DELETE|build.json' \
	'zero-build|build.json|{"build": 0}|build.json' \
	'extra-build-field|build.json|{"build": 123, "extra": 1}|build.json' \
	'leading-zero-build|build.json|{"build": 0123}|build.json' \
	'over-limit-build|build.json|{"build": 2100000001}|between 1 and 2100000000'; do
	IFS='|' read -r label file content expected <<<"$variant"
	variant_repo="$WORK/validate-$label"
	variant_sha=$(make_validate_variant "$variant_repo" "$file" "$content")
	reset_validate_vars
	V_SHA=$variant_sha
	run_validate "$variant_repo"
	[ "$STATUS" -ne 0 ] || fail "invalid checked-in $label was accepted"
	assert_contains "$OUTPUT" "$expected" "$label rejection"
done
variant_repo="$WORK/validate-workspace-version-mismatch"
variant_sha=$(make_validate_variant "$variant_repo" Cargo.toml $'[workspace]\nmembers = []\n\n[workspace.package]\nversion = "0.2.0"\n')
reset_validate_vars
V_SHA=$variant_sha
run_validate "$variant_repo"
[ "$STATUS" -ne 0 ] || fail "workspace version mismatch was accepted"
assert_contains "$OUTPUT" 'does not match leptoskit.toml' "workspace version mismatch rejection"
variant_repo="$WORK/validate-multiline-build"
variant_sha=$(make_validate_variant "$variant_repo" build.json $'{"build": 123}\nextra')
reset_validate_vars
V_SHA=$variant_sha
run_validate "$variant_repo"
[ "$STATUS" -ne 0 ] || fail "multiline build.json was accepted"
assert_contains "$OUTPUT" "build.json" "multiline build rejection"

reset_validate_vars
V_PLAY_CERT=""
run_validate "$validate_repo"
[ "$STATUS" -ne 0 ] || fail "missing Play certificate fingerprint was accepted"
assert_contains "$OUTPUT" "fingerprint" "missing fingerprint rejection"

reset_validate_vars
V_PLAY_CERT=not-a-fingerprint
run_validate "$validate_repo"
[ "$STATUS" -ne 0 ] || fail "invalid certificate fingerprint was accepted"

reset_validate_vars
V_SOLANA_CERT=$V_PLAY_CERT
run_validate "$validate_repo"
[ "$STATUS" -ne 0 ] || fail "equal Play and Solana fingerprints were accepted"
assert_contains "$OUTPUT" "distinct" "duplicate signing key rejection"

reset_validate_vars
V_EVENT=workflow_dispatch
V_REF=refs/heads/main
V_REF_TYPE=branch
V_REF_NAME=main
V_TAG=""
V_DRAFT=""
V_PRERELEASE=""
V_DRY_RUN=true
V_PLAY_CERT=""
V_SOLANA_CERT=""
run_validate "$validate_repo"
assert_status 0 "manual unsigned credential-free dry run guard"
assert_contains "$OUTPUT" "dry_run=true" "manual dry run output"
assert_contains "$OUTPUT" "signing=false" "manual dry run signing output"
assert_file_contains "$WORK/github-output" "signing=false" "manual dry run GitHub signing output"

reset_validate_vars
V_EVENT=workflow_dispatch
V_REF=refs/heads/main
V_REF_TYPE=branch
V_REF_NAME=main
V_TAG=""
V_DRAFT=""
V_PRERELEASE=""
V_DRY_RUN=false
run_validate "$validate_repo"
[ "$STATUS" -ne 0 ] || fail "manual non-dry-run was accepted"
assert_contains "$OUTPUT" "dry-run" "manual signing rejection"

reset_validate_vars
V_EVENT=workflow_dispatch
V_REF=refs/heads/feature
V_REF_TYPE=branch
V_REF_NAME=feature
V_TAG=""
V_DRAFT=""
V_PRERELEASE=""
V_DRY_RUN=true
run_validate "$validate_repo"
[ "$STATUS" -ne 0 ] || fail "manual dry run from feature branch was accepted"

reset_validate_vars
V_EVENT=push
run_validate "$validate_repo"
[ "$STATUS" -ne 0 ] || fail "push event was accepted"

reset_validate_vars
V_SHA=1111111111111111111111111111111111111111
run_validate "$validate_repo"
[ "$STATUS" -ne 0 ] || fail "commit mismatch was accepted"

tag_repo="$WORK/validate-tag-repo"
make_validate_repo "$tag_repo"
git -C "$tag_repo" checkout -q -b feature
printf '\n# feature-only change\n' >>"$tag_repo/leptoskit.toml"
git -C "$tag_repo" add leptoskit.toml
git -C "$tag_repo" commit -q -m feature
FEATURE_SHA=$(git -C "$tag_repo" rev-parse HEAD)
git -C "$tag_repo" tag -f v0.1.0 "$FEATURE_SHA" >/dev/null
git -C "$tag_repo" update-ref refs/remotes/origin/main "$MAIN_SHA"
reset_validate_vars
V_SHA=$FEATURE_SHA
run_validate "$tag_repo"
[ "$STATUS" -ne 0 ] || fail "tag on a non-main commit was accepted"
assert_contains "$OUTPUT" "does not point to a commit carried by main" "main ancestry rejection"

bad_version_repo="$WORK/validate-bad-version-repo"
make_validate_repo "$bad_version_repo"
git -C "$bad_version_repo" checkout -q -b bad-version
sed 's/^version = "0.1.0"$/version = "0.1.0-rc.1"/' \
	"$bad_version_repo/leptoskit.toml" >"$bad_version_repo/leptoskit.toml.tmp"
mv "$bad_version_repo/leptoskit.toml.tmp" "$bad_version_repo/leptoskit.toml"
git -C "$bad_version_repo" add leptoskit.toml
git -C "$bad_version_repo" commit -q -m bad-version
BAD_VERSION_SHA=$(git -C "$bad_version_repo" rev-parse HEAD)
git -C "$bad_version_repo" tag -f v0.1.0 "$BAD_VERSION_SHA" >/dev/null
git -C "$bad_version_repo" update-ref refs/remotes/origin/main "$BAD_VERSION_SHA"
reset_validate_vars
V_SHA=$BAD_VERSION_SHA
run_validate "$bad_version_repo"
[ "$STATUS" -ne 0 ] || fail "unstable app version was accepted"
assert_contains "$OUTPUT" "stable X.Y.Z" "app version rejection"

dirty_repo="$WORK/validate-dirty-repo"
make_validate_repo "$dirty_repo"
printf '\n# dirty\n' >>"$dirty_repo/leptoskit.toml"
reset_validate_vars
run_validate "$dirty_repo"
[ "$STATUS" -ne 0 ] || fail "dirty checkout was accepted"
assert_contains "$OUTPUT" "clean" "dirty checkout rejection"

pass "release guard enforces stable published main release, checked-in build.json/workspace version, main-only unsigned dry run and fail-closed inputs"

# ---------------------------------------------------------------------------
# Archive checker tests using JDK-generated ZIP fixtures.
# ---------------------------------------------------------------------------
archive_dir="$WORK/archive"
mkdir -p "$archive_dir"
valid_archive="$archive_dir/valid.aab"
make_zip "$valid_archive"
run_env QUANT_ROOT="$ROOT" bash "$ARCHIVE_CHECK" "$valid_archive"
assert_status 0 "valid archive check"
assert_contains "$OUTPUT" "archive ok" "archive checker output"

duplicate_archive="$archive_dir/duplicate.aab"
make_zip "$duplicate_archive" base/manifest/AndroidManifest.xml base/manifest/AndroidManifest.xml
run_env QUANT_ROOT="$ROOT" bash "$ARCHIVE_CHECK" "$duplicate_archive"
[ "$STATUS" -ne 0 ] || fail "duplicate archive was accepted"
assert_contains "$OUTPUT" "duplicate" "duplicate archive rejection"

for bad_entry in upload.jks keystore.properties local.properties ../escape.txt; do
	bad_archive="$archive_dir/bad-${bad_entry//\//_}"
	make_zip "$bad_archive" base/manifest/AndroidManifest.xml "$bad_entry"
	run_env QUANT_ROOT="$ROOT" bash "$ARCHIVE_CHECK" "$bad_archive"
	[ "$STATUS" -ne 0 ] || fail "archive with $bad_entry was accepted"
	assert_contains "$OUTPUT" "forbidden" "archive rejection for $bad_entry"
done

not_zip="$archive_dir/not-a.zip"
printf 'not a zip\n' >"$not_zip"
run_env QUANT_ROOT="$ROOT" bash "$ARCHIVE_CHECK" "$not_zip"
[ "$STATUS" -ne 0 ] || fail "non-ZIP file was accepted"
assert_contains "$OUTPUT" "readable" "non-ZIP rejection"

ln -sf "$valid_archive" "$archive_dir/symlink.aab"
run_env QUANT_ROOT="$ROOT" bash "$ARCHIVE_CHECK" "$archive_dir/symlink.aab"
[ "$STATUS" -ne 0 ] || fail "symlink archive was accepted"
pass "archive checker rejects duplicates, traversal, signing material and invalid files"

# ---------------------------------------------------------------------------
# Artifact verification tests (synthetic ZIPs and mocked Java/SDK tools).
# ---------------------------------------------------------------------------
BUNDLETOOL="$WORK/bundletool-all-1.18.3.jar"
printf 'synthetic jar placeholder\n' >"$BUNDLETOOL"
verify_dir="$WORK/verify"
mkdir -p "$verify_dir"
aab_file="$verify_dir/phone.aab"
apk_file="$verify_dir/phone.apk"
make_zip "$aab_file"
make_zip "$apk_file"
java_log="$WORK/logs/java.log"
apksigner_log="$WORK/logs/apksigner.log"
aapt2_log="$WORK/logs/aapt2.log"
: >"$java_log"
: >"$apksigner_log"
: >"$aapt2_log"

run_verify() {
	local kind=$1 artifact=$2 code=${3:-123} version=${4:-0.1.0} cert=${5:-$cert_a}
	run_env \
		QUANT_ROOT="$ROOT" \
		JAVA_BIN="$FAKEBIN/fake-java" \
		BUNDLETOOL_JAR="$BUNDLETOOL" \
		APKSIGNER="$FAKEBIN/apksigner" \
		AAPT2="$FAKEBIN/aapt2" \
		FAKE_JAVA_LOG="$java_log" \
		FAKE_APKSIGNER_LOG="$apksigner_log" \
		FAKE_AAPT2_LOG="$aapt2_log" \
		FAKE_JAVA_VERSION="$version" \
		FAKE_JAVA_PACKAGE="${FAKE_JAVA_PACKAGE:-dev.leptoskit.quant}" \
		FAKE_JAVA_ABI="${FAKE_JAVA_ABI:-arm64-v8a}" \
		FAKE_JAVA_CERT_MISMATCH="${FAKE_JAVA_CERT_MISMATCH:-0}" \
		FAKE_JAVA_BAD_SHA="${FAKE_JAVA_BAD_SHA:-0}" \
		FAKE_JAVA_FAIL="${FAKE_JAVA_FAIL:-0}" \
		FAKE_APKSIGNER_FAIL="${FAKE_APKSIGNER_FAIL:-0}" \
		FAKE_APKSIGNER_V2="${FAKE_APKSIGNER_V2:-true}" \
		FAKE_APKSIGNER_CERT="${FAKE_APKSIGNER_CERT:-$cert_b}" \
		FAKE_APKSIGNER_BAD_CERT="${FAKE_APKSIGNER_BAD_CERT:-0}" \
		FAKE_APKSIGNER_MULTI="${FAKE_APKSIGNER_MULTI:-0}" \
		FAKE_AAPT2_FAIL="${FAKE_AAPT2_FAIL:-0}" \
		FAKE_APK_PACKAGE="${FAKE_APK_PACKAGE:-dev.leptoskit.quant}" \
		FAKE_APK_CODE="${FAKE_APK_CODE:-$code}" \
		FAKE_APK_VERSION="${FAKE_APK_VERSION:-$version}" \
		FAKE_APK_MIN="${FAKE_APK_MIN:-26}" \
		FAKE_APK_TARGET="${FAKE_APK_TARGET:-36}" \
		FAKE_APK_DEBUGGABLE="${FAKE_APK_DEBUGGABLE:-0}" \
		FAKE_APK_ABI="${FAKE_APK_ABI:-arm64-v8a}" \
		bash "$VERIFY" "$kind" "$artifact" "$code" "$version" "$cert"
}

run_verify aab "$aab_file"
assert_status 0 "valid AAB verification"
assert_contains "$OUTPUT" "Verified signed phone AAB" "AAB verification output"
assert_contains "$(cat "$java_log")" "scripts/VerifyAndroidBundle.java android" "AAB verifier invocation"
assert_contains "$(cat "$java_log")" "$BUNDLETOOL" "AAB verifier uses bundletool"
assert_contains "$(cat "$java_log")" "$cert_a" "AAB verifier uses expected certificate"

for scenario in package version abi cert sha tree fail; do
	case "$scenario" in
	package) env_prefix=(FAKE_JAVA_PACKAGE=com.example.bad) ;;
	version) env_prefix=(FAKE_JAVA_VERSION=9.9.9) ;;
	abi) env_prefix=(FAKE_JAVA_ABI=x86_64) ;;
	cert) env_prefix=(FAKE_JAVA_CERT_MISMATCH=1) ;;
	sha) env_prefix=(FAKE_JAVA_BAD_SHA=1) ;;
	tree) env_prefix=() ;;
	fail) env_prefix=(FAKE_JAVA_FAIL=1) ;;
	esac
	if [[ $scenario == tree ]]; then
		dup="$verify_dir/duplicate.aab"
		make_zip "$dup" base/manifest/AndroidManifest.xml base/manifest/AndroidManifest.xml
		run_verify aab "$dup"
		[ "$STATUS" -ne 0 ] || fail "duplicate AAB archive was accepted"
		assert_contains "$OUTPUT" "duplicate" "duplicate AAB rejection"
	else
		run_env \
			QUANT_ROOT="$ROOT" \
			JAVA_BIN="$FAKEBIN/fake-java" \
			BUNDLETOOL_JAR="$BUNDLETOOL" \
			FAKE_JAVA_LOG="$java_log" \
			FAKE_JAVA_VERSION=0.1.0 \
			FAKE_JAVA_PACKAGE=dev.leptoskit.quant \
			FAKE_JAVA_ABI=arm64-v8a \
			FAKE_JAVA_CERT_MISMATCH=0 \
			FAKE_JAVA_BAD_SHA=0 \
			FAKE_JAVA_FAIL=0 \
			"${env_prefix[@]}" \
			bash "$VERIFY" aab "$aab_file" 123 0.1.0 "$cert_a"
		[ "$STATUS" -ne 0 ] || fail "invalid AAB scenario $scenario was accepted"
	fi
done
for bad_entry in upload.jks keystore.properties local.properties; do
	bad_archive="$verify_dir/bad-entry"
	make_zip "$bad_archive" base/manifest/AndroidManifest.xml "$bad_entry"
	run_verify aab "$bad_archive"
	[ "$STATUS" -ne 0 ] || fail "AAB with $bad_entry was accepted"
	assert_contains "$OUTPUT" "forbidden" "signing-material rejection for $bad_entry"
done
run_env QUANT_ROOT="$ROOT" JAVA_BIN="$FAKEBIN/fake-java" BUNDLETOOL_JAR= FAKE_JAVA_LOG="$java_log" \
	bash "$VERIFY" aab "$aab_file" 123 0.1.0 "$cert_a"
[ "$STATUS" -ne 0 ] || fail "missing BUNDLETOOL_JAR was accepted"
ln -sf "$aab_file" "$verify_dir/symlink.aab"
run_env QUANT_ROOT="$ROOT" JAVA_BIN="$FAKEBIN/fake-java" BUNDLETOOL_JAR="$BUNDLETOOL" FAKE_JAVA_LOG="$java_log" \
	bash "$VERIFY" aab "$verify_dir/symlink.aab" 123 0.1.0 "$cert_a"
[ "$STATUS" -ne 0 ] || fail "symlink artifact was accepted"

run_verify apk "$apk_file" 123 0.1.0 "$cert_b"
assert_status 0 "valid APK verification"
assert_contains "$OUTPUT" "Verified signed phone APK" "APK verification output"
assert_contains "$(cat "$apksigner_log")" "verify --verbose --print-certs" "apksigner invocation"
assert_contains "$(cat "$aapt2_log")" "dump badging" "aapt2 invocation"

for scenario in cert multi no-v2 unsigned debuggable abi package code version min target tree; do
	case "$scenario" in
	cert) extra=(FAKE_APKSIGNER_BAD_CERT=1 FAKE_APKSIGNER_CERT="$cert_b" FAKE_APKSIGNER_V2=true FAKE_APKSIGNER_MULTI=0 FAKE_APKSIGNER_FAIL=0) ;;
	multi) extra=(FAKE_APKSIGNER_MULTI=1 FAKE_APKSIGNER_CERT="$cert_b" FAKE_APKSIGNER_V2=true) ;;
	no-v2) extra=(FAKE_APKSIGNER_V2="true false" FAKE_APKSIGNER_CERT="$cert_b") ;;
	unsigned) extra=(FAKE_APKSIGNER_FAIL=1 FAKE_APKSIGNER_CERT="$cert_b") ;;
	debuggable) extra=(FAKE_APK_DEBUGGABLE=1 FAKE_APKSIGNER_CERT="$cert_b") ;;
	abi) extra=(FAKE_APK_ABI=x86_64 FAKE_APKSIGNER_CERT="$cert_b") ;;
	package) extra=(FAKE_APK_PACKAGE=com.example.bad FAKE_APKSIGNER_CERT="$cert_b") ;;
	code) extra=(FAKE_APK_CODE=999 FAKE_APKSIGNER_CERT="$cert_b") ;;
	version) extra=(FAKE_APK_VERSION=9.9.9 FAKE_APKSIGNER_CERT="$cert_b") ;;
	min) extra=(FAKE_APK_MIN=30 FAKE_APKSIGNER_CERT="$cert_b") ;;
	target) extra=(FAKE_APK_TARGET=35 FAKE_APKSIGNER_CERT="$cert_b") ;;
	tree) extra=() ;;
	esac
	if [[ $scenario == tree ]]; then
		dup="$verify_dir/duplicate.apk"
		make_zip "$dup" AndroidManifest.xml AndroidManifest.xml
		run_env \
			QUANT_ROOT="$ROOT" \
			APKSIGNER="$FAKEBIN/apksigner" \
			AAPT2="$FAKEBIN/aapt2" \
			FAKE_APKSIGNER_LOG="$apksigner_log" \
			FAKE_AAPT2_LOG="$aapt2_log" \
			FAKE_APKSIGNER_CERT="$cert_b" \
			FAKE_APKSIGNER_V2=true \
			FAKE_APK_CODE=123 FAKE_APK_VERSION=0.1.0 FAKE_APK_MIN=26 FAKE_APK_TARGET=36 \
			FAKE_APK_ABI=arm64-v8a FAKE_APK_PACKAGE=dev.leptoskit.quant FAKE_APK_DEBUGGABLE=0 \
			bash "$VERIFY" apk "$dup" 123 0.1.0 "$cert_b"
	else
		run_env \
			QUANT_ROOT="$ROOT" \
			APKSIGNER="$FAKEBIN/apksigner" \
			AAPT2="$FAKEBIN/aapt2" \
			FAKE_APKSIGNER_LOG="$apksigner_log" \
			FAKE_AAPT2_LOG="$aapt2_log" \
			FAKE_APK_CODE=123 \
			FAKE_APK_VERSION=0.1.0 \
			FAKE_APK_MIN=26 \
			FAKE_APK_TARGET=36 \
			FAKE_APK_ABI=arm64-v8a \
			FAKE_APK_PACKAGE=dev.leptoskit.quant \
			FAKE_APK_DEBUGGABLE=0 \
			"${extra[@]}" \
			bash "$VERIFY" apk "$apk_file" 123 0.1.0 "$cert_b"
	fi
	[ "$STATUS" -ne 0 ] || fail "invalid APK scenario $scenario was accepted"
done
pass "artifact verification checks package, version, signature, ABI, duplicates and signing material"

# ---------------------------------------------------------------------------
# Build/staging tests with fake LeptosKit and verifier tools.
# ---------------------------------------------------------------------------
build_repo="$WORK/build-repo"
cp -a "$BUILD_TEMPLATE" "$build_repo"
BUILD_COMMIT=$(git -C "$build_repo" rev-parse HEAD)
play_keystore_b64=$(printf 'fixture-play-keystore-not-a-real-key' | base64 | tr -d '\r\n')
solana_keystore_b64=$(printf 'fixture-solana-keystore-not-a-real-key' | base64 | tr -d '\r\n')
play_secret=a-play-secret-canary
solana_secret=a-solana-secret-canary
leptoskit_log="$WORK/logs/leptoskit.log"
leptoskit_env_log="$WORK/logs/leptoskit-env.log"
: >"$leptoskit_log"
: >"$leptoskit_env_log"

build_env_common=(
	PATH="$TEST_PATH"
	HOME="$WORK/home"
	XDG_CONFIG_HOME="$WORK/home/.config"
	XDG_DATA_HOME="$WORK/home/.local/share"
	LANG=C
	LC_ALL=C
	TMPDIR="$WORK/tmp"
	GIT_CONFIG_GLOBAL=/dev/null
	QUANT_ROOT="$build_repo"
	EXPECTED_COMMIT="$BUILD_COMMIT"
	UPLOAD_CERT_SHA256="$cert_a"
	SOLANA_UPLOAD_CERT_SHA256="$cert_b"
	LEPTOSKIT_BIN=leptoskit
	BUNDLETOOL_JAR="$BUNDLETOOL"
	JAVA_BIN="$FAKEBIN/fake-java"
	APKSIGNER="$FAKEBIN/apksigner"
	AAPT2="$FAKEBIN/aapt2"
	FAKE_ZIP_FIXTURE_CLASSES="$WORK/zipfixture"
	FAKE_LEPTOSKIT_LOG="$leptoskit_log"
	FAKE_LEPTOSKIT_ENV_LOG="$leptoskit_env_log"
	FAKE_JAVA_LOG="$java_log"
	FAKE_APKSIGNER_LOG="$apksigner_log"
	FAKE_AAPT2_LOG="$aapt2_log"
	FAKE_JAVA_VERSION=0.1.0
	FAKE_JAVA_PACKAGE=dev.leptoskit.quant
	FAKE_JAVA_ABI=arm64-v8a
	FAKE_JAVA_ACTUAL_CERT="$cert_a"
	FAKE_JAVA_CERT_MISMATCH=0
	FAKE_JAVA_BAD_SHA=0
	FAKE_JAVA_FAIL=0
	FAKE_APKSIGNER_CERT="$cert_b"
	FAKE_APKSIGNER_V2=true
	FAKE_APKSIGNER_FAIL=0
	FAKE_APKSIGNER_MULTI=0
	FAKE_APKSIGNER_BAD_CERT=0
	FAKE_APK_CODE=123
	FAKE_APK_VERSION=0.1.0
	FAKE_APK_MIN=26
	FAKE_APK_TARGET=36
	FAKE_APK_ABI=arm64-v8a
	FAKE_APK_PACKAGE=dev.leptoskit.quant
	FAKE_APK_DEBUGGABLE=0
	FAKE_AAPT2_FAIL=0
)

run_build() {
	local target=$1 stage=$2
	shift 2
	run_env "${build_env_common[@]}" "$@" bash "$BUILD" "$target" "$stage"
}

run_build_dry() {
	local target=$1 stage=$2
	shift 2
	run_env "${build_env_common[@]}" "$@" bash "$BUILD" --dry-run "$target" "$stage"
}

# Credential-free unsigned dry runs validate both targets and never build.
dry_play="$WORK/dry-play"
dry_solana="$WORK/dry-solana"
: >"$leptoskit_log"
run_build_dry play "$dry_play"
assert_status 0 "Play unsigned dry run"
assert_contains "$OUTPUT" "Dry run (unsigned)" "Play dry run output"
run_build_dry solana "$dry_solana"
assert_status 0 "Solana unsigned dry run"
assert_contains "$OUTPUT" "Dry run (unsigned)" "Solana dry run output"
[ ! -s "$leptoskit_log" ] || fail "unsigned dry run invoked leptoskit"
[[ -z $(find "$dry_play" -mindepth 1 -print) ]] || fail "Play dry run staged an artifact"
[[ -z $(find "$dry_solana" -mindepth 1 -print) ]] || fail "Solana dry run staged an artifact"
fresh="$WORK/dry-credentialed"
run_build_dry play "$fresh" LEPTOSKIT_ANDROID_KEYSTORE_PASSWORD="$play_secret"
[ "$STATUS" -ne 0 ] || fail "unsigned dry run accepted a signing credential"
assert_contains "$OUTPUT" "credential variable" "unsigned dry run credential rejection"
fresh="$WORK/dry-token"
run_build_dry solana "$fresh" OP_SERVICE_ACCOUNT_TOKEN=fixture-token
[ "$STATUS" -ne 0 ] || fail "unsigned dry run accepted a service account token"
assert_contains "$OUTPUT" "OP_SERVICE_ACCOUNT_TOKEN" "unsigned dry run service account token rejection"
[ ! -s "$leptoskit_log" ] || fail "failed dry run invoked leptoskit"
fresh="$WORK/dry-old-var"
run_build_dry play "$fresh" PHONE_VERSION_CODE=999 ANDROID_PHONE_VERSION_CODE=888
assert_status 0 "unsigned dry run ignores retired version code variables"
assert_contains "$OUTPUT" "versionCode=123" "unsigned dry run uses checked-in build.json"
assert_not_contains "$OUTPUT" "versionCode=999" "unsigned dry run ignores PHONE_VERSION_CODE"
fresh="$WORK/dry-invalid-build"
cp -a "$build_repo" "$fresh"
printf '{"build": 0}\n' >"$fresh/build.json"
git -C "$fresh" add build.json
GIT_CONFIG_GLOBAL=/dev/null GIT_CONFIG_NOSYSTEM=1 \
	git -C "$fresh" -c user.name='Quant Test' -c user.email='quant-test@example.invalid' \
	-c commit.gpgsign=false -c tag.gpgsign=false commit -q -m 'invalid build'
bad_build_sha=$(git -C "$fresh" rev-parse HEAD)
run_env "${build_env_common[@]}" QUANT_ROOT="$fresh" EXPECTED_COMMIT="$bad_build_sha" \
	bash "$BUILD" --dry-run play "$WORK/dry-invalid-build-stage"
[ "$STATUS" -ne 0 ] || fail "unsigned dry run accepted invalid build.json"
assert_contains "$OUTPUT" "build.json" "unsigned dry run build.json mismatch rejection"
[ ! -s "$leptoskit_log" ] || fail "invalid build.json dry run invoked leptoskit"

# The build script must reject a leaked token at entry, before it sources
# common.sh or any other script. The copy has no common.sh beside it so a
# regression that sources first fails with the missing-file error instead.
token_guard_dir="$WORK/token-guard"
mkdir -p "$token_guard_dir"
cp "$BUILD" "$token_guard_dir/build-and-verify.sh"
token_guard_stage="$WORK/token-guard-stage"
run_env OP_SERVICE_ACCOUNT_TOKEN=fixture-token \
	bash "$token_guard_dir/build-and-verify.sh" --dry-run play "$token_guard_stage"
[ "$STATUS" -ne 0 ] || fail "build script accepted a service account token at entry"
assert_contains "$OUTPUT" "OP_SERVICE_ACCOUNT_TOKEN" "build entry token guard error"
assert_not_contains "$OUTPUT" "common.sh" "build entry token guard must fail before sourcing common.sh"
[ ! -e "$token_guard_stage" ] || fail "build entry token guard created an output directory"
run_env OP_SERVICE_ACCOUNT_TOKEN= \
	bash "$token_guard_dir/build-and-verify.sh" --dry-run play "$token_guard_stage"
[ "$STATUS" -ne 0 ] || fail "build script accepted an empty service account token variable at entry"
assert_contains "$OUTPUT" "OP_SERVICE_ACCOUNT_TOKEN" "build entry token guard rejects present empty variable"

fresh="$WORK/stage-token-leak"
: >"$leptoskit_log"
run_build play "$fresh" \
	OP_SERVICE_ACCOUNT_TOKEN=fixture-token \
	LEPTOSKIT_ANDROID_KEYSTORE_BASE64="$play_keystore_b64" \
	LEPTOSKIT_ANDROID_KEYSTORE_PASSWORD="$play_secret" \
	LEPTOSKIT_ANDROID_KEY_ALIAS=play-upload \
	LEPTOSKIT_ANDROID_KEY_PASSWORD="$play_secret-key"
[ "$STATUS" -ne 0 ] || fail "signed build accepted a service account token"
assert_contains "$OUTPUT" "OP_SERVICE_ACCOUNT_TOKEN" "signed build token guard error"
[ ! -s "$leptoskit_log" ] || fail "token-guarded signed build invoked leptoskit"

play_stage="$WORK/stage-play"
: >"$leptoskit_log"
run_build play "$play_stage" \
	LEPTOSKIT_ANDROID_KEYSTORE_BASE64="$play_keystore_b64" \
	LEPTOSKIT_ANDROID_KEYSTORE_PASSWORD="$play_secret" \
	LEPTOSKIT_ANDROID_KEY_ALIAS=play-upload \
	LEPTOSKIT_ANDROID_KEY_PASSWORD="$play_secret-key"
assert_status 0 "Play build and verify"
assert_contains "$(cat "$leptoskit_log")" "--app-target android build --release --build-number 123" "leptoskit build args"
assert_file_contains "$leptoskit_env_log" "KEYSTORE_BASE64=$play_keystore_b64" "Play keystore passed to Gradle build"
[[ $(stage_entry_names "$play_stage") == "quant-0.1.0-123.aab" ]] ||
	fail "Play stage must contain only the expected AAB"
assert_not_contains "$OUTPUT" "$play_keystore_b64" "Play build output leaks keystore"
assert_not_contains "$OUTPUT" "$play_secret" "Play build output leaks password"

for bad_name in missing_keystore invalid_base64 debug_alias missing_password; do
	fresh="$WORK/stage-bad-$bad_name"
	: >"$leptoskit_log"
	case "$bad_name" in
	missing_keystore)
		extra=(LEPTOSKIT_ANDROID_KEYSTORE_BASE64= LEPTOSKIT_ANDROID_KEYSTORE_PASSWORD="$play_secret" LEPTOSKIT_ANDROID_KEY_ALIAS=play-upload LEPTOSKIT_ANDROID_KEY_PASSWORD=pass)
		;;
	invalid_base64)
		extra=(LEPTOSKIT_ANDROID_KEYSTORE_BASE64='not base64 !!!' LEPTOSKIT_ANDROID_KEYSTORE_PASSWORD="$play_secret" LEPTOSKIT_ANDROID_KEY_ALIAS=play-upload LEPTOSKIT_ANDROID_KEY_PASSWORD=pass)
		;;
	debug_alias)
		extra=(LEPTOSKIT_ANDROID_KEYSTORE_BASE64="$play_keystore_b64" LEPTOSKIT_ANDROID_KEYSTORE_PASSWORD="$play_secret" LEPTOSKIT_ANDROID_KEY_ALIAS=androiddebugkey LEPTOSKIT_ANDROID_KEY_PASSWORD=pass)
		;;
	missing_password)
		extra=(LEPTOSKIT_ANDROID_KEYSTORE_BASE64="$play_keystore_b64" LEPTOSKIT_ANDROID_KEYSTORE_PASSWORD= LEPTOSKIT_ANDROID_KEY_ALIAS=play-upload LEPTOSKIT_ANDROID_KEY_PASSWORD=pass)
		;;
	esac
	run_build play "$fresh" "${extra[@]}"
	[ "$STATUS" -ne 0 ] || fail "Play build accepted $bad_name"
	[ ! -s "$leptoskit_log" ] || fail "Play build called leptoskit for $bad_name"
done

fresh="$WORK/stage-wrong-cert"
run_build play "$fresh" \
	LEPTOSKIT_ANDROID_KEYSTORE_BASE64="$play_keystore_b64" \
	LEPTOSKIT_ANDROID_KEYSTORE_PASSWORD="$play_secret" \
	LEPTOSKIT_ANDROID_KEY_ALIAS=play-upload \
	LEPTOSKIT_ANDROID_KEY_PASSWORD="$play_secret-key" \
	UPLOAD_CERT_SHA256="$cert_b"
[ "$STATUS" -ne 0 ] || fail "Play build accepted wrong certificate"
[[ -z $(find "$fresh" -maxdepth 1 -type f -print) ]] || fail "failed verification staged an artifact"

fresh="$WORK/stage-build-fail"
run_build play "$fresh" \
	FAKE_LEPTOSKIT_FAIL=1 \
	LEPTOSKIT_ANDROID_KEYSTORE_BASE64="$play_keystore_b64" \
	LEPTOSKIT_ANDROID_KEYSTORE_PASSWORD="$play_secret" \
	LEPTOSKIT_ANDROID_KEY_ALIAS=play-upload \
	LEPTOSKIT_ANDROID_KEY_PASSWORD="$play_secret-key"
[ "$STATUS" -ne 0 ] || fail "failed leptoskit build was accepted"

fresh="$WORK/stage-unsigned"
run_build play "$fresh" \
	FAKE_LEPTOSKIT_UNSIGNED=1 \
	LEPTOSKIT_ANDROID_KEYSTORE_BASE64="$play_keystore_b64" \
	LEPTOSKIT_ANDROID_KEYSTORE_PASSWORD="$play_secret" \
	LEPTOSKIT_ANDROID_KEY_ALIAS=play-upload \
	LEPTOSKIT_ANDROID_KEY_PASSWORD="$play_secret-key"
[ "$STATUS" -ne 0 ] || fail "unsigned release APK was accepted"

run_build play "$build_repo/stage-inside" \
	LEPTOSKIT_ANDROID_KEYSTORE_BASE64="$play_keystore_b64" \
	LEPTOSKIT_ANDROID_KEYSTORE_PASSWORD="$play_secret" \
	LEPTOSKIT_ANDROID_KEY_ALIAS=play-upload \
	LEPTOSKIT_ANDROID_KEY_PASSWORD="$play_secret-key"
[ "$STATUS" -ne 0 ] || fail "stage directory inside checkout was accepted"

nonempty="$WORK/stage-nonempty"
mkdir -p "$nonempty"
printf 'existing\n' >"$nonempty/existing"
run_build play "$nonempty" \
	LEPTOSKIT_ANDROID_KEYSTORE_BASE64="$play_keystore_b64" \
	LEPTOSKIT_ANDROID_KEYSTORE_PASSWORD="$play_secret" \
	LEPTOSKIT_ANDROID_KEY_ALIAS=play-upload \
	LEPTOSKIT_ANDROID_KEY_PASSWORD="$play_secret-key"
[ "$STATUS" -ne 0 ] || fail "non-empty stage directory was accepted"

# Solana uses the dedicated key remapped for the child build only.
solana_stage="$WORK/stage-solana"
: >"$leptoskit_log"
run_build solana "$solana_stage" \
	LEPTOSKIT_SOLANA_KEYSTORE_BASE64="$solana_keystore_b64" \
	LEPTOSKIT_SOLANA_KEYSTORE_PASSWORD="$solana_secret" \
	LEPTOSKIT_SOLANA_KEY_ALIAS=solana-upload \
	LEPTOSKIT_SOLANA_KEY_PASSWORD="$solana_secret-key"
assert_status 0 "Solana build and verify"
assert_file_contains "$leptoskit_env_log" "KEYSTORE_BASE64=$solana_keystore_b64" "Solana key remapped for Gradle build"
assert_file_not_contains "$leptoskit_env_log" "$play_keystore_b64" "Solana build must not see Play keystore"
assert_file_contains "$leptoskit_env_log" "SOLANA_KEYSTORE_BASE64=" "Solana source variable is not passed to Gradle"
[[ $(stage_entry_names "$solana_stage") == "quant-0.1.0-123.apk" ]] ||
	fail "Solana stage must contain only the expected APK"
assert_not_contains "$OUTPUT" "$solana_keystore_b64" "Solana build output leaks keystore"
assert_not_contains "$OUTPUT" "$solana_secret" "Solana build output leaks password"

fresh="$WORK/stage-solana-play-env"
run_build solana "$fresh" \
	LEPTOSKIT_ANDROID_KEYSTORE_BASE64="$play_keystore_b64" \
	LEPTOSKIT_ANDROID_KEYSTORE_PASSWORD="$play_secret" \
	LEPTOSKIT_ANDROID_KEY_ALIAS=play-upload \
	LEPTOSKIT_ANDROID_KEY_PASSWORD="$play_secret-key" \
	LEPTOSKIT_SOLANA_KEYSTORE_BASE64="$solana_keystore_b64" \
	LEPTOSKIT_SOLANA_KEYSTORE_PASSWORD="$solana_secret" \
	LEPTOSKIT_SOLANA_KEY_ALIAS=solana-upload \
	LEPTOSKIT_SOLANA_KEY_PASSWORD="$solana_secret-key"
[ "$STATUS" -ne 0 ] || fail "Solana build accepted Play signing environment"

fresh="$WORK/stage-play-solana-env"
run_build play "$fresh" \
	LEPTOSKIT_ANDROID_KEYSTORE_BASE64="$play_keystore_b64" \
	LEPTOSKIT_ANDROID_KEYSTORE_PASSWORD="$play_secret" \
	LEPTOSKIT_ANDROID_KEY_ALIAS=play-upload \
	LEPTOSKIT_ANDROID_KEY_PASSWORD="$play_secret-key" \
	LEPTOSKIT_SOLANA_KEYSTORE_BASE64="$solana_keystore_b64"
[ "$STATUS" -ne 0 ] || fail "Play build accepted Solana signing environment"

fresh="$WORK/stage-commit-mismatch"
run_build play "$fresh" \
	EXPECTED_COMMIT=ffffffffffffffffffffffffffffffffffffffff \
	LEPTOSKIT_ANDROID_KEYSTORE_BASE64="$play_keystore_b64" \
	LEPTOSKIT_ANDROID_KEYSTORE_PASSWORD="$play_secret" \
	LEPTOSKIT_ANDROID_KEY_ALIAS=play-upload \
	LEPTOSKIT_ANDROID_KEY_PASSWORD="$play_secret-key"
[ "$STATUS" -ne 0 ] || fail "commit mismatch was accepted before build"

printf '\n# dirty\n' >>"$build_repo/platforms/android/app/build.gradle.kts"
fresh="$WORK/stage-dirty"
run_build play "$fresh" \
	LEPTOSKIT_ANDROID_KEYSTORE_BASE64="$play_keystore_b64" \
	LEPTOSKIT_ANDROID_KEYSTORE_PASSWORD="$play_secret" \
	LEPTOSKIT_ANDROID_KEY_ALIAS=play-upload \
	LEPTOSKIT_ANDROID_KEY_PASSWORD="$play_secret-key"
[ "$STATUS" -ne 0 ] || fail "dirty build checkout was accepted"
git -C "$build_repo" checkout -- platforms/android/app/build.gradle.kts

pass "build and signing isolate Play/Solana credentials, support unsigned dry runs and stage only verified artifacts"

# ---------------------------------------------------------------------------
# Packaging tests: checksums, metadata and no signing data.
# ---------------------------------------------------------------------------
run_env "${build_env_common[@]}" bash "$PACKAGE" play "$play_stage"
assert_status 0 "package Play artifact"
assert_file_contains "$play_stage/SHA256SUMS" "quant-0.1.0-123.aab" "Play checksum file"
[[ $(stage_entry_names "$play_stage" | tr '\n' ' ') == "SHA256SUMS metadata.json quant-0.1.0-123.aab " ]] ||
	fail "Play stage has unexpected packaged files"
jq -e --arg sha "$(sha_of "$play_stage/quant-0.1.0-123.aab")" '
	.schema == 1 and
	.package == "dev.leptoskit.quant" and
	.app_version == "0.1.0" and
	.version_code == 123 and
	.artifact == "quant-0.1.0-123.aab" and
	.sha256 == $sha and
	.signing == "google-play-upload" and
	.certificate_sha256 == "'"$cert_a"'" and
	.commit == "'"$BUILD_COMMIT"'"' "$play_stage/metadata.json" >/dev/null ||
	fail "Play metadata is wrong"
for file in "$play_stage"/*; do
	if grep -Fq -- "$play_keystore_b64" "$file" 2>/dev/null || grep -Fq -- "$play_secret" "$file" 2>/dev/null; then
		fail "Play artifact package contains signing data in $file"
	fi
done

run_env "${build_env_common[@]}" bash "$PACKAGE" solana "$solana_stage"
assert_status 0 "package Solana artifact"
jq -e --arg sha "$(sha_of "$solana_stage/quant-0.1.0-123.apk")" '
	.schema == 1 and
	.package == "dev.leptoskit.quant" and
	.app_version == "0.1.0" and
	.version_code == 123 and
	.artifact == "quant-0.1.0-123.apk" and
	.sha256 == $sha and
	.signing == "solana-dapp-store" and
	.certificate_sha256 == "'"$cert_b"'"' "$solana_stage/metadata.json" >/dev/null ||
	fail "Solana metadata is wrong"
for file in "$solana_stage"/*; do
	if grep -Fq -- "$solana_keystore_b64" "$file" 2>/dev/null || grep -Fq -- "$solana_secret" "$file" 2>/dev/null; then
		fail "Solana artifact package contains signing data in $file"
	fi
done

bad_stage="$WORK/stage-extra"
mkdir -p "$bad_stage"
cp "$play_stage/quant-0.1.0-123.aab" "$bad_stage/"
make_zip "$bad_stage/extra.apk"
run_env "${build_env_common[@]}" bash "$PACKAGE" play "$bad_stage"
[ "$STATUS" -ne 0 ] || fail "packaging accepted an extra artifact"
bad_stage="$WORK/stage-symlink"
mkdir -p "$bad_stage"
ln -s "$play_stage/quant-0.1.0-123.aab" "$bad_stage/quant-0.1.0-123.aab"
run_env "${build_env_common[@]}" bash "$PACKAGE" play "$bad_stage"
[ "$STATUS" -ne 0 ] || fail "packaging accepted a symlink artifact"
run_env "${build_env_common[@]}" OP_SERVICE_ACCOUNT_TOKEN=secret-canary bash "$PACKAGE" play "$WORK/stage/missing"
[ "$STATUS" -ne 0 ] || fail "packaging accepted a secret environment variable"
run_env "${build_env_common[@]}" LEPTOSKIT_ANDROID_KEYSTORE_PASSWORD="$play_secret" bash "$PACKAGE" play "$play_stage"
[ "$STATUS" -ne 0 ] || fail "packaging accepted a signing environment variable"
run_env "${build_env_common[@]}" bash "$PACKAGE" play "$WORK/stage/missing"
[ "$STATUS" -ne 0 ] || fail "packaging accepted a missing artifact"
run_env "${build_env_common[@]}" bash "$PACKAGE" play "$play_stage"
[ "$STATUS" -ne 0 ] || fail "packaging overwrote an already packaged stage"
pass "packaging records checksums and secret-free metadata and rejects extra signing data"

# ---------------------------------------------------------------------------
# Final installed-tool pin checks.
# ---------------------------------------------------------------------------
install_script=$(cat "$ROOT/scripts/store/android/install-monosecret.sh")
assert_contains "$install_script" "monosecret_version=0.5.4" "Monosecret version pin"
assert_contains "$install_script" "monosecret_commit=3412d329b0fa1faa3fd2ef9f2866da2924404c21" "Monosecret installer commit pin"
assert_contains "$install_script" "installer_sha256=714551a685e0e6a44cd5691be71b1c463e5f7a9831949941f68ce1ee1bea2c05" "Monosecret installer checksum pin"
assert_contains "$install_script" "op_version=2.41.1" "1Password CLI version pin"
assert_contains "$install_script" "raw.githubusercontent.com/ifiokjr/monosecret/" "Monosecret installer URL"
pass "Monosecret installation pins the CLI, installer content and 1Password CLI versions"

printf 'all Android store tests passed\n'
