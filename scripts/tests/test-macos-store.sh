#!/usr/bin/env bash
# Offline tests for the main-only unsigned macOS dry run and automatic signed
# Developer ID release verification. Uses Bash fixtures and mocks only: no real
# build, download, network call, notarization, credential or signing identity.
set -euo pipefail

ROOT=$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)
WORKFLOW="$ROOT/.github/workflows/macos-store.yml"
DOC="$ROOT/docs/store/macos-ci.md"
MACOS_DIR="$ROOT/scripts/store/macos"
MONOSECRET="$MACOS_DIR/monosecret.toml"
INSTALL_OP="$MACOS_DIR/install-op.sh"
BUILD="$MACOS_DIR/build.sh"
SIGN="$MACOS_DIR/sign.sh"
VERIFY="$MACOS_DIR/verify.sh"
CHECK_TOOLS="$MACOS_DIR/check-tools.sh"
WORK=$(mktemp -d "${TMPDIR:-/tmp}/quant-macos-store-test.XXXXXX")
trap 'rm -rf "$WORK"' EXIT
MOCK_BIN="$WORK/bin"
mkdir -p "$MOCK_BIN" "$WORK/home" "$WORK/state" "$WORK/tmp" "$WORK/sdk" "$WORK/logs" "$WORK/ditto-state" "$WORK/artifacts"
ENV_OVERRIDES=()

fail() { printf 'FAIL: %s\n' "$*" >&2; exit 1; }
pass() { printf 'ok - %s\n' "$*"; }
assert_status() { [ "$STATUS" -eq "$1" ] || fail "$2 (status $STATUS, expected $1; output: $OUTPUT)"; }
assert_contains() { case "$1" in *"$2"*) ;; *) fail "$3 (missing '$2' in: $1)" ;; esac; }
assert_not_contains() { case "$1" in *"$2"*) fail "$3 (found '$2')" ;; esac; }
assert_file_contains() { grep -Fq -- "$2" "$1" || fail "$3 ($1 missing '$2')"; }
assert_file_not_contains() { if grep -Fq -- "$2" "$1"; then fail "$3 ($1 contains '$2')"; fi; }
line_of() {
	local file=$1 pattern=$2 line
	line=$(grep -nF -- "$pattern" "$file" 2>/dev/null | head -n 1 | cut -d: -f1)
	[ -n "$line" ] || fail "missing '$pattern' in $file"
	printf '%s\n' "$line"
}
assert_log_order() {
	local file=$1 first=$2 second=$3 label=${4:-} first_line second_line
	[ -n "$label" ] || label="$first must precede $second"
	first_line=$(line_of "$file" "$first")
	second_line=$(line_of "$file" "$second")
	[ "$first_line" -lt "$second_line" ] || fail "$label ($first:$first_line must precede $second:$second_line)"
}

# ---------------------------------------------------------------------------
# Static workflow, manifest, documentation and allowed-file checks.
# ---------------------------------------------------------------------------
workflow=$(cat "$WORKFLOW")
doc_text=$(cat "$DOC")
doc_flat=$(printf '%s' "$doc_text" | tr '\n' ' ' | tr -s ' ')
manifest_text=$(cat "$MONOSECRET")
install_op_text=$(cat "$INSTALL_OP")
extract_job_block() {
	awk -v job="$1" '
		$0 == "  " job ":" { found = 1; next }
		found && /^  [A-Za-z0-9_-]+:$/ { exit }
		found { print }
	' "$WORKFLOW"
}
unsigned_job=$(extract_job_block unsigned)
signed_job=$(extract_job_block signed)
[ -n "$unsigned_job" ] || fail "could not extract unsigned job"
[ -n "$signed_job" ] || fail "could not extract signed job"

for required in \
	'release:' 'types: [published]' 'workflow_dispatch:' \
	'build.json' 'workspace.package.version' \
	'runs-on: macos-26' 'environment: macos-store' 'contents: read' \
	'persist-credentials: false' 'cancel-in-progress: false' \
	'actions/checkout@11d5960a326750d5838078e36cf38b85af677262' \
	'XCODE_MIN_MAJOR' 'OP_VERSION' 'MONOSECRET_VERSION' \
	'scripts/store/macos/check-tools.sh --unsigned' 'scripts/store/macos/check-tools.sh --signed' \
	'scripts/store/macos/install-op.sh' '--bin-dir "$bin_dir"' 'GITHUB_PATH' \
	'quant-macos-op' 'Install pinned 1Password CLI 2.43.0' \
	'monosecret run' '--file scripts/store/macos/monosecret.toml' '--profile ci' '--scope build' \
	'scripts/store/macos/build.sh' '--mode prepare' '--mode unsigned' \
	'scripts/store/macos/sign.sh' 'bash scripts/tests/test-macos-store.sh' \
	'secrets.OP_SERVICE_ACCOUNT_TOKEN' 'if: always()' \
	'Resolve published stable release tag to immutable main SHA' \
	'refs/heads/main' 'git merge-base --is-ancestor' 'refs/tags/' \
	'git rev-parse --verify --quiet' \
	'github.event.release.tag_name' 'github.event.release.draft' \
	'github.event.release.prerelease' 'github.event.action' \
	'RELEASE_DRAFT' 'RELEASE_PRERELEASE' 'EVENT_ACTION' 'EVENT_SHA' \
	'not the exact release event commit' 'app.version at the resolved commit' \
	'reject_multiline' 'must be a single line' \
	'command -v op' 'op --version' \
	'cargo install --locked leptoskit_cli --version "=${LEPTOSKIT_VERSION}"' \
	'cargo install --locked monosecret --version "=${MONOSECRET_VERSION}" --bin monosecret' \
	'quant-macos-artifact' '--output "$RUNNER_TEMP/quant-macos-artifact"' \
	'Clean up signing, build, verification and staging material' \
	'no Actions artifact upload' 'verified ZIP is kept only on the runner' \
	'3DM9TGDHP3'; do
	assert_contains "$workflow" "$required" "workflow"
done
for forbidden in \
	'push:' 'pull_request:' 'macos-15' 'contents: write' \
	'actions/upload-artifact' 'upload-artifact' 'retention-days' 'if-no-files-found' \
	'name: quant-macos-arm64' 'Upload private macOS release candidate artifact' \
	'altool' 'appstoreconnect' 'APP_STORE_CONNECT' '--scope publish' 'set -x' \
	'inputs.signed' 'INPUT_SIGNED' 'inputs.release_tag' 'INPUT_RELEASE_TAG' \
	'run_number' 'RUN_NUMBER' '--build-number' \
	'type: boolean' 'gh release' 'notarytool' 'stapler' 'environment: ios-store'; do
	assert_not_contains "$workflow" "$forbidden" "workflow"
done
for forbidden in 'environment:' 'secrets.' 'monosecret' 'OP_SERVICE_ACCOUNT_TOKEN' \
	'--mode prepare' 'sign.sh' 'keychain' 'notarytool' 'Developer ID' '3DM9TGDHP3' \
	'DEVELOPER_ID' 'NOTARY' 'Quant-macos-arm64.zip'; do
	assert_not_contains "$unsigned_job" "$forbidden" "unsigned job credential/signing guard"
done
assert_contains "$unsigned_job" "github.event_name == 'workflow_dispatch'" "unsigned job event guard"
assert_contains "$signed_job" "github.event_name == 'release'" "signed job event guard"
assert_contains "$signed_job" 'environment: macos-store' "signed job protected environment"
assert_contains "$signed_job" 'secrets.OP_SERVICE_ACCOUNT_TOKEN' "signed job protected secret"
assert_not_contains "$signed_job" 'workflow_dispatch' "signed job does not allow manual dispatch"
op_check_line=$(printf '%s\n' "$signed_job" | grep -nF 'command -v op' | head -n 1 | cut -d: -f1)
install_op_line=$(printf '%s\n' "$signed_job" | grep -nF 'scripts/store/macos/install-op.sh' | head -n 1 | cut -d: -f1)
check_tools_line=$(printf '%s\n' "$signed_job" | grep -nF 'scripts/store/macos/check-tools.sh --signed' | head -n 1 | cut -d: -f1)
prepare_line=$(printf '%s\n' "$signed_job" | grep -nF -- '--mode prepare' | head -n 1 | cut -d: -f1)
monosecret_line=$(printf '%s\n' "$signed_job" | grep -nF 'monosecret run' | head -n 1 | cut -d: -f1)
secret_line=$(printf '%s\n' "$signed_job" | grep -nF 'secrets.OP_SERVICE_ACCOUNT_TOKEN' | head -n 1 | cut -d: -f1)
cleanup_line=$(printf '%s\n' "$signed_job" | grep -nF 'Clean up signing, build, verification and staging material' | head -n 1 | cut -d: -f1)
[ -n "$install_op_line" ] && [ -n "$check_tools_line" ] && [ -n "$op_check_line" ] && \
	[ -n "$prepare_line" ] && [ -n "$monosecret_line" ] && [ -n "$secret_line" ] && \
	[ -n "$cleanup_line" ] ||
	fail "signed job ordering markers are missing"
[ "$install_op_line" -lt "$check_tools_line" ] && [ "$check_tools_line" -lt "$secret_line" ] && \
	[ "$op_check_line" -lt "$secret_line" ] ||
	fail "signed job must install pinned 1Password CLI before check-tools and secret injection"
[ "$prepare_line" -lt "$monosecret_line" ] && [ "$prepare_line" -lt "$secret_line" ] &&
	[ "$monosecret_line" -lt "$cleanup_line" ] ||
	fail "signed job must build desktop and CLI before secrets and clean up last"
