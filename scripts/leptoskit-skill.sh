#!/bin/sh
# Install the leptoskit agent skill for the release this workspace pins.
#
#   scripts/leptoskit-skill.sh
#
# The skill ships inside the CLI, so the install is offline and matches the
# crates exactly. It is written to .claude/skills and .agents/skills, both
# ignored by git. Re-run after scripts/update-leptoskit.py moves the pin.
set -eu
cd "$(dirname "$0")/.."

version=$(sed -n 's/^leptoskit = { version = "=\([0-9][0-9.]*\)".*/\1/p' Cargo.toml | head -n 1)
if [ -z "$version" ]; then
	echo "Cargo.toml has no exact leptoskit version pin" >&2
	exit 1
fi
if ! command -v lk >/dev/null 2>&1; then
	echo "install the leptoskit $version CLI first (docs/desktop.md)" >&2
	exit 1
fi
installed=$(lk --version | awk '{print $NF}')
if [ "$installed" != "$version" ]; then
	echo "lk is $installed, but the workspace pins $version." >&2
	echo "Install the pin: cargo install --locked leptoskit_cli --version \"=$version\"" >&2
	exit 1
fi

exec lk skill install "$@"
