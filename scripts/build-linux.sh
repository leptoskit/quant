#!/bin/sh
# Build the Quant window for Linux (GTK 4): `linux`, or `linux-preview` for
# the synthetic-data design preview. Needs GTK 4's development files
# (Debian and Ubuntu: `sudo apt install libgtk-4-dev`) and the leptoskit CLI
# built from the revision in Cargo.toml.
set -eu

case ${1:-} in
    linux|linux-preview) target=$1 ;;
    *) echo "Usage: $0 {linux|linux-preview} [build options]" >&2; exit 2 ;;
esac
shift
cd "$(dirname "$0")/.."
# The desktop frontend's build hook; it does nothing on Linux.
export PATH="$PWD/platforms/macos:$PATH"
exec "${LEPTOSKIT:-leptoskit}" --app-target "$target" build --platform linux "$@"
