#!/bin/sh
# Install the leptoskit agent skill at the commit this workspace pins.
#
#   scripts/leptoskit-skill.sh
#
# The skill is fetched from the pinned SDK and written to .claude/skills and
# .agents/skills, both ignored by git. Re-run after
# scripts/update-leptoskit.py moves the pin.
set -eu
cd "$(dirname "$0")/.."

rev=$(sed -n 's/^leptoskit = .*rev = "\([0-9a-f]\{40\}\)".*/\1/p' Cargo.toml | head -n 1)
if [ -z "$rev" ]; then
	echo "Cargo.toml has no pinned leptoskit revision" >&2
	exit 1
fi
if ! command -v lk >/dev/null 2>&1; then
	echo "install the leptoskit CLI from the pinned revision first (docs/desktop.md)" >&2
	exit 1
fi

exec lk skill install --ref "$rev"
