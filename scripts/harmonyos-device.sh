#!/bin/sh
# Build and install Quant on a Huawei Watch or HarmonyOS phone via hdc.
#
#   scripts/harmonyos-device.sh doctor   # check OHOS_NDK_HOME, hvigorw, hdc
#   scripts/harmonyos-device.sh build    # build Huawei Watch HAP target
#   scripts/harmonyos-device.sh          # build and install via hdc
#   scripts/harmonyos-device.sh install /path/to/signed.hap
set -eu
cd "$(dirname "$0")/.."

cmd=${1:-run}
target=${QUANT_HARMONYOS_TARGET-harmonyos-watch}
# The pinned CLI assembles entry@default under the same host for both targets.
hap="platforms/harmonyos/entry/build/default/outputs/default/entry-default-signed.hap"

fail() {
	printf '%s\n' "$*" >&2
	exit 1
}

usage() {
	fail "Usage: $0 [doctor|build|install HAP|run]"
}

case "$target" in
	harmonyos) device_types='["phone","tablet"]' ;;
	harmonyos-watch) device_types='["wearable"]' ;;
	*) fail "Unknown HarmonyOS target '$target'. Use harmonyos or harmonyos-watch." ;;
esac

scratch=
lock=
cleanup() {
	if [ -n "$scratch" ]; then
		rm -rf "$scratch"
	fi
	if [ -n "$lock" ]; then
		if [ -f "$lock/previous.hap" ]; then
			[ ! -d "$hap" ] || fail "Previous HAP kept at $lock/previous.hap. Unexpected directory at $hap."
			mkdir -p "${hap%/*}"
			mv -f "$lock/previous.hap" "$hap"
		fi
		rmdir "$lock"
	fi
}
trap cleanup EXIT
trap 'exit 1' HUP INT TERM

lock_build() {
	mkdir -p .leptoskit
	mkdir .leptoskit/harmonyos-device.lock ||
		fail "Cannot lock the shared HarmonyOS build. Check for another build in this checkout."
	lock=.leptoskit/harmonyos-device.lock
}

prepare_install() {
	sign_tool=${HAP_SIGN_TOOL_JAR:-${DEVECO_SDK_HOME:+$DEVECO_SDK_HOME/default/openharmony/toolchains/lib/hap-sign-tool.jar}}
	[ -f "$sign_tool" ] || fail "Set HAP_SIGN_TOOL_JAR to DevEco's hap-sign-tool.jar to verify HAP signatures."
	for tool in unzip jq java hdc; do
		command -v "$tool" >/dev/null || fail "$tool is required to install a HarmonyOS HAP."
	done
	scratch=$(mktemp -d)
}

build_hap() {
	rustup target add wasm32-unknown-unknown aarch64-unknown-linux-ohos >/dev/null 2>&1 || true
	leptoskit --app-target "$target" build
}

verify_hap() {
	source_hap=$1
	case "$source_hap" in
		*.hap) ;;
		*) fail "Expected a .hap package: $source_hap" ;;
	esac
	[ -f "$source_hap" ] || fail "HAP does not exist: $source_hap"
	case "$source_hap" in
		/*) ;;
		*) source_hap="$PWD/$source_hap" ;;
	esac
	# Verify and send the same private copy, even if the original is replaced.
	package="$scratch/quant.hap"
	cp "$source_hap" "$package"
	if ! {
		entry=$(unzip -Z1 "$package" module.json 2>/dev/null) &&
			[ "$entry" = module.json ] &&
			manifest=$(unzip -p "$package" module.json 2>/dev/null)
	}; then
		fail "Expected one readable module.json in $source_hap"
	fi
	if ! printf '%s\n' "$manifest" | jq -es --argjson types "$device_types" '
		length == 1 and
		(.[0] | .app.bundleName == "dev.leptoskit.quant" and
		 .module.name == "entry" and .module.type == "entry" and
		 (.module.deviceTypes | sort) == $types)
	' >/dev/null; then
		fail "HAP is not the whelmo entry module for $target (deviceTypes $device_types): $source_hap"
	fi
	if ! java -jar "$sign_tool" verify-app -inFile "$package" \
		-outCertChain "$scratch/chain.cer" -outProfile "$scratch/profile.p7b" ||
		[ ! -s "$scratch/chain.cer" ] || [ ! -s "$scratch/profile.p7b" ]; then
		fail "HAP signature verification failed: $source_hap"
	fi
}

install_hap() {
	hdc ${QUANT_HDC_TARGET:+-t "$QUANT_HDC_TARGET"} install -r "$package"
}

case "$cmd" in
	doctor)
		echo "OHOS_NDK_HOME=${OHOS_NDK_HOME:-<unset>}"
		command -v hvigorw >/dev/null 2>&1 && command -v hvigorw || echo "hvigorw not on PATH"
		command -v hdc >/dev/null 2>&1 && hdc list targets || echo "hdc not on PATH"
		;;
	build)
		lock_build
		build_hap
		;;
	install)
		[ "$#" -eq 2 ] && [ -n "$2" ] || usage
		prepare_install
		verify_hap "$2"
		install_hap
		;;
	run)
		prepare_install
		lock_build
		# Require the build to create the signed output at its canonical path.
		if [ -e "$hap" ] || [ -L "$hap" ]; then
			[ -f "$hap" ] && [ ! -L "$hap" ] || fail "Expected a regular HAP file at $hap"
			mv "$hap" "$lock/previous.hap"
		fi
		build_hap
		[ -f "$hap" ] && [ ! -L "$hap" ] ||
			fail "Build produced no fresh signed HAP for $target at $hap. Check DevEco debug signing."
		verify_hap "$hap"
		rm -f "$lock/previous.hap"
		install_hap
		;;
	*)
		usage
		;;
esac