cleanup_block=$(printf '%s\n' "$signed_job" | awk '
	/name: Clean up signing, build, verification and staging material/ { found = 1 }
	found { print }
')
[ -n "$cleanup_block" ] || fail "signed cleanup step block is missing"
assert_contains "$cleanup_block" 'if: always()' "signed cleanup must be unconditional"
for cleanup_path in \
	'quant-macos-signing.*' 'quant-macos-op' 'quant-macos-artifact' \
	'quant-macos-build.*' '.leptoskit/macos'; do
	assert_contains "$cleanup_block" "$cleanup_path" "signed unconditional cleanup path"
done
[ "$(grep -c 'environment: macos-store' "$WORKFLOW")" -eq 1 ] || fail "expected one protected environment"
[ "$(grep -c 'persist-credentials: false' "$WORKFLOW")" -eq 3 ] || fail "expected three checkout credential guards"
[ "$(grep -c 'secrets.OP_SERVICE_ACCOUNT_TOKEN' "$WORKFLOW")" -eq 1 ] || fail "expected one protected secret reference"
[ "$(grep -c 'actions/checkout@11d5960a326750d5838078e36cf38b85af677262' "$WORKFLOW")" -eq 3 ] ||
	fail "expected three pinned checkout actions"
[ "$(grep -c 'actions/upload-artifact' "$WORKFLOW")" -eq 0 ] ||
	fail "workflow must not upload Actions artifacts on the public repository"
[ "$(grep -c 'if: always()' "$WORKFLOW")" -eq 2 ] ||
	fail "expected unconditional cleanup steps in unsigned and signed jobs"
[ "$(grep -c 'command -v op' "$WORKFLOW")" -ge 1 ] || fail "expected 1Password CLI availability check"
for script in build.sh check-tools.sh install-op.sh sign.sh verify.sh; do
	[ -x "$MACOS_DIR/$script" ] || fail "$script must be executable"
done
if find "$MACOS_DIR" -type f \( -name '*.py' -o -name '*.js' -o -name '*.ts' -o -name '*.rb' -o -name '*.go' -o -name '*.pl' \) | grep -q .; then
	fail "no other language runtime files are allowed under scripts/store/macos"
fi

for required in \
	'OP_VERSION=2.43.0' \
	'OP_SHA256_ARM64=daa3d58fd20852a40607c1f0f7b4e1cc982c266e0894568d7ac3fdc8e70b9a3e' \
	'OP_SHA256_AMD64=6ca833956fc1a7f87e957f94285557205f97e0cd741bc0bd8e3cc9e60f24ea7e' \
	'https://cache.agilebits.com/dist/1P/op2/pkg/v${OP_VERSION}/op_darwin_${asset_arch}_v${OP_VERSION}.zip' \
	'verify_sha256' 'unzip -Z1' 'op | op.sig' 'unzip -qq "$archive" op op.sig' \
	'"$staged_version" = "$OP_VERSION"' '"$installed_version" = "$OP_VERSION"'; do
	assert_contains "$install_op_text" "$required" "install-op.sh"
done
verify_sha_line=$(printf '%s\n' "$install_op_text" | grep -nF 'verify_sha256 "1Password CLI' | head -n 1 | cut -d: -f1)
unzip_list_line=$(printf '%s\n' "$install_op_text" | grep -nF 'unzip -Z1' | head -n 1 | cut -d: -f1)
unzip_extract_line=$(printf '%s\n' "$install_op_text" | grep -nF 'unzip -qq "$archive" op op.sig' | head -n 1 | cut -d: -f1)
[ -n "$verify_sha_line" ] && [ -n "$unzip_list_line" ] && [ -n "$unzip_extract_line" ] &&
	[ "$verify_sha_line" -lt "$unzip_list_line" ] && [ "$verify_sha_line" -lt "$unzip_extract_line" ] ||
	fail "install-op.sh must verify SHA-256 before listing or extracting the archive"
for forbidden in 'sh -c' 'eval ' '--insecure' 'curl |' '/bin/sh' 'http://'; do
	assert_not_contains "$install_op_text" "$forbidden" "install-op.sh safety"
done

for required in \
	'[project]' 'name = "quant-macos-store"' 'require_reason = true' 'agent_access = "run_only"' \
	'quant = "onepassword+token://quant"' '[profiles.ci.defaults]' 'inherit = false' \
	'required = true' 'vault = "quant"' 'item = "macos-store"' \
	'DEVELOPER_ID_APPLICATION_P12_BASE64' 'DEVELOPER_ID_APPLICATION_P12_PASSWORD' \
	'DEVELOPER_ID_PROVISIONING_PROFILE_BASE64' 'NOTARY_APPLE_ID' 'NOTARY_APP_SPECIFIC_PASSWORD' \
	'[profiles.ci.OP_SERVICE_ACCOUNT_TOKEN]' 'required = false' 'providers = ["env"]' \
	'ephemeral = true' '[scopes.build]'; do
	assert_contains "$manifest_text" "$required" "monosecret manifest"
done
for forbidden in 'extends' 'APP_STORE_CONNECT' '[scopes.publish]' 'default = ' '-----BEGIN'; do
	assert_not_contains "$manifest_text" "$forbidden" "monosecret manifest"
done
build_scope=$(awk '
	/^\[scopes\.build\]$/ { in_build = 1; print; next }
	in_build && /^\[/ { exit }
	in_build { print }
' "$MONOSECRET")
[ -n "$build_scope" ] || fail "monosecret build scope is missing"
for secret in \
	DEVELOPER_ID_APPLICATION_P12_BASE64 \
	DEVELOPER_ID_APPLICATION_P12_PASSWORD \
	DEVELOPER_ID_PROVISIONING_PROFILE_BASE64 \
	NOTARY_APPLE_ID \
	NOTARY_APP_SPECIFIC_PASSWORD; do
	assert_contains "$build_scope" "\"$secret\"" "monosecret build scope"
done
assert_not_contains "$build_scope" 'OP_SERVICE_ACCOUNT_TOKEN' "monosecret build scope excludes env-only token"

# Optional real MonoSecret 0.5.4 checks: manifest parsing and scoped env probe.
# Nothing here requires real signing secrets; when MonoSecret is absent (as on
# the unsigned job), the static fixture checks above are the complete coverage.
monosecret_version=""
if command -v monosecret >/dev/null 2>&1; then
	monosecret_version=$(monosecret --version 2>/dev/null || true)
fi
if [ "$monosecret_version" = "monosecret 0.5.4" ]; then
	manifest_output=$(env -i PATH="$PATH" HOME="$WORK/home" TMPDIR="$WORK/tmp" \
		monosecret manifest --file "$MONOSECRET" 2>/dev/null)
	assert_contains "$manifest_output" '"quant-macos-store"' "monosecret manifest parse"
	assert_contains "$manifest_output" '"build"' "monosecret build scope parse"
	assert_contains "$manifest_output" '"OP_SERVICE_ACCOUNT_TOKEN"' "monosecret optional env-only token declaration"
	assert_not_contains "$manifest_output" 'BEGIN PRIVATE KEY' "monosecret manifest value-free"
	manifest_scopes=$(printf '%s\n' "$manifest_output" | sed -n '/"scopes":/,$p')
	for secret in \
		DEVELOPER_ID_APPLICATION_P12_BASE64 \
		DEVELOPER_ID_APPLICATION_P12_PASSWORD \
		DEVELOPER_ID_PROVISIONING_PROFILE_BASE64 \
		NOTARY_APPLE_ID \
		NOTARY_APP_SPECIFIC_PASSWORD; do
		assert_contains "$manifest_scopes" "\"$secret\"" "monosecret manifest build scope"
	done
	assert_not_contains "$manifest_scopes" 'OP_SERVICE_ACCOUNT_TOKEN' "monosecret manifest build scope excludes service account token"
	env_fixture="$WORK/monosecret-env-fixture.toml"
	cat >"$env_fixture" <<'TOML'
[project]
name = "quant-macos-store-env-probe"
revision = "1.0"
require_reason = true
agent_access = "run_only"

[profiles.ci.defaults]
inherit = false
required = true
providers = ["env"]

[profiles.ci.OP_SERVICE_ACCOUNT_TOKEN]
description = "Dummy env-only service account token for offline scope test"
required = false
providers = ["env"]
ephemeral = true

[profiles.ci.DEVELOPER_ID_APPLICATION_P12_BASE64]
description = "Dummy build certificate"
providers = ["env"]

[profiles.ci.DEVELOPER_ID_APPLICATION_P12_PASSWORD]
description = "Dummy build certificate password"
providers = ["env"]

[profiles.ci.DEVELOPER_ID_PROVISIONING_PROFILE_BASE64]
description = "Dummy build profile"
providers = ["env"]

[profiles.ci.NOTARY_APPLE_ID]
description = "Dummy notary Apple ID"
providers = ["env"]

[profiles.ci.NOTARY_APP_SPECIFIC_PASSWORD]
description = "Dummy notary password"
providers = ["env"]

[scopes.build]
description = "Dummy build scope"
secrets = [
  "DEVELOPER_ID_APPLICATION_P12_BASE64",
  "DEVELOPER_ID_APPLICATION_P12_PASSWORD",
  "DEVELOPER_ID_PROVISIONING_PROFILE_BASE64",
  "NOTARY_APPLE_ID",
  "NOTARY_APP_SPECIFIC_PASSWORD",
]
TOML
		probe_token='OP-ENV-PROBE-TOKEN-CANARY'
		probe_p12='P12-ENV-PROBE-CANARY'
		probe_password='PASSWORD-ENV-PROBE-CANARY'
		probe_profile='PROFILE-ENV-PROBE-CANARY'
		probe_apple='APPLE-ENV-PROBE-CANARY'
		probe_notary='NOTARY-ENV-PROBE-CANARY'
		probe_output=$(env -i PATH="$PATH" HOME="$WORK/home" TMPDIR="$WORK/tmp" \
			OP_SERVICE_ACCOUNT_TOKEN="$probe_token" \
			DEVELOPER_ID_APPLICATION_P12_BASE64="$probe_p12" \
			DEVELOPER_ID_APPLICATION_P12_PASSWORD="$probe_password" \
			DEVELOPER_ID_PROVISIONING_PROFILE_BASE64="$probe_profile" \
			NOTARY_APPLE_ID="$probe_apple" \
			NOTARY_APP_SPECIFIC_PASSWORD="$probe_notary" \
			monosecret run --file "$env_fixture" --profile ci --scope build \
			--reason "offline MonoSecret scoped run probe" -- \
			bash -c '
				for name in OP_SERVICE_ACCOUNT_TOKEN \
					DEVELOPER_ID_APPLICATION_P12_BASE64 \
					DEVELOPER_ID_APPLICATION_P12_PASSWORD \
					DEVELOPER_ID_PROVISIONING_PROFILE_BASE64 \
					NOTARY_APPLE_ID NOTARY_APP_SPECIFIC_PASSWORD; do
					eval "value=\${$name-}"
					if [ -n "$value" ]; then
						printf "%s=present\n" "$name"
					else
						printf "%s=absent\n" "$name"
					fi
				done
			' 2>/dev/null)
		assert_contains "$probe_output" 'OP_SERVICE_ACCOUNT_TOKEN=absent' \
			"actual MonoSecret scoped run scrubs the env-only token"
		for secret in \
			DEVELOPER_ID_APPLICATION_P12_BASE64 \
			DEVELOPER_ID_APPLICATION_P12_PASSWORD \
			DEVELOPER_ID_PROVISIONING_PROFILE_BASE64 \
			NOTARY_APPLE_ID \
			NOTARY_APP_SPECIFIC_PASSWORD; do
			assert_contains "$probe_output" "$secret=present" \
				"actual MonoSecret scoped run injects $secret"
		done
		for canary in "$probe_token" "$probe_p12" "$probe_password" "$probe_profile" "$probe_apple" "$probe_notary"; do
			assert_not_contains "$probe_output" "$canary" \
				"actual MonoSecret scoped run does not print values"
		done
		pass "actual MonoSecret 0.5.4 env-only fixture verifies scoped run and token scrubbing"
fi

for required in \
	'release: types: [published]' 'workflow_dispatch' 'refs/heads/main' \
	'unsigned' 'credential-free' 'signed' 'release tag' 'vMAJOR.MINOR.PATCH' \
	'Trusted inline guard' 'immutable' 'main ancestry' 'app.version' \
	'workspace.package.version' 'build.json' 'checked-in counter' \
	'exact release event commit' 'draft == false' 'prerelease == false' \
	'newline' 'multiline' 'macos-store' '1Password CLI' 'command -v op' 'op --version' \
	'env-only' 'ephemeral' 'excluded from the `build` scope' \
	'OP_SERVICE_ACCOUNT_TOKEN' 'macos-26' 'Xcode 26' '16.4' \
	'plutil' 'codesign' 'security' 'monosecret.toml' 'cleanup' 'no public upload' \
	'private' 'actions/upload-artifact' 'scripts/tests/test-macos-store.sh' 'actionlint' \
	'install-op.sh' '2.43.0' 'op_darwin_arm64_v2.43.0.zip' 'op_darwin_amd64_v2.43.0.zip' \
	'daa3d58fd20852a40607c1f0f7b4e1cc982c266e0894568d7ac3fdc8e70b9a3e' \
	'6ca833956fc1a7f87e957f94285557205f97e0cd741bc0bd8e3cc9e60f24ea7e' \
	'checksum before any extraction' 'op.sig' 'token scrubbing' \
	'3DM9TGDHP3' 'Apple silicon' 'arm64' 'Quant-macos-arm64.zip' 'SHA256' \
	'package-macos.sh release' 'notarytool' 'stapler staple' 'stapler validate' \
	'spctl --assess --type execute --verbose=2' 'quant-macos-artifact' \
	'no Actions artifact upload' 'no `actions/upload-artifact` step' \
	'if: always()' 'unconditionally' 'needs no signing secrets' \
	'runs without MonoSecret' 'submission ID and final ZIP SHA-256' \
	'raw signing' \
	'DEVELOPER_ID_APPLICATION_P12_BASE64' 'DEVELOPER_ID_APPLICATION_P12_PASSWORD' \
	'DEVELOPER_ID_PROVISIONING_PROFILE_BASE64' 'NOTARY_APPLE_ID' 'NOTARY_APP_SPECIFIC_PASSWORD' \
	'scripts/store/macos/sign.sh' 'scripts/store/macos/build.sh' '--mode prepare' '--mode unsigned' \
	'--keychain-profile quant-notary' 'quant-notary' '3DM9TGDHP3'; do
	assert_contains "$doc_flat" "$required" "documentation"
done
for forbidden in 'signed=true' 'retention-days' 'if-no-files-found' 'quant-macos-arm64'; do
	assert_not_contains "$doc_text" "$forbidden" "documentation"
done
pass "workflow, manifest, docs and allowed files satisfy structural invariants"

# ---------------------------------------------------------------------------
# Local deterministic mocks. Every command boundary is a mock or a local tool.
# ---------------------------------------------------------------------------
cat >"$MOCK_BIN/uname" <<'MOCK'
#!/usr/bin/env bash
set -euo pipefail
if [ "${1:-}" = "-m" ]; then
	printf '%s\n' "${MOCK_UNAME_M:-arm64}"
	exit 0
fi
exec /usr/bin/uname "$@"
MOCK
cat >"$MOCK_BIN/xcodebuild" <<'MOCK'
#!/usr/bin/env bash
set -euo pipefail
[ "${MOCK_XCODE_FAIL:-0}" = 1 ] && exit 1
printf 'Xcode %s\nBuild version 17A000\n' "${MOCK_XCODE_VERSION:-26.0}"
MOCK
cat >"$MOCK_BIN/rustup" <<'MOCK'
#!/usr/bin/env bash
set -euo pipefail
case "${1:-}" in
show) printf 'nightly-2026-10-21-aarch64-apple-darwin\n' ;;
target)
	[ "${2:-}" = list ] && [ "${3:-}" = --installed ] || exit 1
	if [ "${MOCK_NO_DARWIN_TARGET:-0}" = 1 ]; then
		printf 'aarch64-apple-ios\n'
	else
		printf 'aarch64-apple-darwin\naarch64-apple-ios\n'
	fi
	;;
*) exit 1 ;;
esac
MOCK
cat >"$MOCK_BIN/op" <<'MOCK'
#!/usr/bin/env bash
set -euo pipefail
[ "${1:-}" = "--version" ] || exit 1
[ "${MOCK_OP_FAIL:-0}" = 1 ] && exit 1
printf '%s\n' "${MOCK_OP_VERSION:-2.43.0}"
MOCK
cat >"$MOCK_BIN/monosecret" <<'MOCK'
#!/usr/bin/env bash
set -euo pipefail
[ "${1:-}" = "--version" ] || exit 1
[ "${MOCK_MONOSECRET_FAIL:-0}" = 1 ] && exit 1
printf 'monosecret %s\n' "${MOCK_MONOSECRET_VERSION:-0.5.4}"
MOCK
cat >"$MOCK_BIN/file" <<'MOCK'
#!/usr/bin/env bash
set -euo pipefail
[ "${1:-}" = "-b" ] || exit 1
target=${2:-}
case "$target" in
*/app.wasm) printf 'WebAssembly (wasm) binary module version 0x1\n' ;;
*) printf 'data\n' ;;
esac
MOCK
cat >"$MOCK_BIN/lipo" <<'MOCK'
#!/usr/bin/env bash
set -euo pipefail
[ "${1:-}" = "-archs" ] || exit 1
printf '%s\n' "${MOCK_LIPO_ARCHS:-arm64}"
MOCK
cat >"$MOCK_BIN/plutil" <<'MOCK'
#!/usr/bin/env bash
set -euo pipefail
if [ "${1:-}" = "-extract" ]; then
	key=${2:-}
	if [ "${key#Entitlements.}" != "$key" ]; then
		key=${key#Entitlements.}
	fi
	key=${key//\\./.}
	file=""
	for arg in "$@"; do
		[ -f "$arg" ] && file=$arg
	done
	[ -n "$key" ] && [ -n "$file" ] || exit 1
	if grep -Eq '^[[:space:]]*\{' "$file"; then
		value=$(sed -nE 's/.*"'"$key"'"[[:space:]]*:[[:space:]]*"([^"]*)".*/\1/p' "$file" | head -n 1)
		[ -n "$value" ] || exit 1
		printf '%s\n' "$value"
		exit 0
	fi
	value=$(tr '\n' ' ' <"$file" | sed 's/></>\n</g' | awk -v key="$key" '
		$0 == "<key>" key "</key>" { looking = 1; next }
		looking {
			line = $0
			if (line ~ /^<string>/) {
				sub(/^<string>/, "", line)
				sub(/<\/string>.*$/, "", line)
				print line
				exit
			}
			if (line ~ /^<integer>/) {
				sub(/^<integer>/, "", line)
				sub(/<\/integer>.*$/, "", line)
				print line
				exit
			}
			if (line == "<true/>") { print "true"; exit }
			if (line == "<false/>") { print "false"; exit }
		}
	')
	[ -n "$value" ] || exit 1
	printf '%s\n' "$value"
	exit 0
fi
if [ "${1:-}" = "-convert" ]; then
	out=""
	file=""
	prev=""
	for arg in "$@"; do
		if [ "$prev" = "-o" ]; then
			out=$arg
		elif [ "$arg" != "-o" ] && [ -f "$arg" ]; then
			file=$arg
		fi
		prev=$arg
	done
	[ -n "$file" ] || exit 1
	if [ -n "$out" ] && [ "$out" != "-" ]; then
		cp "$file" "$out"
	else
		cat "$file"
	fi
	exit 0
fi
exit 1
MOCK
cat >"$MOCK_BIN/cargo" <<'MOCK'
#!/usr/bin/env bash
set -euo pipefail
if [ "${1:-}" = "--version" ]; then
	printf 'cargo 1.0.0\n'
	exit 0
fi
for name in OP_SERVICE_ACCOUNT_TOKEN DEVELOPER_ID_APPLICATION_P12_BASE64 \
	DEVELOPER_ID_APPLICATION_P12_PASSWORD DEVELOPER_ID_PROVISIONING_PROFILE_BASE64 \
	NOTARY_APPLE_ID NOTARY_APP_SPECIFIC_PASSWORD; do
	eval "leaked=\${$name:-}"
	if [ -n "$leaked" ]; then
		[ -n "${MOCK_SECRET_LEAK_FILE:-}" ] && printf 'cargo %s\n' "$name" >>"$MOCK_SECRET_LEAK_FILE"
		exit 41
	fi
done
if [ -n "${MOCK_CARGO_LOG:-}" ]; then
	{
		printf 'args=%s\n' "$*"
		printf 'OP_SERVICE_ACCOUNT_TOKEN=%s\n' "${OP_SERVICE_ACCOUNT_TOKEN:+present}"
	} >"$MOCK_CARGO_LOG"
fi
[ "${MOCK_CARGO_FAIL:-0}" = 1 ] && {
	printf 'RAW-CARGO-OUTPUT-CANARY\n' >&2
	exit 1
}
case " $* " in
*" build --locked --release -p quant_cli --bin quant "*) ;;
*)
	printf 'unexpected mock cargo invocation: %s\n' "$*" >&2
	exit 1
	;;
esac
mkdir -p target/release
version=$(awk -F '"' '/^\[app\]$/{s=1;next} /^\[/{s=0} s && $0 ~ /^[[:space:]]*version[[:space:]]*=/ {print $2; exit}' leptoskit.toml)
cat >target/release/quant <<EOF
#!/usr/bin/env bash
if [ "\${1:-}" = "--version" ]; then
	printf 'quant %s\\n' "$version"
	exit 0
fi
exit 1
EOF
chmod 0755 target/release/quant
MOCK
cat >"$MOCK_BIN/leptoskit" <<'MOCK'
#!/usr/bin/env bash
set -euo pipefail
if [ "${1:-}" = "--version" ]; then
	printf 'leptoskit %s\n' "${MOCK_LEPTOSKIT_VERSION:-0.5.1}"
	exit 0
fi
for name in OP_SERVICE_ACCOUNT_TOKEN DEVELOPER_ID_APPLICATION_P12_BASE64 \
	DEVELOPER_ID_APPLICATION_P12_PASSWORD DEVELOPER_ID_PROVISIONING_PROFILE_BASE64 \
	NOTARY_APPLE_ID NOTARY_APP_SPECIFIC_PASSWORD; do
	eval "leaked=\${$name:-}"
	if [ -n "$leaked" ]; then
		[ -n "${MOCK_SECRET_LEAK_FILE:-}" ] && printf 'leptoskit %s\n' "$name" >>"$MOCK_SECRET_LEAK_FILE"
		exit 41
	fi
done
if [ -n "${MOCK_LEPTOSKIT_LOG:-}" ]; then
	mock_cwd=$(pwd)
	path_has_platform_hook=no
	case ":$PATH:" in
	*":$mock_cwd/platforms/macos:"*) path_has_platform_hook=yes ;;
	esac
	{
		printf 'args=%s\n' "$*"
		printf 'SDKROOT=%s\n' "${SDKROOT:-}"
		printf 'PATH_HAS_PLATFORM_HOOK=%s\n' "$path_has_platform_hook"
	} >"$MOCK_LEPTOSKIT_LOG"
