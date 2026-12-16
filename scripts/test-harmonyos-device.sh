#!/bin/sh
# Exercise the helper with synthetic HAPs and no SDK or device.
set -eu
cd "$(dirname "$0")/.."
scratch=$(mktemp -d)
trap 'rm -rf "$scratch"' EXIT
trap 'exit 1' HUP INT TERM
mkdir -p "$scratch/scripts" "$scratch/bin" "$scratch/fixtures with spaces"
cp scripts/harmonyos-device.sh "$scratch/scripts/"
cd "$scratch"

export PATH="$scratch/bin:$PATH"
export HAP_SIGN_TOOL_JAR="$scratch/bin/mock-hap-sign-tool.jar"
unset QUANT_HARMONYOS_TARGET QUANT_HDC_TARGET
echo "Synthetic verifier placeholder" >"$HAP_SIGN_TOOL_JAR"

runner=./scripts/harmonyos-device.sh
export MOCK_OUTPUT=platforms/harmonyos/entry/build/default/outputs/default/entry-default-signed.hap
mkdir -p "${MOCK_OUTPUT%/*}"
cat >bin/rustup <<'EOF'
#!/bin/sh
exit 0
EOF
cat >bin/leptoskit <<'EOF'
#!/bin/sh
set -eu
printf '%s\n' "$@" >build.args
if [ -n "${MOCK_BUILD_HAP:-}" ]; then
	cp "$MOCK_BUILD_HAP" "${MOCK_BUILD_OUTPUT:-$MOCK_OUTPUT}"
fi
if [ "${MOCK_BUILD_STATUS:-0}" -ne 0 ]; then
	echo 'Mock build failed' >&2
fi
exit "${MOCK_BUILD_STATUS:-0}"
EOF
cat >bin/java <<'EOF'
#!/bin/sh
set -eu
[ "$#" -eq 9 ]
[ "$1" = -jar ] && [ "$2" = "$HAP_SIGN_TOOL_JAR" ] && [ "$3" = verify-app ]
[ "$4" = -inFile ] && [ "$6" = -outCertChain ] && [ "$8" = -outProfile ]
printf '%s\n' "$@" >verifier.args
case "${MOCK_VERIFY:-}" in
	no-exports) exit 0 ;;
esac
cmp -s "$5" "$MOCK_VERIFIED_HAP" || exit 1
printf 'mock certificate chain\n' >"$7"
printf 'mock profile\n' >"$9"
EOF
cat >bin/hdc <<'EOF'
#!/bin/sh
set -eu
printf '%s\n' "$@" >hdc.args
for package do :; done
cp "$package" installed.hap
EOF
chmod +x bin/rustup bin/leptoskit bin/java bin/hdc

fixture() {
	printf '%s\n' "$2" >module.json
	zip -q "$1" module.json
	rm module.json
}

watch='fixtures with spaces/watch.hap'
phone='fixtures with spaces/phone.hap'
mixed='fixtures with spaces/mixed.hap'
wrong_bundle='fixtures with spaces/other-app.hap'
malformed='fixtures with spaces/malformed.hap'
unsigned='fixtures with spaces/looks-signed.hap'
fixture "$watch" '{"app":{"bundleName":"dev.leptoskit.quant"},"module":{"name":"entry","type":"entry","deviceTypes":["wearable"]}}'
fixture "$phone" '{"app":{"bundleName":"dev.leptoskit.quant"},"module":{"name":"entry","type":"entry","deviceTypes":["tablet","phone"]}}'
fixture "$mixed" '{"app":{"bundleName":"dev.leptoskit.quant"},"module":{"name":"entry","type":"entry","deviceTypes":["wearable","phone","tablet"]}}'
fixture "$wrong_bundle" '{"app":{"bundleName":"dev.leptoskit.other"},"module":{"name":"entry","type":"entry","deviceTypes":["wearable"]}}'
fixture "$malformed" '{"module":'
fixture "$unsigned" '{"app":{"bundleName":"dev.leptoskit.quant"},"module":{"name":"entry","type":"entry","deviceTypes":["wearable"]},"fixture":"unsigned"}'
printf 'Invalid package\n' >invalid.hap

pass() {
	printf 'ok - %s\n' "$1"
}

