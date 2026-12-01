#!/bin/sh
set -eu

case ${1:-} in
    desktop|desktop-preview) target=$1 ;;
    *) echo "Usage: $0 {desktop|desktop-preview} [build options]" >&2; exit 2 ;;
esac
shift
cd "$(dirname "$0")/.."
export PATH="$PWD/platforms/macos:$PATH"
SDKROOT=${SDKROOT:-$(xcrun --sdk macosx --show-sdk-path)}
export SDKROOT
exec "${LEPTOSKIT:-leptoskit}" --app-target "$target" build "$@"