fi
[ "${MOCK_LEPTOSKIT_FAIL:-0}" = 1 ] && {
	printf 'RAW-LEPTOSKIT-OUTPUT-CANARY\n' >&2
	exit 1
}
case " $* " in
*" --app-target desktop build --release "*) ;;
*)
	printf 'unexpected mock leptoskit invocation: %s\n' "$*" >&2
	exit 1
	;;
esac
version=$(awk -F '"' '/^\[app\]$/{s=1;next} /^\[/{s=0} s && $0 ~ /^[[:space:]]*version[[:space:]]*=/ {print $2; exit}' leptoskit.toml)
build=$(awk '
	BEGIN { found = 0; bad = 0 }
	{
		line = $0
		sub(/\r$/, "", line)
		if (line ~ /^[[:space:]]*$/) next
		if (found || line !~ /^[[:space:]]*\{[[:space:]]*"build"[[:space:]]*:[[:space:]]*[1-9][0-9]*[[:space:]]*\}[[:space:]]*$/) { bad = 1; exit }
		sub(/^.*"build"[[:space:]]*:[[:space:]]*/, "", line)
		sub(/[[:space:]]*\}[[:space:]]*$/, "", line)
		build = line
		found = 1
	}
	END { if (bad || !found) exit 1; print build }
' build.json)
app=.leptoskit/macos/App.app
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
cat >"$app/Contents/Info.plist" <<EOF
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict><key>CFBundleIdentifier</key><string>dev.leptoskit.quant</string><key>CFBundleName</key><string>whelmo</string><key>CFBundleDisplayName</key><string>whelmo</string><key>CFBundleExecutable</key><string>App</string><key>CFBundlePackageType</key><string>APPL</string><key>CFBundleShortVersionString</key><string>${version}</string><key>CFBundleVersion</key><string>${build}</string><key>LSUIElement</key><true/><key>NSPrincipalClass</key><string>NSApplication</string><key>LSMinimumSystemVersion</key><string>14.0</string></dict></plist>
EOF
cat >"$app/Contents/MacOS/App" <<'EOF'
#!/usr/bin/env bash
printf 'mock app\n'
EOF
chmod 0755 "$app/Contents/MacOS/App"
printf 'mock wasm guest\n' >"$app/Contents/Resources/app.wasm"
printf 'mock icon\n' >"$app/Contents/Resources/AppIcon.icns"
MOCK
cat >"$MOCK_BIN/security" <<'MOCK'
#!/usr/bin/env bash
set -euo pipefail
for name in OP_SERVICE_ACCOUNT_TOKEN DEVELOPER_ID_APPLICATION_P12_BASE64 \
	DEVELOPER_ID_APPLICATION_P12_PASSWORD DEVELOPER_ID_PROVISIONING_PROFILE_BASE64 \
	NOTARY_APPLE_ID NOTARY_APP_SPECIFIC_PASSWORD; do
	eval "leaked=\${$name:-}"
	if [ -n "$leaked" ]; then
		[ -n "${MOCK_SECRET_LEAK_FILE:-}" ] && printf 'security %s\n' "$name" >>"$MOCK_SECRET_LEAK_FILE"
		exit 41
	fi
done
state=${MOCK_SECURITY_STATE:?}
[ -n "${MOCK_SECURITY_LOG:-}" ] && printf '%s\n' "${1:-}" >>"$MOCK_SECURITY_LOG"
last_arg() { for last in "$@"; do :; done; }
case "${1:-}" in
create-keychain) last_arg "$@"; mkdir -p "$(dirname "$last")"; printf 'mock-keychain\n' >"$last" ;;
set-keychain-settings | unlock-keychain) last_arg "$@"; [ -e "$last" ] ;;
import)
	path=${2:-}
	keychain=""
	password=""
	prev=""
	for arg in "$@"; do
		case "$prev" in
		-k) keychain=$arg ;;
		-P) password=$arg ;;
		esac
		prev=$arg
	done
	[ -n "$path" ] && [ -f "$path" ] || exit 1
	[ -n "$keychain" ] && [ -e "$keychain" ] || exit 1
	[ -z "${MOCK_EXPECTED_P12_PASSWORD:-}" ] || [ "$password" = "$MOCK_EXPECTED_P12_PASSWORD" ] || exit 1
	[ "${MOCK_IMPORT_FAIL:-0}" = 1 ] && {
		printf 'RAW-SECURITY-IMPORT-CANARY Developer ID Application: SECRET-IDENTIFIER (3DM9TGDHP3)\n' >&2
		exit 1
	}
	;;
set-key-partition-list) ;;
find-identity)
	if [ "${MOCK_NO_IDENTITY:-0}" = 1 ]; then
		printf '0 valid identities found\n'
		exit 0
	fi
	if [ "${MOCK_APPLE_DEV_IDENTITY:-0}" = 1 ]; then
		printf '  1) 0123456789ABCDEF0123456789ABCDEF01234567 "Apple Development: Quant Test (3DM9TGDHP3)"\n'
		exit 0
	fi
	team=3DM9TGDHP3
	[ "${MOCK_WRONG_TEAM_IDENTITY:-0}" = 1 ] && team=ZZZZZ99999
	printf '  1) 0123456789ABCDEF0123456789ABCDEF01234567 "Developer ID Application: Quant Test (%s)"\n' "$team"
	if [ "${MOCK_MULTIPLE_IDENTITIES:-0}" = 1 ]; then
		printf '  2) FEDCBA9876543210FEDCBA9876543210FEDCBA98 "Developer ID Application: Other (%s)"\n' "$team"
	fi
	;;
list-keychains)
	action=""
	prev=""
	for arg in "$@"; do
		[ "$prev" = "-s" ] && action=set
		prev=$arg
	done
	if [ "$action" = set ]; then
		: >"$state/keychains"
		seen=0
		for arg in "$@"; do
			[ "$seen" = 1 ] && printf '%s\n' "$arg" >>"$state/keychains"
			[ "$arg" = "-s" ] && seen=1
		done
	else
		if [ -f "$state/keychains" ]; then
			while IFS= read -r line; do [ -n "$line" ] && printf '"%s"\n' "$line"; done <"$state/keychains"
		fi
	fi
	;;
default-keychain)
	action=""
	prev=""
	path=""
	for arg in "$@"; do
		[ "$prev" = "-s" ] && { action=set; path=$arg; }
		prev=$arg
	done
	if [ "$action" = set ]; then
		printf '%s\n' "$path" >"$state/default-keychain"
	else
		printf '"%s"\n' "$(cat "$state/default-keychain" 2>/dev/null || true)"
	fi
	;;
delete-keychain)
	last_arg "$@"
	[ "${MOCK_DELETE_KEYCHAIN_FAIL:-0}" = 1 ] && {
		printf 'RAW-SECURITY-DELETE-CANARY\n' >&2
		exit 1
	}
	[ -e "$last" ] && rm -f "$last"
	;;
cms)
	[ "${MOCK_CMS_FAIL:-0}" = 1 ] && {
		printf 'RAW-SECURITY-CMS-CANARY Developer ID Application: SECRET-IDENTIFIER (3DM9TGDHP3)\n' >&2
		exit 1
	}
	out=""
	prev=""
	for arg in "$@"; do
		[ "$prev" = "-o" ] && out=$arg
		prev=$arg
	done
	[ -n "$out" ] || exit 1
	cat >"$out" <<'EOF'
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict><key>ProvisionsAllDevices</key><true/><key>Entitlements</key><dict><key>com.apple.application-identifier</key><string>3DM9TGDHP3.dev.leptoskit.quant</string><key>com.apple.developer.team-identifier</key><string>3DM9TGDHP3</string></dict></dict></plist>
EOF
	;;
*) exit 1 ;;
esac
exit 0
MOCK
cat >"$MOCK_BIN/codesign" <<'MOCK'
#!/usr/bin/env bash
set -euo pipefail
for name in OP_SERVICE_ACCOUNT_TOKEN DEVELOPER_ID_APPLICATION_P12_BASE64 \
	DEVELOPER_ID_APPLICATION_P12_PASSWORD DEVELOPER_ID_PROVISIONING_PROFILE_BASE64 \
	NOTARY_APPLE_ID NOTARY_APP_SPECIFIC_PASSWORD; do
	eval "leaked=\${$name:-}"
	if [ -n "$leaked" ]; then
		[ -n "${MOCK_SECRET_LEAK_FILE:-}" ] && printf 'codesign %s\n' "$name" >>"$MOCK_SECRET_LEAK_FILE"
		exit 41
	fi
done
[ -n "${MOCK_CODESIGN_LOG:-}" ] && printf '%s\n' "$*" >>"$MOCK_CODESIGN_LOG"
action=""
case "${1:-}" in
--force) action=sign ;;
--verify) action=verify ;;
--display | -d | -dv) action=display ;;
*) exit 1 ;;
esac
if [ "$action" = verify ]; then
	[ "${MOCK_CODESIGN_VERIFY_FAIL:-0}" = 1 ] && {
		printf 'RAW-CODESIGN-VERIFY-CANARY Developer ID Application: SECRET-IDENTIFIER (3DM9TGDHP3)\n' >&2
		exit 1
	}
	for target in "$@"; do :; done
	if [ -d "$target" ]; then
		[ -f "$target/Contents/.mock-signature" ] || [ -f "$target/Contents/.mock-adhoc" ] || exit 1
	else
		[ -f "$(dirname "$target")/.quant-signature" ] || [ -f "$(dirname "$target")/.quant-adhoc" ] || exit 1
	fi
	exit 0
fi
if [ "$action" = display ]; then
	has_ent=0
	for target in "$@"; do :; done
	for arg in "$@"; do
		[ "$arg" = "--entitlements" ] && has_ent=1
	done
	if [ "$has_ent" = 1 ]; then
		if [ -d "$target" ]; then
			cat "$target/Contents/.mock-entitlements" 2>/dev/null || exit 1
		else
			cat "$(dirname "$target")/.quant-entitlements" 2>/dev/null || exit 1
		fi
		exit 0
	fi
	if [ -d "$target" ]; then
		if [ -f "$target/Contents/.mock-adhoc" ]; then
			printf 'Signature=adhoc\n'
			exit 0
		fi
		[ -f "$target/Contents/.mock-signature" ] || exit 1
		cat "$target/Contents/.mock-signature"
	else
		if [ -f "$(dirname "$target")/.quant-adhoc" ]; then
			printf 'Signature=adhoc\n'
			exit 0
		fi
		[ -f "$(dirname "$target")/.quant-signature" ] || exit 1
		cat "$(dirname "$target")/.quant-signature"
	fi
	exit 0