reject() {
	description=$1
	expected_error=$2
	shift 2
	rm -f hdc.args verifier.args build.args
	if "$@" >output 2>&1; then
		cat output >&2
		printf 'Unexpected success: %s\n' "$*" >&2
		exit 1
	fi
	grep -F "$expected_error" output >/dev/null || {
		cat output >&2
		exit 1
	}
	[ ! -e hdc.args ] || {
		cat hdc.args >&2
		exit 1
	}
	pass "$description"
}

MOCK_BUILD_HAP="$watch" MOCK_VERIFIED_HAP="$watch" "$runner"
printf '%s\n' --app-target harmonyos-watch build | diff - build.args
cmp "$watch" installed.hap
pass 'default run builds and installs the watch HAP'

QUANT_HARMONYOS_TARGET=harmonyos QUANT_HDC_TARGET='phone id' \
	MOCK_BUILD_HAP="$phone" MOCK_VERIFIED_HAP="$phone" "$runner" run
printf '%s\n' --app-target harmonyos build | diff - build.args
printf '%s\n' -t 'phone id' install -r >expected.args
head -n 4 hdc.args | diff expected.args -
cmp "$phone" installed.hap
pass 'phone run selects the phone/tablet HAP and passes the device selector'

MOCK_VERIFIED_HAP="$watch" "$runner" install "$watch"
cmp "$watch" installed.hap
QUANT_HARMONYOS_TARGET=harmonyos MOCK_VERIFIED_HAP="$phone" "$runner" install "$scratch/$phone"
cmp "$phone" installed.hap
pass 'install accepts repository-relative and absolute paths with spaces'

reject 'unknown target never builds' 'Use harmonyos or harmonyos-watch.' \
	env QUANT_HARMONYOS_TARGET=wearos "$runner" run
[ ! -e build.args ]
reject 'install requires an explicit path' 'Usage:' "$runner" install
reject 'missing package' 'HAP does not exist' "$runner" install missing.hap
reject 'invalid archive' 'Expected one readable module.json' "$runner" install invalid.hap
reject 'phone package on watch target' 'HAP is not the whelmo entry module for harmonyos-watch' "$runner" install "$phone"
[ ! -e verifier.args ]
reject 'watch package on phone target' 'HAP is not the whelmo entry module for harmonyos (deviceTypes' \
	env QUANT_HARMONYOS_TARGET=harmonyos "$runner" install "$watch"
reject 'mixed device types' 'HAP is not the whelmo entry module' "$runner" install "$mixed"
reject 'other bundle' 'HAP is not the whelmo entry module' "$runner" install "$wrong_bundle"
reject 'malformed module JSON' 'HAP is not the whelmo entry module' "$runner" install "$malformed"
reject 'missing verifier' 'Set HAP_SIGN_TOOL_JAR' env HAP_SIGN_TOOL_JAR=missing.jar "$runner" install "$watch"
reject 'signed-looking file rejected by verifier' 'HAP signature verification failed' \
	env MOCK_VERIFIED_HAP="$watch" "$runner" install "$unsigned"
reject 'verifier exits zero without exports' 'HAP signature verification failed' \
	env MOCK_VERIFY=no-exports "$runner" install "$watch"

cp "$watch" "$MOCK_OUTPUT"
reject 'fresh wrong-target output' 'HAP is not the whelmo entry module' env MOCK_BUILD_HAP="$phone" "$runner" run
cmp "$watch" "$MOCK_OUTPUT"
touch -t 209901010000 "$MOCK_OUTPUT"
reject 'unchanged signed output with future mtime' 'Build produced no fresh signed HAP' \
	env MOCK_VERIFIED_HAP="$watch" "$runner" run
cmp "$watch" "$MOCK_OUTPUT"
rm "$MOCK_OUTPUT"
reject 'unsigned-only build output' 'Build produced no fresh signed HAP' env MOCK_BUILD_HAP="$watch" \
	MOCK_BUILD_OUTPUT="${MOCK_OUTPUT%/*}/entry-default-unsigned.hap" "$runner" run
reject 'missing build output' 'Build produced no fresh signed HAP' "$runner" run
reject 'failed build leaves a package' 'Mock build failed' env MOCK_BUILD_HAP="$watch" MOCK_BUILD_STATUS=37 "$runner" run
[ ! -d .leptoskit/harmonyos-device.lock ]
mkdir .leptoskit/harmonyos-device.lock
reject 'concurrent helper build' 'Cannot lock the shared HarmonyOS build' "$runner" run
[ ! -e build.args ] && [ -d .leptoskit/harmonyos-device.lock ]
