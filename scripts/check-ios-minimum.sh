#!/usr/bin/env bash
set -euo pipefail

if [ "$#" -ne 4 ]; then
	echo "Usage: scripts/check-ios-minimum.sh SDK MINIMUM ARCHIVE EXECUTABLE" >&2
	exit 2
fi

minimum=$2
archive=$3
executable=$4
arch=$(xcrun lipo -archs "$archive")
case "$1:$arch" in
	iphoneos:arm64) platform=IOS; platform_id=2 ;;
	iphonesimulator:arm64|iphonesimulator:x86_64) platform=IOSSIMULATOR; platform_id=7 ;;
	*) echo "Unexpected archive architecture for $1: $arch" >&2; exit 1 ;;
esac

xcrun vtool -arch "$arch" -show-build "$executable" |
	awk -v platform="$platform" -v minimum="$minimum" '
		$1 == "platform" { actual_platform = $2 }
		$1 == "minos" { actual_minimum = $2 }
		END {
			if (actual_platform != platform || actual_minimum != minimum) {
				printf "Expected executable %s %s, got %s %s\n",
					platform, minimum, actual_platform, actual_minimum > "/dev/stderr"
				exit 1
			}
		}'

# otool walks the archive directly, including members with duplicate names.
xcrun otool -arch "$arch" -l "$archive" |
	awk -v platform="$platform" -v platform_id="$platform_id" -v arch="$arch" -v minimum="$minimum" '
		function version_code(version, parts) {
			split(version, parts, ".")
			return parts[1] * 65536 + parts[2] * 256 + parts[3]
		}
		function check_member() {
			if (!members) return
			if (actual_platform != platform_id || actual_minimum == "" ||
				version_code(actual_minimum) > version_code(minimum)) {
				if (++failures <= 5) {
					printf "%s platform %s minos %s\n",
						member, actual_platform, actual_minimum > "/dev/stderr"
				}
			}
		}
		/^[^[:space:]].*\):$/ {
			check_member()
			members++
			member = $0
			actual_platform = actual_minimum = ""
		}
		$1 == "cmd" { command = $2 }
		command == "LC_BUILD_VERSION" && $1 == "platform" { actual_platform = $2 }
		command == "LC_BUILD_VERSION" && $1 == "minos" { actual_minimum = $2 }
		command == "LC_VERSION_MIN_IPHONEOS" && $1 == "version" {
			# Older Mach-O objects distinguish device and simulator by architecture.
			actual_platform = arch == "x86_64" ? 7 : 2
			actual_minimum = $2
		}
		END {
			check_member()
			if (failures || !members) {
				printf "%d of %d objects failed the %s %s deployment check\n",
					failures, members, platform, minimum > "/dev/stderr"
				exit 1
			}
			printf "%s %s executable minos %s, all %d archive objects at or below %s\n",
				platform, arch, minimum, members, minimum
		}'