fi
[ "${MOCK_CODESIGN_SIGN_FAIL:-0}" = 1 ] && {
	printf 'RAW-CODESIGN-SIGN-CANARY Developer ID Application: SECRET-IDENTIFIER (3DM9TGDHP3)\n' >&2
	exit 1
}
sign_id=""
entitlements=""
identifier=""
options=""
timestamp=0
target=""
while [ "$#" -gt 0 ]; do
	case "$1" in
	--force) shift ;;
	--sign) sign_id=${2:-}; shift 2 ;;
	--entitlements) entitlements=${2:-}; shift 2 ;;
	--identifier) identifier=${2:-}; shift 2 ;;
	--options) options=${2:-}; shift 2 ;;
	--timestamp) timestamp=1; shift ;;
	--keychain) shift 2 ;;
	-*) shift ;;
	*) target=$1; shift ;;
	esac
done
[ -n "$sign_id" ] && [ -n "$target" ] || exit 1
if [ "$sign_id" = "-" ]; then
	if [ -d "$target" ]; then
		mkdir -p "$target/Contents"
		printf 'adhoc\n' >"$target/Contents/.mock-adhoc"
	else
		printf 'adhoc\n' >"$(dirname "$target")/.quant-adhoc"
	fi
	exit 0
fi
[ "$options" = runtime ] && [ "$timestamp" = 1 ] || exit 1
if [ -d "$target" ]; then
	marker="$target/Contents/.mock-signature"
	ent_marker="$target/Contents/.mock-entitlements"
	id=${identifier:-dev.leptoskit.quant}
else
	marker="$(dirname "$target")/.quant-signature"
	ent_marker="$(dirname "$target")/.quant-entitlements"
	id=${identifier:-dev.leptoskit.quant.daemon}
fi
[ -n "$entitlements" ] && [ -f "$entitlements" ] || exit 1
cp "$entitlements" "$ent_marker"
cat >"$marker" <<EOF
Identifier=$id
TeamIdentifier=3DM9TGDHP3
CodeDirectory v=20500 size=100 flags=0x10000(runtime) hashes=0+0 location=embedded
Timestamp=2026-12-16 00:00:00 +0000
Authority=Developer ID Application: Quant Test (3DM9TGDHP3)
Authority=Developer ID Certification Authority
Authority=Apple Root CA
EOF
MOCK
cat >"$MOCK_BIN/spctl" <<'MOCK'
#!/usr/bin/env bash
set -euo pipefail
for name in OP_SERVICE_ACCOUNT_TOKEN DEVELOPER_ID_APPLICATION_P12_BASE64 \
	DEVELOPER_ID_APPLICATION_P12_PASSWORD DEVELOPER_ID_PROVISIONING_PROFILE_BASE64 \
	NOTARY_APPLE_ID NOTARY_APP_SPECIFIC_PASSWORD; do
	eval "leaked=\${$name:-}"
	if [ -n "$leaked" ]; then
		[ -n "${MOCK_SECRET_LEAK_FILE:-}" ] && printf 'spctl %s\n' "$name" >>"$MOCK_SECRET_LEAK_FILE"
		exit 41
	fi
done
[ "${1:-}" = --assess ] || exit 1
for last in "$@"; do :; done
[ -f "$last/Contents/.mock-stapled" ] || exit 1
[ -n "${MOCK_SPCTL_LOG:-}" ] && printf 'assess %s\n' "$last" >>"$MOCK_SPCTL_LOG"
[ "${MOCK_SPCTL_FAIL:-0}" = 1 ] && {
	printf 'RAW-SPCTL-CANARY %s: rejected Developer ID Application: SECRET-IDENTIFIER (3DM9TGDHP3)\n' "$last" >&2
	exit 1
}
printf '%s: accepted\n' "$last"
MOCK
cat >"$MOCK_BIN/xcrun" <<'MOCK'
#!/usr/bin/env bash
set -euo pipefail
for name in OP_SERVICE_ACCOUNT_TOKEN DEVELOPER_ID_APPLICATION_P12_BASE64 \
	DEVELOPER_ID_APPLICATION_P12_PASSWORD DEVELOPER_ID_PROVISIONING_PROFILE_BASE64 \
	NOTARY_APPLE_ID NOTARY_APP_SPECIFIC_PASSWORD; do
	eval "leaked=\${$name:-}"
	if [ -n "$leaked" ]; then
		[ -n "${MOCK_SECRET_LEAK_FILE:-}" ] && printf 'xcrun %s\n' "$name" >>"$MOCK_SECRET_LEAK_FILE"
		exit 41
	fi
done
logline() {
	[ -n "${MOCK_XCRUN_LOG:-}" ] && printf '%s\n' "$*" >>"$MOCK_XCRUN_LOG"
	return 0
}
case "${1:-}" in
segedit)
	out=""
	for arg in "$@"; do out=$arg; done
	[ -n "$out" ] || exit 1
	cat >"$out" <<EOF
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict><key>CFBundleIdentifier</key><string>dev.leptoskit.quant.daemon</string><key>CFBundleExecutable</key><string>quant</string><key>CFBundleName</key><string>whelmo</string><key>CFBundleShortVersionString</key><string>${MOCK_DAEMON_VERSION:-0.1.0}</string><key>CFBundleVersion</key><string>${MOCK_DAEMON_VERSION:-0.1.0}</string><key>NSMicrophoneUsageDescription</key><string>whelmo records audio you choose to capture.</string><key>NSSpeechRecognitionUsageDescription</key><string>whelmo transcribes recordings you choose.</string></dict></plist>
EOF
	logline "segedit"
	;;
--sdk)
	case " $* " in
	*" --show-sdk-path "*) printf '%s\n' "${MOCK_SDK_PATH:?MOCK_SDK_PATH required}" ;;
	*" --show-sdk-version "*) printf '26.0\n' ;;
	*) exit 1 ;;
	esac
	;;
stapler)
	action=${2:-}
	target=${3:-}
	case "$action" in
	staple)
		[ "${MOCK_STAPLE_FAIL:-0}" = 1 ] && {
			printf 'RAW-STAPLER-STAPLE-CANARY Developer ID Application: SECRET-IDENTIFIER (3DM9TGDHP3)\n' >&2
			exit 1
		}
		[ -d "$target" ] || exit 1
		printf 'mock stapled ticket\n' >"$target/Contents/.mock-stapled"
		logline "stapler staple $target"
		;;
	validate)
		[ "${MOCK_STAPLER_VALIDATE_FAIL:-0}" = 1 ] && {
			printf 'RAW-STAPLER-VALIDATE-CANARY Developer ID Application: SECRET-IDENTIFIER (3DM9TGDHP3)\n' >&2
			exit 1
		}
		[ -f "$target/Contents/.mock-stapled" ] || exit 1
		logline "stapler validate $target"
		;;
	*) exit 1 ;;
	esac
	;;
notarytool)
	shift
	sub=${1:-}
	shift || true
	case "$sub" in
	store-credentials)
		profile=${1:-}
		shift || true
		apple_id=""
		team=""
		password=""
		keychain=""
		while [ "$#" -gt 0 ]; do
			case "$1" in
			--apple-id) apple_id=${2:-}; shift 2 ;;
			--team-id) team=${2:-}; shift 2 ;;
			--password) password=${2:-}; shift 2 ;;
			--keychain) keychain=${2:-}; shift 2 ;;
			--validate | --no-validate) shift ;;
			*) exit 2 ;;
			esac
		done
		[ "${MOCK_NOTARY_STORE_FAIL:-0}" = 1 ] && {
			printf 'RAW-NOTARY-STORE-CANARY apple-id=%s\n' "$apple_id" >&2
			exit 1
		}
		[ -n "$profile" ] && [ -n "$apple_id" ] && [ -n "$password" ] && [ -n "$keychain" ] || exit 1
		[ "$team" = 3DM9TGDHP3 ] || exit 1
		[ -z "${MOCK_EXPECTED_NOTARY_APPLE_ID:-}" ] || [ "$apple_id" = "$MOCK_EXPECTED_NOTARY_APPLE_ID" ] || exit 1
		[ -z "${MOCK_EXPECTED_NOTARY_PASSWORD:-}" ] || [ "$password" = "$MOCK_EXPECTED_NOTARY_PASSWORD" ] || exit 1
		[ -e "$keychain" ] || exit 1
		printf '%s\n%s\n' "$profile" "$keychain" >"$MOCK_SECURITY_STATE/notary-profile"
		logline "notarytool store-credentials"
		;;
	submit)
		file=""
		profile=""
		keychain=""
		saw_wait=0
		while [ "$#" -gt 0 ]; do
			case "$1" in
			--keychain-profile) profile=${2:-}; shift 2 ;;
			--keychain) keychain=${2:-}; shift 2 ;;
			--output-format)
				[ "${2:-}" = json ] || exit 2
				shift 2
				;;
			--wait) saw_wait=1; shift ;;
			-*) exit 2 ;;
			*) file=$1; shift ;;
			esac
		done
		[ "${MOCK_NOTARY_SUBMIT_FAIL:-0}" = 1 ] && {
			printf 'RAW-NOTARY-SUBMIT-CANARY apple-id=SECRET-APPLE-ID-CANARY keychain=%s\n' "$keychain" >&2
			exit 1
		}
		[ -n "$profile" ] && [ -n "$file" ] && [ -f "$file" ] && [ "$saw_wait" = 1 ] || exit 1
		[ -f "$MOCK_SECURITY_STATE/notary-profile" ] || exit 1
		[ "$(sed -n '1p' "$MOCK_SECURITY_STATE/notary-profile")" = "$profile" ] || exit 1
		[ "$(sed -n '2p' "$MOCK_SECURITY_STATE/notary-profile")" = "$keychain" ] || exit 1
		[ -e "$keychain" ] || exit 1
		logline "notarytool submit"
		if [ "${MOCK_NOTARY_REJECT:-0}" = 1 ]; then
			printf '{"id":"%s","status":"Invalid","message":"Mock rejection"}\n' "${MOCK_SUBMISSION_ID:-11111111-2222-3333-4444-555555555555}"
		else
			printf '{"id":"%s","status":"Accepted","message":"Processing complete"}\n' "${MOCK_SUBMISSION_ID:-11111111-2222-3333-4444-555555555555}"
		fi
		;;
	log)
		id=${1:-}
		shift || true
		profile=""
		keychain=""
		out=""
		while [ "$#" -gt 0 ]; do
			case "$1" in
			--keychain-profile) profile=${2:-}; shift 2 ;;
			--keychain) keychain=${2:-}; shift 2 ;;
			-*) exit 2 ;;
			*) out=$1; shift ;;
			esac
		done
		[ "${MOCK_NOTARY_LOG_FAIL:-0}" = 1 ] && {
			printf 'RAW-NOTARY-LOG-CANARY submission=%s keychain=%s\n' "$id" "$keychain" >&2
			exit 1
		}
		[ -n "$id" ] && [ -n "$profile" ] && [ -n "$out" ] || exit 1
		[ -f "$MOCK_SECURITY_STATE/notary-profile" ] || exit 1
		printf '{"status":"Accepted","issues":[],"jobId":"%s"}\n' "$id" >"$out"
		logline "notarytool log"
		;;
	*) exit 1 ;;
	esac
	;;
*) exit 1 ;;
esac
MOCK
cat >"$MOCK_BIN/ditto" <<'MOCK'
#!/usr/bin/env bash
set -euo pipefail
state=${MOCK_DITTO_STATE:?}
mode=""
args=()
for arg in "$@"; do
	case "$arg" in
	-c) mode=create ;;
	-x) mode=extract ;;
	-k | --sequesterRsrc | --keepParent) ;;
	*) args+=("$arg") ;;
	esac
done
name_args=${#args[@]}
key_for() {
	printf '%s' "$1" | shasum -a 256 | awk '{print $1}'
}
if [ "$mode" = create ]; then
	[ "$name_args" -eq 2 ] || exit 1
	src=${args[0]}
	dest=${args[1]}
	key=$(key_for "$dest")
	rm -rf "$state/$key"
	mkdir -p "$state/$key"
	cp -R "$src" "$state/$key/"
	rm -f "$dest"
	printf '%s\n' "$key" >"$dest"
	exit 0
fi
if [ "$mode" = extract ]; then
	[ "$name_args" -eq 2 ] || exit 1
	archive=${args[0]}
	dest=${args[1]}
	[ -f "$archive" ] || exit 1
	key=$(head -n 1 "$archive")
	printf '%s' "$key" | grep -Eq '^[0-9a-f]{64}$' || exit 1
	[ -d "$state/$key" ] || exit 1
	mkdir -p "$dest"
	cp -R "$state/$key"/. "$dest"/
	exit 0
fi
[ "$name_args" -eq 2 ] || exit 1
src=${args[0]}
dest=${args[1]}
if [ -d "$src" ]; then
	mkdir -p "$dest"
	cp -R "$src"/. "$dest"/
else
	cp "$src" "$dest"
fi
MOCK
chmod +x "$MOCK_BIN"/*
NO_SIGNING_CLIS_BIN="$WORK/no-signing-clis-bin"
mkdir -p "$NO_SIGNING_CLIS_BIN"
for mock in "$MOCK_BIN"/*; do
	name=$(basename "$mock")
	case "$name" in
	op | monosecret) continue ;;
	esac
	cp -p "$mock" "$NO_SIGNING_CLIS_BIN/$name"
done

reset_mock_state() {
	rm -rf "$WORK/state" "$WORK/logs" "$WORK/ditto-state"
	rm -rf "$WORK/tmp"/quant-macos-* 2>/dev/null || true
	mkdir -p "$WORK/state" "$WORK/logs" "$WORK/ditto-state" "$WORK/tmp"
	login="$WORK/home/Library/Keychains/login.keychain-db"
	mkdir -p "$(dirname "$login")"
	printf '%s\n' "$login" >"$WORK/state/keychains"
	printf '%s\n' "$login" >"$WORK/state/default-keychain"
	ENV_OVERRIDES=()
}

run_with_mocks() {
	set +e
	OUTPUT=$(env -i PATH="$MOCK_BIN:$PATH" HOME="$WORK/home" TMPDIR="$WORK/tmp" \
		MOCK_SDK_PATH="$WORK/sdk" MOCK_SECURITY_STATE="$WORK/state" \
		MOCK_SECURITY_LOG="$WORK/logs/security.log" \
		MOCK_CODESIGN_LOG="$WORK/logs/codesign.log" \
		MOCK_LEPTOSKIT_LOG="$WORK/logs/leptoskit.log" \
		MOCK_CARGO_LOG="$WORK/logs/cargo.log" \
		MOCK_XCRUN_LOG="$WORK/logs/xcrun.log" \
		MOCK_SPCTL_LOG="$WORK/logs/spctl.log" \
		MOCK_DITTO_STATE="$WORK/ditto-state" \
		MOCK_SECRET_LEAK_FILE="$WORK/logs/secret-leak.log" \
		${ENV_OVERRIDES[@]+"${ENV_OVERRIDES[@]}"} "$@" 2>&1)
	STATUS=$?
	set -e
}

make_fixture_repo() {
	local repo=$1
	rm -rf "$repo"
	mkdir -p "$repo/scripts/store" "$repo/platforms/macos"
	cp "$ROOT/scripts/release-common.sh" "$repo/scripts/"
	cp "$ROOT/scripts/package-macos.sh" "$repo/scripts/"
	cp "$ROOT/scripts/build-macos.sh" "$repo/scripts/"
	cp -R "$MACOS_DIR" "$repo/scripts/store/macos"
	cp "$ROOT/platforms/macos/App.entitlements" "$repo/platforms/macos/"
	cp "$ROOT/platforms/macos/Daemon.entitlements" "$repo/platforms/macos/"
	chmod +x "$repo/scripts/"*.sh "$repo/scripts/store/macos/"*.sh
	cat >"$repo/leptoskit.toml" <<'TOML'
schema_version = 0

[app]
name = "quant"
version = "0.1.0"
default_target = "desktop"
default_platform = "macos"

[targets.desktop]
platform = "macos"
frontend = "desktop"

[targets.desktop.native]
mode = "menu-bar"
package_id = "dev.leptoskit.quant"
TOML
	cat >"$repo/Cargo.toml" <<'TOML'
[workspace]
members = []

[workspace.package]
version = "0.1.0"
TOML
	printf '{"build": 7}\n' >"$repo/build.json"
	printf '.leptoskit/\ntarget/\n' >"$repo/.gitignore"
	git -C "$repo" init -q
	git -C "$repo" add -A
	GIT_CONFIG_GLOBAL=/dev/null GIT_CONFIG_NOSYSTEM=1 \
		git -C "$repo" -c user.name='Quant Test' -c user.email='quant-test@example.invalid' \
		-c commit.gpgsign=false -c tag.gpgsign=false commit -q -m 'fixture'
	git -C "$repo" rev-parse HEAD
}

assert_cleanup_state() {
	local login="$WORK/home/Library/Keychains/login.keychain-db"
	[ "$(cat "$WORK/state/keychains")" = "$login" ] || fail "signing did not restore keychain search list"
	[ "$(cat "$WORK/state/default-keychain")" = "$login" ] || fail "signing did not restore default keychain"
	if find "$WORK/tmp" -name 'quant-macos-signing.*' | grep -q .; then
		fail "signing left a temporary signing directory"
	fi
}

# ---------------------------------------------------------------------------
# check-tools.sh
# ---------------------------------------------------------------------------
run_check_tools() {
	local mode=$1
	shift
	set +e
	OUTPUT=$(env -i PATH="$MOCK_BIN:$PATH" HOME="$WORK/home" TMPDIR="$WORK/tmp" \
		MOCK_SDK_PATH="$WORK/sdk" MOCK_LEPTOSKIT_VERSION=0.5.1 \
		MOCK_MONOSECRET_VERSION=0.5.4 MOCK_OP_VERSION=2.43.0 \
		"$@" bash "$CHECK_TOOLS" "$mode" 2>&1)
	STATUS=$?
	set -e
}

run_check_tools --unsigned
assert_status 0 "check-tools unsigned accepts pending tools"
assert_contains "$OUTPUT" 'verified Apple silicon arm64 (Xcode 26.0 >= Xcode 26), macOS SDK' "check-tools unsigned output"
set +e
OUTPUT=$(env -i PATH="$NO_SIGNING_CLIS_BIN:/usr/bin:/bin:/usr/sbin:/sbin" \
	HOME="$WORK/home" TMPDIR="$WORK/tmp" \
	MOCK_SDK_PATH="$WORK/sdk" MOCK_LEPTOSKIT_VERSION=0.5.1 \
	MONOSECRET_VERSION=$'ignored\nunsigned' OP_VERSION=$'ignored\nunsigned' \
	bash "$CHECK_TOOLS" --unsigned 2>&1)
STATUS=$?
set -e
assert_status 0 "check-tools unsigned runs without MonoSecret or op installed"
assert_contains "$OUTPUT" 'verified Apple silicon arm64' "check-tools unsigned output without signing CLIs"
assert_not_contains "$OUTPUT" 'monosecret' "check-tools unsigned does not mention MonoSecret"
run_check_tools --signed
assert_status 0 "check-tools signed accepts pinned tools"
assert_contains "$OUTPUT" 'leptoskit 0.5.1' "check-tools signed output"

run_check_tools --unsigned MOCK_UNAME_M=x86_64
assert_status 1 "check-tools rejects Intel host"
assert_contains "$OUTPUT" 'require an Apple silicon arm64 host, got x86_64' "check-tools Intel rejection"
run_check_tools --unsigned MOCK_XCODE_VERSION=25.4
assert_status 1 "check-tools rejects older Xcode"
assert_contains "$OUTPUT" 'below the required minimum Xcode 26' "check-tools old Xcode rejection"
run_check_tools --unsigned MOCK_XCODE_FAIL=1
assert_status 1 "check-tools rejects unreadable Xcode"
run_check_tools --unsigned MOCK_LEPTOSKIT_VERSION=0.5.0
assert_status 1 "check-tools rejects wrong leptoskit"
assert_contains "$OUTPUT" "expected leptoskit 0.5.1, found 'leptoskit 0.5.0'" "check-tools leptoskit rejection"
run_check_tools --unsigned MOCK_NO_DARWIN_TARGET=1
assert_status 1 "check-tools rejects missing aarch64-apple-darwin target"
assert_contains "$OUTPUT" 'Rust target aarch64-apple-darwin is not installed' "check-tools target rejection"
run_check_tools --unsigned MOCK_OP_FAIL=1
assert_status 0 "check-tools unsigned does not require op"
run_check_tools --unsigned MOCK_MONOSECRET_FAIL=1
assert_status 0 "check-tools unsigned does not require monosecret"
run_check_tools --signed MOCK_OP_FAIL=1
assert_status 1 "check-tools signed rejects unreadable op"
run_check_tools --signed MOCK_OP_VERSION=2.41.1
assert_status 1 "check-tools signed rejects old op"
assert_contains "$OUTPUT" "expected 1Password CLI 2.43.0, found '2.41.1'" "check-tools op version rejection"
run_check_tools --signed MOCK_OP_VERSION=unexpected
assert_status 1 "check-tools signed rejects unexpected op version"
run_check_tools --signed MOCK_MONOSECRET_VERSION=0.5.3
assert_status 1 "check-tools signed rejects wrong MonoSecret"
assert_contains "$OUTPUT" "expected monosecret 0.5.4, found 'monosecret 0.5.3'" "check-tools monosecret rejection"
run_check_tools --signed MOCK_MONOSECRET_FAIL=1
assert_status 1 "check-tools signed rejects missing or unreadable MonoSecret"
assert_contains "$OUTPUT" "expected monosecret 0.5.4, found 'missing'" "check-tools missing monosecret message"
set +e
OUTPUT=$(bash "$CHECK_TOOLS" --other 2>&1)
STATUS=$?
set -e
assert_status 2 "check-tools rejects unknown mode"
pass "check-tools enforces Apple silicon, Xcode 26, Rust target, pinned CLIs and op/monosecret versions"

# ---------------------------------------------------------------------------
# install-op.sh (mocked network, archive and checksum)
# ---------------------------------------------------------------------------
INSTALL_MOCK_BIN="$WORK/install-mock-bin"
INSTALL_ZIP_DIR="$WORK/install-zip"
mkdir -p "$INSTALL_MOCK_BIN" "$INSTALL_ZIP_DIR"
cat >"$INSTALL_MOCK_BIN/curl" <<'MOCK'
#!/usr/bin/env bash
set -euo pipefail
output=""
url=""
prev=""
for arg in "$@"; do
	[ "$prev" = "--output" ] && output=$arg
	case "$arg" in
	https://*) url=$arg ;;
	esac
	prev=$arg
done
[ -n "$output" ] && [ -n "$url" ] || exit 2
[ -n "${MOCK_INSTALL_LOG:-}" ] && printf 'curl %s\n' "$url" >>"$MOCK_INSTALL_LOG"
[ "${MOCK_CURL_FAIL:-0}" = 1 ] && exit 22
printf 'mock-op-archive\n' >"$output"
MOCK
cat >"$INSTALL_MOCK_BIN/shasum" <<'MOCK'
#!/usr/bin/env bash
set -euo pipefail
file=""
for arg in "$@"; do file=$arg; done
[ -n "${MOCK_INSTALL_LOG:-}" ] && printf 'checksum\n' >>"$MOCK_INSTALL_LOG"
[ "${MOCK_SHA_COMMAND_FAIL:-0}" = 1 ] && exit 1
printf '%s  %s\n' "${MOCK_SHA256:-0000000000000000000000000000000000000000000000000000000000000000}" "$file"
MOCK
cat >"$INSTALL_MOCK_BIN/sha256sum" <<'MOCK'
#!/usr/bin/env bash
set -euo pipefail
file=""
for arg in "$@"; do file=$arg; done
[ -n "${MOCK_INSTALL_LOG:-}" ] && printf 'checksum\n' >>"$MOCK_INSTALL_LOG"
[ "${MOCK_SHA_COMMAND_FAIL:-0}" = 1 ] && exit 1
printf '%s  %s\n' "${MOCK_SHA256:-0000000000000000000000000000000000000000000000000000000000000000}" "$file"
MOCK
cat >"$INSTALL_MOCK_BIN/uname" <<'MOCK'
#!/usr/bin/env bash
set -euo pipefail
[ "${1:-}" = "-m" ] || exit 1
printf '%s\n' "${MOCK_UNAME_M:-arm64}"
MOCK
cat >"$INSTALL_MOCK_BIN/unzip" <<'MOCK'
#!/usr/bin/env bash
set -euo pipefail
if [ "${1:-}" = "-Z1" ]; then
	archive=${2:-}
	[ -n "$archive" ] && [ -f "$archive" ] || exit 1
	[ -n "${MOCK_INSTALL_LOG:-}" ] && printf 'unzip-list\n' >>"$MOCK_INSTALL_LOG"
	[ "${MOCK_UNZIP_LIST_FAIL:-0}" = 1 ] && exit 1
	if [ -n "${MOCK_ZIP_LIST_FILE:-}" ]; then
		cat "$MOCK_ZIP_LIST_FILE"
	else
		printf 'op\nop.sig\n'
	fi
	exit 0
fi
archive=""
dest=""
requested=()
while [ "$#" -gt 0 ]; do
	case "$1" in
	-qq | -q) shift ;;
	-d)
		[ "$#" -ge 2 ] || exit 2
		dest=$2
		shift 2
		;;
	-*) exit 2 ;;
	*)
		if [ -z "$archive" ]; then
			archive=$1
		else
			requested+=("$1")
		fi
		shift
		;;
	esac
done
[ -n "$archive" ] && [ -f "$archive" ] && [ -n "$dest" ] || exit 1
[ -n "${MOCK_INSTALL_LOG:-}" ] && printf 'unzip-extract %s\n' "${requested[*]}" >>"$MOCK_INSTALL_LOG"
[ "${MOCK_UNZIP_EXTRACT_FAIL:-0}" = 1 ] && exit 1
mkdir -p "$dest"
for name in "${requested[@]}"; do
	source="$MOCK_ZIP_DIR/$name"
	[ -f "$source" ] || exit 1
	cp -p "$source" "$dest/$name"
done
MOCK
chmod +x "$INSTALL_MOCK_BIN"/*
cat >"$INSTALL_ZIP_DIR/op" <<'MOCK'
#!/usr/bin/env bash
set -euo pipefail
[ "${1:-}" = "--version" ] || exit 1
printf '%s\n' "${MOCK_INSTALLED_OP_VERSION:-2.43.0}"
MOCK
chmod 0755 "$INSTALL_ZIP_DIR/op"
printf 'mock op signature\n' >"$INSTALL_ZIP_DIR/op.sig"
printf 'op\nop.sig\n' >"$WORK/install-entries-ok"
printf 'op\nop.sig\nextra\n' >"$WORK/install-entries-extra"
printf 'op\n' >"$WORK/install-entries-missing-sig"
OP_SHA256_ARM64=daa3d58fd20852a40607c1f0f7b4e1cc982c266e0894568d7ac3fdc8e70b9a3e
OP_SHA256_AMD64=6ca833956fc1a7f87e957f94285557205f97e0cd741bc0bd8e3cc9e60f24ea7e
run_install_op() {
	local arch=$1 sha=$2 output_dir=$3
	shift 3
	: >"$WORK/install.log"
	set +e
	OUTPUT=$(env PATH="$INSTALL_MOCK_BIN:$PATH" HOME="$WORK/home" \
		TMPDIR="$WORK/tmp" RUNNER_TEMP="$WORK/tmp" \
		MOCK_INSTALL_LOG="$WORK/install.log" MOCK_ZIP_DIR="$INSTALL_ZIP_DIR" \
		MOCK_UNAME_M="$arch" MOCK_SHA256="$sha" \
		MOCK_ZIP_LIST_FILE="$WORK/install-entries-ok" "$@" \
		bash "$INSTALL_OP" --bin-dir "$output_dir" 2>&1)
	STATUS=$?
	set -e
}
assert_install_log_order() {
	local first=$1 second=$2 label=$3 first_line second_line
	first_line=$(grep -nF -- "$first" "$WORK/install.log" | head -n 1 | cut -d: -f1)
	second_line=$(grep -nF -- "$second" "$WORK/install.log" | head -n 1 | cut -d: -f1)
	[ -n "$first_line" ] && [ -n "$second_line" ] && [ "$first_line" -lt "$second_line" ] ||
		fail "$label ($first must precede $second in install.log)"
}
run_install_op arm64 "$OP_SHA256_ARM64" "$WORK/op-arm64"
assert_status 0 "install-op installs pinned arm64 1Password CLI"
assert_contains "$OUTPUT" 'Installed pinned 1Password CLI 2.43.0 (arm64)' "install-op arm64 output"
[ -x "$WORK/op-arm64/op" ] && [ -f "$WORK/op-arm64/op.sig" ] ||
	fail "install-op did not install executable op and op.sig"
[ "$(find "$WORK/op-arm64" -mindepth 1 -maxdepth 1 -type f | wc -l | tr -d ' ')" = 2 ] ||
	fail "install-op installed entries other than op and op.sig"
assert_file_contains "$WORK/install.log" 'curl https://cache.agilebits.com/dist/1P/op2/pkg/v2.43.0/op_darwin_arm64_v2.43.0.zip' "install-op arm64 URL"
assert_file_contains "$WORK/install.log" 'unzip-extract op op.sig' "install-op extracts only op and op.sig"
assert_install_log_order checksum unzip-list "install-op verifies checksum before listing"
assert_install_log_order checksum unzip-extract "install-op verifies checksum before extraction"
run_install_op x86_64 "$OP_SHA256_AMD64" "$WORK/op-amd64"
assert_status 0 "install-op installs pinned amd64 1Password CLI"
assert_contains "$OUTPUT" 'Installed pinned 1Password CLI 2.43.0 (amd64)' "install-op amd64 output"
assert_file_contains "$WORK/install.log" 'op_darwin_amd64_v2.43.0.zip' "install-op amd64 URL"
run_install_op arm64 0000000000000000000000000000000000000000000000000000000000000000 "$WORK/op-bad-sha"
assert_status 1 "install-op rejects checksum mismatch"
assert_contains "$OUTPUT" 'SHA-256 verification failed' "install-op checksum mismatch message"
[ ! -e "$WORK/op-bad-sha/op" ] || fail "install-op left binaries after checksum failure"
assert_file_not_contains "$WORK/install.log" 'unzip' "install-op must not extract after checksum mismatch"
run_install_op arm64 "$OP_SHA256_ARM64" "$WORK/op-curl-fail" MOCK_CURL_FAIL=1
assert_status 1 "install-op rejects download failure"
assert_contains "$OUTPUT" 'could not download pinned 1Password CLI' "install-op download failure message"
[ ! -e "$WORK/op-curl-fail/op" ] || fail "install-op left binaries after download failure"
run_install_op arm64 "$OP_SHA256_ARM64" "$WORK/op-extra-entry" \
	MOCK_ZIP_LIST_FILE="$WORK/install-entries-extra"
assert_status 1 "install-op rejects unexpected archive entry"
assert_contains "$OUTPUT" 'unexpected entry: extra' "install-op unexpected entry message"
[ ! -e "$WORK/op-extra-entry/op" ] || fail "install-op installed from archive with unexpected entry"
assert_file_not_contains "$WORK/install.log" 'unzip-extract' "install-op must not extract archive with unexpected entry"
run_install_op arm64 "$OP_SHA256_ARM64" "$WORK/op-missing-sig" \
	MOCK_ZIP_LIST_FILE="$WORK/install-entries-missing-sig"
assert_status 1 "install-op rejects archive missing op.sig"
assert_contains "$OUTPUT" 'archive must contain exactly op and op.sig' "install-op missing op.sig message"
[ ! -e "$WORK/op-missing-sig/op" ] || fail "install-op installed from incomplete archive"
run_install_op arm64 "$OP_SHA256_ARM64" "$WORK/op-wrong-version" MOCK_INSTALLED_OP_VERSION=2.42.0
assert_status 1 "install-op rejects wrong op version"
assert_contains "$OUTPUT" "reported '2.42.0', expected '2.43.0'" "install-op wrong version message"
[ ! -e "$WORK/op-wrong-version/op" ] || fail "install-op installed wrong version"
run_install_op riscv64 "$OP_SHA256_ARM64" "$WORK/op-bad-arch"
assert_status 1 "install-op rejects unsupported architecture"
assert_contains "$OUTPUT" 'unsupported host architecture: riscv64' "install-op unsupported arch message"
assert_file_not_contains "$WORK/install.log" 'curl' "install-op must not download on unsupported arch"
pass "install-op verifies pinned 1Password 2.43.0 checksum before extraction, only op/op.sig, and version"

# ---------------------------------------------------------------------------
# build.sh: unsigned manual dry run and failure boundaries
# ---------------------------------------------------------------------------
token_canary='OP-TOKEN-CANARY-not-a-real-token'
unsigned_repo="$WORK/unsigned-repo"
unsigned_sha=$(make_fixture_repo "$unsigned_repo")
reset_mock_state
run_with_mocks bash "$BUILD" --mode unsigned --repo "$unsigned_repo" --commit "$unsigned_sha"
assert_status 0 "unsigned manual dry run"
assert_contains "$OUTPUT" 'Verified unsigned macOS bundle dev.leptoskit.quant 0.1.0 at' "unsigned bundle verification output"
assert_contains "$OUTPUT" 'Verified unsigned macOS release candidate dev.leptoskit.quant 0.1.0 at '"$unsigned_sha"' (arm64); ad-hoc packaging only, no Developer ID signing, notarization or upload was performed.' "unsigned success message"
assert_file_contains "$WORK/logs/leptoskit.log" 'args=--app-target desktop build --release' "unsigned build uses leptoskit desktop release target"
assert_file_contains "$WORK/logs/leptoskit.log" 'SDKROOT='"$WORK/sdk" "unsigned build sets SDKROOT"
assert_file_contains "$WORK/logs/leptoskit.log" 'PATH_HAS_PLATFORM_HOOK=yes' "unsigned build puts platforms/macos on PATH"
assert_file_contains "$WORK/logs/cargo.log" 'args=build --locked --release -p quant_cli --bin quant' "unsigned build builds quant CLI"
assert_file_contains "$WORK/logs/codesign.log" '--sign -' "unsigned dry run uses ad-hoc packaging only"
assert_file_not_contains "$WORK/logs/codesign.log" '--options runtime' "unsigned dry run has no hardened runtime signing"
assert_file_not_contains "$WORK/logs/codesign.log" '--timestamp' "unsigned dry run has no secure timestamp signing"
assert_file_not_contains "$WORK/logs/codesign.log" '--force --sign 0123456789ABCDEF0123456789ABCDEF01234567' "unsigned dry run has no Developer ID signing"
[ ! -e "$WORK/logs/security.log" ] || fail "unsigned dry run must not touch security"
if [ -e "$WORK/logs/xcrun.log" ]; then
	assert_file_not_contains "$WORK/logs/xcrun.log" 'notarytool' "unsigned dry run must not call notarytool"
	assert_file_not_contains "$WORK/logs/xcrun.log" 'stapler' "unsigned dry run must not call stapler"
fi
[ ! -e "$WORK/logs/spctl.log" ] || fail "unsigned dry run must not call spctl"
[ ! -e "$WORK/logs/secret-leak.log" ] || fail "unsigned dry run leaked signing environment"
if find "$WORK/tmp" -name 'quant-macos-build.*' | grep -q .; then
	fail "unsigned dry run left a temporary build directory"
fi
[ -d "$unsigned_repo/.leptoskit/macos/App.app" ] && [ -x "$unsigned_repo/target/release/quant" ] ||
	fail "unsigned dry run did not build the desktop app and quant CLI"
[ -z "$(git -C "$unsigned_repo" status --porcelain --untracked-files=all)" ] ||
	fail "unsigned dry run dirtied the fixture repository"
pass "unsigned manual dry run builds desktop and CLI with no credentials; ad-hoc package only"

# build.sh credential guard.
reset_mock_state
ENV_OVERRIDES=("OP_SERVICE_ACCOUNT_TOKEN=$token_canary")
run_with_mocks bash "$BUILD" --mode unsigned --repo "$unsigned_repo" --commit "$unsigned_sha"
assert_status 1 "build.sh rejects token in unsigned mode"
assert_contains "$OUTPUT" 'must not receive OP_SERVICE_ACCOUNT_TOKEN' "build.sh credential guard message"
[ ! -e "$WORK/logs/leptoskit.log" ] && [ ! -e "$WORK/logs/cargo.log" ] ||
	fail "build.sh credential guard ran after build"
reset_mock_state
ENV_OVERRIDES=("DEVELOPER_ID_APPLICATION_P12_BASE64=$token_canary")
run_with_mocks bash "$BUILD" --mode prepare --repo "$unsigned_repo" --commit "$unsigned_sha" --release-tag v0.1.0
assert_status 1 "build.sh rejects signing field in prepare mode"
assert_contains "$OUTPUT" 'must not receive DEVELOPER_ID_APPLICATION_P12_BASE64' "build.sh field guard message"
[ ! -e "$WORK/logs/leptoskit.log" ] && [ ! -e "$WORK/logs/cargo.log" ] ||
	fail "build.sh field guard ran after build"
ENV_OVERRIDES=()

# build.sh newline/multiline rejection.
reset_mock_state
run_with_mocks bash "$BUILD" --mode unsigned --repo "$unsigned_repo" --commit "${unsigned_sha}"$'\nextra'
assert_status 1 "build.sh rejects multiline commit"
assert_contains "$OUTPUT" 'must be a single line' "build.sh multiline commit message"
[ ! -e "$WORK/logs/leptoskit.log" ] || fail "multiline commit reached build subprocess"
run_with_mocks bash "$BUILD" --mode prepare --repo "$unsigned_repo" --commit "$unsigned_sha" --release-tag $'v0.1.0\nextra'
assert_status 1 "build.sh rejects multiline release tag"
assert_contains "$OUTPUT" 'must be a single line' "build.sh multiline release tag message"
[ ! -e "$WORK/logs/leptoskit.log" ] || fail "multiline tag reached build subprocess"
pass "build.sh rejects credential variables and multiline inputs before building"

# build.sh validation and tool failures.
failure_repo="$WORK/failure-repo"
failure_sha=$(make_fixture_repo "$failure_repo")
reset_mock_state
ENV_OVERRIDES=(MOCK_UNAME_M=x86_64)
run_with_mocks bash "$BUILD" --mode unsigned --repo "$failure_repo" --commit "$failure_sha"
assert_status 1 "build.sh rejects Intel host"
assert_contains "$OUTPUT" 'require an Apple silicon arm64 host, got x86_64' "build.sh Intel message"
[ ! -e "$WORK/logs/leptoskit.log" ] || fail "Intel host reached desktop build"
ENV_OVERRIDES=()
run_with_mocks bash "$BUILD" --mode unsigned --repo "$failure_repo" --commit 0000000000000000000000000000000000000000
assert_status 1 "build.sh rejects mismatched HEAD"
assert_contains "$OUTPUT" 'checked-out HEAD does not match --commit' "build.sh HEAD mismatch message"
run_with_mocks bash "$BUILD" --mode prepare --repo "$failure_repo" --commit "$failure_sha" --release-tag v0.2.0
assert_status 1 "build.sh prepare rejects tag/version mismatch"
assert_contains "$OUTPUT" '--release-tag must be the stable tag v0.1.0' "build.sh tag mismatch message"
bad_build_repo="$WORK/bad-build-repo"
make_fixture_repo "$bad_build_repo" >/dev/null
printf '{"build": 0}\n' >"$bad_build_repo/build.json"
git -C "$bad_build_repo" add build.json
GIT_CONFIG_GLOBAL=/dev/null GIT_CONFIG_NOSYSTEM=1 \
	git -C "$bad_build_repo" -c user.name='Quant Test' -c user.email='quant-test@example.invalid' \
	-c commit.gpgsign=false -c tag.gpgsign=false commit -q -m 'invalid build'
bad_build_sha=$(git -C "$bad_build_repo" rev-parse HEAD)
reset_mock_state
run_with_mocks bash "$BUILD" --mode unsigned --repo "$bad_build_repo" --commit "$bad_build_sha"
assert_status 1 "build.sh rejects invalid build.json"
assert_contains "$OUTPUT" 'build.json' "build.sh invalid build.json message"
[ ! -e "$WORK/logs/leptoskit.log" ] || fail "invalid build.json reached desktop build"
workspace_mismatch_repo="$WORK/workspace-mismatch-repo"
make_fixture_repo "$workspace_mismatch_repo" >/dev/null
sed 's/version = "0.1.0"/version = "0.2.0"/' "$workspace_mismatch_repo/Cargo.toml" >"$workspace_mismatch_repo/Cargo.toml.tmp"
mv "$workspace_mismatch_repo/Cargo.toml.tmp" "$workspace_mismatch_repo/Cargo.toml"
git -C "$workspace_mismatch_repo" add Cargo.toml
GIT_CONFIG_GLOBAL=/dev/null GIT_CONFIG_NOSYSTEM=1 \
	git -C "$workspace_mismatch_repo" -c user.name='Quant Test' -c user.email='quant-test@example.invalid' \
	-c commit.gpgsign=false -c tag.gpgsign=false commit -q -m 'workspace mismatch'
workspace_mismatch_sha=$(git -C "$workspace_mismatch_repo" rev-parse HEAD)
reset_mock_state
run_with_mocks bash "$BUILD" --mode unsigned --repo "$workspace_mismatch_repo" --commit "$workspace_mismatch_sha"
assert_status 1 "build.sh rejects workspace version mismatch"
assert_contains "$OUTPUT" 'app.version must match Cargo.toml workspace.package.version' "build.sh workspace mismatch message"
[ ! -e "$WORK/logs/leptoskit.log" ] || fail "workspace mismatch reached desktop build"
reset_mock_state
ENV_OVERRIDES=(BUILD_NUMBER=8)
run_with_mocks bash "$BUILD" --mode unsigned --repo "$failure_repo" --commit "$failure_sha"
assert_status 1 "build.sh rejects mismatched checked-in build env"
assert_contains "$OUTPUT" 'BUILD_NUMBER 8 does not match build.json build 7' "build.sh build env mismatch message"
[ ! -e "$WORK/logs/leptoskit.log" ] || fail "build env mismatch reached desktop build"
ENV_OVERRIDES=()
printf '\n# dirty\n' >>"$failure_repo/leptoskit.toml"
run_with_mocks bash "$BUILD" --mode unsigned --repo "$failure_repo" --commit "$failure_sha"
assert_status 1 "build.sh rejects dirty working tree"
assert_contains "$OUTPUT" 'working tree is not clean' "build.sh dirty tree message"
git -C "$failure_repo" checkout -q HEAD -- leptoskit.toml
ENV_OVERRIDES=(MOCK_LEPTOSKIT_FAIL=1)
run_with_mocks bash "$BUILD" --mode prepare --repo "$failure_repo" --commit "$failure_sha" --release-tag v0.1.0
assert_status 1 "build.sh rejects desktop build failure"
assert_contains "$OUTPUT" 'desktop release build failed' "build.sh desktop failure message"
assert_not_contains "$OUTPUT" 'RAW-LEPTOSKIT-OUTPUT-CANARY' "build.sh desktop failure hides raw output"
[ ! -e "$WORK/logs/security.log" ] || fail "desktop build failure touched security"
[ ! -e "$WORK/logs/codesign.log" ] || fail "desktop build failure ran codesign"
ENV_OVERRIDES=(MOCK_CARGO_FAIL=1)
run_with_mocks bash "$BUILD" --mode prepare --repo "$failure_repo" --commit "$failure_sha" --release-tag v0.1.0
assert_status 1 "build.sh rejects CLI build failure"
assert_contains "$OUTPUT" 'quant CLI release build failed' "build.sh CLI failure message"
assert_not_contains "$OUTPUT" 'RAW-CARGO-OUTPUT-CANARY' "build.sh CLI failure hides raw output"
[ ! -e "$WORK/logs/security.log" ] || fail "CLI build failure touched security"
[ ! -e "$WORK/logs/codesign.log" ] || fail "CLI build failure ran codesign"
ENV_OVERRIDES=()
pass "build.sh rejects non-arm64, wrong HEAD/tag, dirty tree and build failures before signing"

# ---------------------------------------------------------------------------
# build.sh prepare + sign.sh signed Developer ID release verification
# ---------------------------------------------------------------------------
prepare_repo="$WORK/prepare-repo"
prepare_sha=$(make_fixture_repo "$prepare_repo")
reset_mock_state
run_with_mocks bash "$BUILD" --mode prepare --repo "$prepare_repo" --commit "$prepare_sha" --release-tag v0.1.0
assert_status 0 "prepare mode builds desktop and CLI without credentials"
assert_contains "$OUTPUT" 'Prepared unsigned macOS release candidate dev.leptoskit.quant 0.1.0 at '"$prepare_sha"' (arm64) for Developer ID signing; no credentials were read.' "prepare success message"
[ -d "$prepare_repo/.leptoskit/macos/App.app" ] && [ -x "$prepare_repo/target/release/quant" ] ||
	fail "prepare mode did not leave the unsigned app and CLI in place"
[ ! -e "$WORK/logs/security.log" ] || fail "prepare mode must not touch security"
[ ! -e "$WORK/logs/codesign.log" ] || fail "prepare mode must not run codesign"
[ ! -e "$WORK/logs/secret-leak.log" ] || fail "prepare mode leaked signing environment"
pass "prepare mode builds desktop and quant CLI before any signing secret"

sign_repo="$prepare_repo"
sign_sha="$prepare_sha"
p12_password='P12-PASSWORD-CANARY-8e1b'
notary_apple_id='notary-canary@example.invalid'
notary_password='NOTARY-PASSWORD-CANARY-3c9d'
profile_b64=$(printf 'mock-developer-id-profile-bytes' | openssl base64 -A)
p12_b64=$(printf 'mock-developer-id-p12-bytes' | openssl base64 -A)

run_sign() {
	local repo=$1 sha=$2 out=$3 tag=$4
	shift 4
	ENV_OVERRIDES=(
		"DEVELOPER_ID_APPLICATION_P12_BASE64=$p12_b64"
		"DEVELOPER_ID_APPLICATION_P12_PASSWORD=$p12_password"
		"DEVELOPER_ID_PROVISIONING_PROFILE_BASE64=$profile_b64"
		"NOTARY_APPLE_ID=$notary_apple_id"
		"NOTARY_APP_SPECIFIC_PASSWORD=$notary_password"
		"MOCK_EXPECTED_P12_PASSWORD=$p12_password"
		"MOCK_EXPECTED_NOTARY_APPLE_ID=$notary_apple_id"
		"MOCK_EXPECTED_NOTARY_PASSWORD=$notary_password"
		"$@"
	)
	run_with_mocks bash "$SIGN" --repo "$repo" --commit "$sha" --release-tag "$tag" --output "$out"
}

assert_no_log_line() {
	local file=$1 pattern=$2 label=$3
	if [ -e "$file" ] && grep -Fq -- "$pattern" "$file"; then
		fail "$label ($file contains '$pattern')"
	fi
}

reset_mock_state
cp "$sign_repo/.leptoskit/macos/App.app/Contents/Info.plist" "$WORK/macos-app-plist.saved"
sed 's#<key>CFBundleVersion</key><string>7</string>#<key>CFBundleVersion</key><string>8</string>#' \
	"$sign_repo/.leptoskit/macos/App.app/Contents/Info.plist" >"$WORK/macos-app-plist.tmp"
cp "$WORK/macos-app-plist.tmp" "$sign_repo/.leptoskit/macos/App.app/Contents/Info.plist"
run_sign "$sign_repo" "$sign_sha" "$WORK/artifacts/build-mismatch" v0.1.0
assert_status 1 "sign.sh rejects prepared app build mismatch"
assert_contains "$OUTPUT" 'does not match build.json build 7' "sign.sh prepared build mismatch message"
[ ! -e "$WORK/logs/security.log" ] || fail "prepared build mismatch touched security"
[ ! -e "$WORK/artifacts/build-mismatch" ] || fail "prepared build mismatch left output directory"
cp "$WORK/macos-app-plist.saved" "$sign_repo/.leptoskit/macos/App.app/Contents/Info.plist"

reset_mock_state
success_out="$WORK/artifacts/success"
run_sign "$sign_repo" "$sign_sha" "$success_out" v0.1.0
assert_status 0 "signed Developer ID release verification"
assert_contains "$OUTPUT" 'Notarization submission ID: 11111111-2222-3333-4444-555555555555' "notarization safe evidence"
assert_not_contains "$OUTPUT" 'RAW-' "signed success output hides raw command output"
for secret in "$token_canary" "$p12_password" "$p12_b64" "$profile_b64" "$notary_apple_id" "$notary_password"; do
	assert_not_contains "$OUTPUT" "$secret" "signed output hides credential"
done
[ ! -e "$WORK/logs/secret-leak.log" ] || fail "signed flow leaked credentials into helper environments"
[ -f "$success_out/Quant-macos-arm64.zip" ] && [ -s "$success_out/Quant-macos-arm64.zip" ] ||
	fail "signed flow did not write Quant-macos-arm64.zip"
[ -f "$success_out/Quant-macos-arm64.zip.sha256" ] && [ -s "$success_out/Quant-macos-arm64.zip.sha256" ] ||
	fail "signed flow did not write Quant-macos-arm64.zip.sha256"
artifact_entries=$(find "$success_out" -mindepth 1 -maxdepth 1 -print | LC_ALL=C sort)
expected_entries=$(printf '%s\n%s\n' "$success_out/Quant-macos-arm64.zip" "$success_out/Quant-macos-arm64.zip.sha256" | LC_ALL=C sort)
[ "$artifact_entries" = "$expected_entries" ] || fail "artifact directory must contain only the ZIP and its SHA256 file"
final_sha=$(shasum -a 256 "$success_out/Quant-macos-arm64.zip" | awk '{print $1}')
expected_safe_output=$(printf 'Notarization submission ID: %s\nVerified accepted macOS release ZIP SHA-256: %s' \
	'11111111-2222-3333-4444-555555555555' "$final_sha")
[ "$OUTPUT" = "$expected_safe_output" ] ||
	fail "signed output must print only submission ID and SHA256 as safe evidence (got: $OUTPUT)"
[ "$final_sha" = "$(awk '{print $1}' "$success_out/Quant-macos-arm64.zip.sha256")" ] ||
	fail "SHA256 file does not match final ZIP"
[ "$(cat "$success_out/Quant-macos-arm64.zip.sha256")" = "$final_sha  Quant-macos-arm64.zip" ] ||
	fail "SHA256 file must use the standard two-space filename format"
checksum_check=$(cd "$success_out" && shasum -a 256 -c Quant-macos-arm64.zip.sha256)
assert_contains "$checksum_check" 'Quant-macos-arm64.zip: OK' "SHA256 file verifies with shasum"
[ "$(grep -c -- '--force --sign 0123456789ABCDEF0123456789ABCDEF01234567' "$WORK/logs/codesign.log")" -eq 2 ] ||
	fail "expected exactly two Developer ID signatures (quant CLI and app)"
quant_sign_line=$(grep -nF -- '--force --sign 0123456789ABCDEF0123456789ABCDEF01234567' "$WORK/logs/codesign.log" | sed -n '1p' | cut -d: -f1)
app_sign_line=$(grep -nF -- '--force --sign 0123456789ABCDEF0123456789ABCDEF01234567' "$WORK/logs/codesign.log" | sed -n '2p' | cut -d: -f1)
[ -n "$quant_sign_line" ] && [ -n "$app_sign_line" ] && [ "$quant_sign_line" -lt "$app_sign_line" ] ||
	fail "quant CLI must be signed before Quant.app"
quant_sign_args=$(sed -n "${quant_sign_line}p" "$WORK/logs/codesign.log")
app_sign_args=$(sed -n "${app_sign_line}p" "$WORK/logs/codesign.log")
assert_contains "$quant_sign_args" '--identifier dev.leptoskit.quant.daemon' "quant sign identifier"
assert_contains "$quant_sign_args" '--options runtime' "quant sign hardened runtime"
assert_contains "$quant_sign_args" '--timestamp' "quant sign secure timestamp"
assert_contains "$quant_sign_args" 'platforms/macos/Daemon.entitlements' "quant sign daemon entitlements"
assert_contains "$quant_sign_args" 'Contents/MacOS/quant' "quant sign target"
assert_contains "$app_sign_args" '--options runtime' "app sign hardened runtime"
assert_contains "$app_sign_args" '--timestamp' "app sign secure timestamp"
assert_contains "$app_sign_args" 'App.entitlements' "app sign rendered entitlements"
assert_contains "$app_sign_args" 'Quant.app' "app sign target"
assert_file_not_contains "$WORK/logs/codesign.log" '--sign -' "signed flow never uses ad-hoc signing"
assert_file_contains "$WORK/logs/codesign.log" '--verify --deep --strict --verbose=2' "package-macos verifies nested signatures"
assert_log_order "$WORK/logs/security.log" 'create-keychain' 'import'
assert_log_order "$WORK/logs/security.log" 'import' 'find-identity'
assert_file_contains "$WORK/logs/security.log" 'delete-keychain' "cleanup deletes ephemeral keychain"
assert_log_order "$WORK/logs/xcrun.log" 'notarytool store-credentials' 'notarytool submit'
assert_log_order "$WORK/logs/xcrun.log" 'notarytool submit' 'notarytool log'
assert_log_order "$WORK/logs/xcrun.log" 'notarytool log' 'stapler staple'
assert_log_order "$WORK/logs/xcrun.log" 'stapler staple' 'stapler validate'
[ "$(grep -c 'stapler staple' "$WORK/logs/xcrun.log")" -eq 1 ] || fail "expected one stapler staple call"
[ "$(grep -c 'stapler validate' "$WORK/logs/xcrun.log")" -eq 2 ] ||
	fail "expected stapler validate on the staged app and the expanded final ZIP app"
[ "$(grep -c 'assess ' "$WORK/logs/spctl.log")" -eq 2 ] ||
	fail "expected spctl assessments after stapling"
assert_cleanup_state
if find "$WORK/tmp" -name 'quant-macos-signing.*' | grep -q .; then
	fail "signed flow left temporary signing directory"
fi
[ ! -e "$WORK/home/Library/Keychains/signing.keychain-db" ] || fail "unexpected keychain outside private stage"
pass "signed flow builds on prepared artifacts, signs, notarizes, staples, assesses, repackages accepted app and cleans up"

# Signed flow rejects credentials in its environment, missing fields and bad base64.
reset_mock_state
ENV_OVERRIDES=("OP_SERVICE_ACCOUNT_TOKEN=$token_canary")
run_with_mocks bash "$SIGN" --repo "$sign_repo" --commit "$sign_sha" --release-tag v0.1.0 --output "$WORK/artifacts/token-present"
assert_status 1 "sign.sh refuses env-only service account token"
assert_contains "$OUTPUT" 'refusing to run with OP_SERVICE_ACCOUNT_TOKEN present in the signing environment' "sign.sh token guard message"
assert_not_contains "$OUTPUT" "$token_canary" "sign.sh token guard hides token"
[ ! -e "$WORK/logs/security.log" ] || fail "token guard ran after touching security"
[ ! -e "$WORK/artifacts/token-present" ] || fail "token guard left output directory"

reset_mock_state
ENV_OVERRIDES=(
	"DEVELOPER_ID_APPLICATION_P12_BASE64=$p12_b64"
	"DEVELOPER_ID_APPLICATION_P12_PASSWORD=$p12_password"
	"DEVELOPER_ID_PROVISIONING_PROFILE_BASE64=$profile_b64"
	"NOTARY_APPLE_ID=$notary_apple_id"
)
run_with_mocks bash "$SIGN" --repo "$sign_repo" --commit "$sign_sha" --release-tag v0.1.0 --output "$WORK/artifacts/missing-field"
assert_status 1 "sign.sh rejects missing MonoSecret field"
assert_contains "$OUTPUT" 'missing required MonoSecret scope build value NOTARY_APP_SPECIFIC_PASSWORD' "sign.sh missing field message"
for secret in "$p12_password" "$p12_b64" "$profile_b64" "$notary_apple_id"; do
	assert_not_contains "$OUTPUT" "$secret" "sign.sh missing field hides provided credential"
done
[ ! -e "$WORK/logs/security.log" ] || fail "missing credential failed after touching keychain"
[ ! -e "$WORK/artifacts/missing-field" ] || fail "missing credential left output directory"

reset_mock_state
run_sign "$sign_repo" "$sign_sha" "$WORK/artifacts/bad-base64" v0.1.0 \
	"DEVELOPER_ID_APPLICATION_P12_BASE64=not-valid-base64***"
assert_status 1 "sign.sh rejects invalid base64 p12"
assert_contains "$OUTPUT" 'DEVELOPER_ID_APPLICATION_P12_BASE64 is not valid base64' "sign.sh bad base64 message"
[ ! -e "$WORK/logs/security.log" ] || fail "bad base64 failed after touching keychain"
[ ! -e "$WORK/artifacts/bad-base64" ] || fail "bad base64 left output directory"
pass "sign.sh refuses token, missing fields and invalid base64 before touching the keychain"

# Signed flow negative checks: every failure cleans ephemeral state and output.
reset_mock_state
mkdir -p "$WORK/artifacts/preexisting"
run_sign "$sign_repo" "$sign_sha" "$WORK/artifacts/preexisting" v0.1.0
assert_status 1 "sign.sh rejects existing output directory"
assert_contains "$OUTPUT" 'output directory must not already exist' "sign.sh existing output message"
[ ! -e "$WORK/logs/security.log" ] || fail "existing output check ran after touching security"
rmdir "$WORK/artifacts/preexisting"

reset_mock_state
run_sign "$sign_repo" "$sign_sha" "$sign_repo/artifact-out" v0.1.0
assert_status 1 "sign.sh rejects output inside repository"
assert_contains "$OUTPUT" 'output directory must be outside the repository checkout' "sign.sh inside repo message"
[ ! -e "$sign_repo/artifact-out" ] || fail "sign.sh created output inside repository"
[ ! -e "$WORK/logs/security.log" ] || fail "inside repo check ran after touching security"

reset_mock_state
run_sign "$sign_repo" "$sign_sha" "$WORK/artifacts/tag-mismatch" v0.2.0
assert_status 1 "sign.sh rejects tag/version mismatch"
assert_contains "$OUTPUT" '--release-tag must be the stable tag v0.1.0' "sign.sh tag mismatch message"
[ ! -e "$WORK/logs/security.log" ] || fail "tag mismatch ran after touching security"

reset_mock_state
printf '\n# dirty\n' >>"$sign_repo/leptoskit.toml"
run_sign "$sign_repo" "$sign_sha" "$WORK/artifacts/dirty-tree" v0.1.0
assert_status 1 "sign.sh rejects dirty working tree"
assert_contains "$OUTPUT" 'working tree is not clean' "sign.sh dirty tree message"
git -C "$sign_repo" checkout -q HEAD -- leptoskit.toml
[ ! -e "$WORK/logs/security.log" ] || fail "dirty tree ran after touching security"

no_prepare_repo="$WORK/no-prepare-repo"
no_prepare_sha=$(make_fixture_repo "$no_prepare_repo")
reset_mock_state
run_sign "$no_prepare_repo" "$no_prepare_sha" "$WORK/artifacts/no-prepare" v0.1.0
assert_status 1 "sign.sh requires prepared artifacts"
assert_contains "$OUTPUT" 'prepared desktop app is missing; run build.sh --mode prepare before signing' "sign.sh missing prepare message"
[ ! -e "$WORK/logs/security.log" ] || fail "missing prepare check ran after touching security"

run_sign_failure() {
	local label=$1 expectation=$2 out_name=$3 expected_no_xcrun=$4
	shift 4
	reset_mock_state
	run_sign "$sign_repo" "$sign_sha" "$WORK/artifacts/$out_name" v0.1.0 "$@"
	assert_status 1 "$label"
	assert_contains "$OUTPUT" "$expectation" "$label message"
	[ ! -e "$WORK/artifacts/$out_name" ] || fail "$label left output directory"
	for secret in "$token_canary" "$p12_password" "$p12_b64" "$profile_b64" "$notary_apple_id" "$notary_password"; do
		assert_not_contains "$OUTPUT" "$secret" "$label hides credentials"
	done
	assert_not_contains "$OUTPUT" 'RAW-' "$label hides raw signing, package, notary or verification output"
	assert_not_contains "$OUTPUT" 'SECRET-IDENTIFIER' "$label hides signing certificate identifiers"
	[ ! -e "$WORK/logs/secret-leak.log" ] || fail "$label leaked credentials to helper environment"
	assert_cleanup_state
	assert_file_contains "$WORK/logs/security.log" 'delete-keychain' "$label deletes ephemeral keychain"
	if [ -n "$expected_no_xcrun" ]; then
		assert_no_log_line "$WORK/logs/xcrun.log" "$expected_no_xcrun" "$label"
	fi
}

run_sign_failure "no identity" 'p12 must contain exactly one Developer ID Application signing identity for team 3DM9TGDHP3 with its private key' fail-no-id 'notarytool submit' MOCK_NO_IDENTITY=1
run_sign_failure "Apple Development identity" 'p12 must contain exactly one Developer ID Application signing identity for team 3DM9TGDHP3 with its private key' fail-apple-dev 'notarytool submit' MOCK_APPLE_DEV_IDENTITY=1
run_sign_failure "wrong team identity" 'Developer ID Application identity does not belong to team 3DM9TGDHP3' fail-wrong-team 'notarytool submit' MOCK_WRONG_TEAM_IDENTITY=1
run_sign_failure "multiple identities" 'p12 must contain exactly one Developer ID Application signing identity for team 3DM9TGDHP3 with its private key' fail-multiple 'notarytool submit' MOCK_MULTIPLE_IDENTITIES=1
run_sign_failure "import failure" 'could not import the Developer ID Application certificate' fail-import 'notarytool submit' MOCK_IMPORT_FAIL=1
run_sign_failure "codesign signing failure" 'failed to sign the quant daemon CLI with Developer ID Application and hardened runtime' fail-codesign 'notarytool submit' MOCK_CODESIGN_SIGN_FAIL=1
run_sign_failure "pre-notary package verification failure" 'package-macos.sh release verification failed before notarization' fail-package 'notarytool submit' MOCK_CODESIGN_VERIFY_FAIL=1
run_sign_failure "notary rejection" 'notarization submission 11111111-2222-3333-4444-555555555555 was not accepted (status: Invalid)' fail-reject 'stapler staple' MOCK_NOTARY_REJECT=1
assert_file_contains "$WORK/logs/xcrun.log" 'notarytool log' "rejected notarization still retrieves log"
run_sign_failure "notary store credentials failure" 'could not store notarization credentials in the ephemeral keychain' fail-store 'notarytool submit' MOCK_NOTARY_STORE_FAIL=1
run_sign_failure "notary submit failure" 'notarytool submit failed or timed out' fail-submit 'stapler staple' MOCK_NOTARY_SUBMIT_FAIL=1
run_sign_failure "notary log failure" 'could not retrieve notarization log for submission 11111111-2222-3333-4444-555555555555' fail-log 'stapler staple' MOCK_NOTARY_LOG_FAIL=1
run_sign_failure "staple failure" 'could not staple the notarization ticket to Quant.app' fail-staple 'stapler validate' MOCK_STAPLE_FAIL=1
run_sign_failure "stapler validate failure" 'stapled notarization ticket did not validate' fail-validate '' MOCK_STAPLER_VALIDATE_FAIL=1
run_sign_failure "Gatekeeper failure" 'Gatekeeper assessment rejected the stapled Quant.app' fail-spctl '' MOCK_SPCTL_FAIL=1
pass "signed flow rejects identity, package, notarization, staple and Gatekeeper failures with clean teardown"

# ---------------------------------------------------------------------------
# verify.sh direct checks: unsigned bundle and accepted final artifact
# ---------------------------------------------------------------------------
reset_mock_state
ENV_OVERRIDES=()
run_with_mocks bash "$VERIFY" --mode unsigned \
	--repo "$sign_repo" \
	--app "$sign_repo/.leptoskit/macos/App.app" \
	--cli "$sign_repo/target/release/quant" \
	--version 0.1.0 --commit "$sign_sha"
assert_status 0 "verify.sh accepts prepared unsigned app and CLI"
assert_contains "$OUTPUT" 'Verified unsigned macOS bundle dev.leptoskit.quant 0.1.0 at '"$sign_sha"' (arm64)' "verify.sh unsigned output"

ENV_OVERRIDES=()
cp "$sign_repo/.leptoskit/macos/App.app/Contents/Info.plist" "$WORK/verify-app-plist.saved"
sed 's#<key>CFBundleVersion</key><string>7</string>#<key>CFBundleVersion</key><string>8</string>#' \
	"$sign_repo/.leptoskit/macos/App.app/Contents/Info.plist" >"$WORK/verify-app-plist.tmp"
cp "$WORK/verify-app-plist.tmp" "$sign_repo/.leptoskit/macos/App.app/Contents/Info.plist"
run_with_mocks bash "$VERIFY" --mode unsigned \
	--repo "$sign_repo" \
	--app "$sign_repo/.leptoskit/macos/App.app" \
	--cli "$sign_repo/target/release/quant" \
	--version 0.1.0 --commit "$sign_sha"
assert_status 1 "verify.sh unsigned rejects wrong build number"
assert_contains "$OUTPUT" 'CFBundleVersion' "verify.sh unsigned build mismatch message"
cp "$WORK/verify-app-plist.saved" "$sign_repo/.leptoskit/macos/App.app/Contents/Info.plist"

ENV_OVERRIDES=(MOCK_LIPO_ARCHS=x86_64)
run_with_mocks bash "$VERIFY" --mode unsigned \
	--repo "$sign_repo" \
	--app "$sign_repo/.leptoskit/macos/App.app" \
	--cli "$sign_repo/target/release/quant" \
	--version 0.1.0 --commit "$sign_sha"
assert_status 1 "verify.sh unsigned rejects non-arm64 app"
assert_contains "$OUTPUT" 'App must be Apple silicon arm64 only' "verify.sh unsigned arch message"
ENV_OVERRIDES=()
run_with_mocks bash "$VERIFY" --mode unsigned \
	--repo "$sign_repo" \
	--app "$sign_repo/.leptoskit/macos/App.app" \
	--cli "$sign_repo/target/release/quant" \
	--version 9.9.9 --commit "$sign_sha"
assert_status 1 "verify.sh unsigned rejects wrong version"
assert_contains "$OUTPUT" 'workspace.package.version' "verify.sh unsigned version message"
cp "$sign_repo/.leptoskit/macos/App.app/Contents/Info.plist" "$WORK/verify-version-plist.saved"
sed 's#<key>CFBundleShortVersionString</key><string>0.1.0</string>#<key>CFBundleShortVersionString</key><string>9.9.9</string>#' \
	"$sign_repo/.leptoskit/macos/App.app/Contents/Info.plist" >"$WORK/verify-version-plist.tmp"
cp "$WORK/verify-version-plist.tmp" "$sign_repo/.leptoskit/macos/App.app/Contents/Info.plist"
run_with_mocks bash "$VERIFY" --mode unsigned \
	--repo "$sign_repo" \
	--app "$sign_repo/.leptoskit/macos/App.app" \
	--cli "$sign_repo/target/release/quant" \
	--version 0.1.0 --commit "$sign_sha"
assert_status 1 "verify.sh unsigned rejects wrong bundle version"
assert_contains "$OUTPUT" 'CFBundleShortVersionString' "verify.sh unsigned bundle version message"
cp "$WORK/verify-version-plist.saved" "$sign_repo/.leptoskit/macos/App.app/Contents/Info.plist"
run_with_mocks bash "$VERIFY" --mode unsigned \
	--repo "$sign_repo" \
	--app "$sign_repo/.leptoskit/macos/App.app" \
	--cli "$sign_repo/target/release/quant" \
	--version $'0.1.0\nextra' --commit "$sign_sha"
assert_status 1 "verify.sh rejects multiline version"
assert_contains "$OUTPUT" 'must be a single line' "verify.sh multiline message"
pass "verify.sh accepts only arm64 unsigned bundles with matching metadata and single-line inputs"

# Fresh signed run for verify.sh release checks; reset_mock_state clears the
# mock ditto archive state, so keep it until these checks finish.
reset_mock_state
verify_out="$WORK/artifacts/verify-success"
run_sign "$sign_repo" "$sign_sha" "$verify_out" v0.1.0
assert_status 0 "signed run for verify.sh release checks"
ENV_OVERRIDES=()
run_with_mocks bash "$VERIFY" --mode release \
	--repo "$sign_repo" --artifact "$verify_out" --version 0.1.0 --commit "$sign_sha" --release-tag v0.1.0
assert_status 0 "verify.sh accepts final accepted artifact"
verify_sha=$(shasum -a 256 "$verify_out/Quant-macos-arm64.zip" | awk '{print $1}')
[ "$OUTPUT" = "Verified accepted macOS release ZIP SHA-256: $verify_sha" ] ||
	fail "verify.sh release output must print only the SHA256 safe evidence (got: $OUTPUT)"
assert_not_contains "$OUTPUT" "$sign_sha" "verify.sh release output does not print incidental identifiers"

ENV_OVERRIDES=(MOCK_STAPLER_VALIDATE_FAIL=1)
run_with_mocks bash "$VERIFY" --mode release \
	--repo "$sign_repo" --artifact "$verify_out" --version 0.1.0 --commit "$sign_sha" --release-tag v0.1.0
assert_status 1 "verify.sh release rejects unvalidated staple"
assert_contains "$OUTPUT" 'does not carry a valid stapled notarization ticket' "verify.sh release staple message"
assert_not_contains "$OUTPUT" 'RAW-' "verify.sh staple failure hides raw output"
ENV_OVERRIDES=(MOCK_SPCTL_FAIL=1)
run_with_mocks bash "$VERIFY" --mode release \
	--repo "$sign_repo" --artifact "$verify_out" --version 0.1.0 --commit "$sign_sha" --release-tag v0.1.0
assert_status 1 "verify.sh release rejects Gatekeeper failure"
assert_contains "$OUTPUT" 'Gatekeeper assessment rejected expanded Quant.app' "verify.sh release Gatekeeper message"
assert_not_contains "$OUTPUT" 'RAW-' "verify.sh Gatekeeper failure hides raw output"
ENV_OVERRIDES=(MOCK_CODESIGN_VERIFY_FAIL=1)
run_with_mocks bash "$VERIFY" --mode release \
	--repo "$sign_repo" --artifact "$verify_out" --version 0.1.0 --commit "$sign_sha" --release-tag v0.1.0
assert_status 1 "verify.sh release rejects nested signature failure"
assert_contains "$OUTPUT" 'failed nested code signature verification' "verify.sh release codesign message"
assert_not_contains "$OUTPUT" 'RAW-' "verify.sh codesign failure hides raw output"
ENV_OVERRIDES=()

bad_sha_dir="$WORK/artifacts/bad-sha"
rm -rf "$bad_sha_dir"
mkdir -p "$bad_sha_dir"
cp "$verify_out/Quant-macos-arm64.zip" "$bad_sha_dir/Quant-macos-arm64.zip"
printf '%064d  Quant-macos-arm64.zip\n' 0 >"$bad_sha_dir/Quant-macos-arm64.zip.sha256"
run_with_mocks bash "$VERIFY" --mode release \
	--repo "$sign_repo" --artifact "$bad_sha_dir" --version 0.1.0 --commit "$sign_sha" --release-tag v0.1.0
assert_status 1 "verify.sh release rejects SHA256 mismatch"
assert_contains "$OUTPUT" 'does not match' "verify.sh release SHA mismatch message"
rm -rf "$bad_sha_dir"
pass "verify.sh release verifies SHA256, stapled ticket, Gatekeeper and nested signatures on expanded ZIP"

printf 'all macOS store tests passed\n'
