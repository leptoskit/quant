#!/bin/sh
# Portable release metadata helpers for Bash and POSIX sh scripts.
# Source this file only; it holds no credentials, network calls or side effects.

# Print the positive integer `build` counter from a regular, non-symlink
# build.json file. Return non-zero unless it contains exactly one
# {"build": N} object.
read_build_number() {
	_rbn_file=${1:-}
	[ -n "$_rbn_file" ] || return 1
	[ -f "$_rbn_file" ] && [ ! -L "$_rbn_file" ] || return 1
	awk '
		BEGIN { found = 0; bad = 0 }
		{
			line = $0
			sub(/\r$/, "", line)
			if (line ~ /^[[:space:]]*$/) next
			if (found || line !~ /^[[:space:]]*\{[[:space:]]*"build"[[:space:]]*:[[:space:]]*[1-9][0-9]*[[:space:]]*\}[[:space:]]*$/) {
				bad = 1
				exit
			}
			sub(/^.*"build"[[:space:]]*:[[:space:]]*/, "", line)
			sub(/[[:space:]]*\}[[:space:]]*$/, "", line)
			build_number = line
			found = 1
		}
		END {
			if (bad || !found) exit 1
			print build_number
		}
	' "$_rbn_file"
}

# Print [workspace.package].version from Cargo.toml. Return non-zero when the
# regular file is missing or has no single-line quoted version value.
read_workspace_version() {
	_rwv_file=${1:-}
	[ -n "$_rwv_file" ] || return 1
	[ -f "$_rwv_file" ] && [ ! -L "$_rwv_file" ] || return 1
	awk -F '"' '
		/^\[workspace\.package\]$/ { in_workspace = 1; next }
		/^\[/ { in_workspace = 0 }
		in_workspace && $0 ~ /^[[:space:]]*version[[:space:]]*=/ {
			if ($0 !~ /^[[:space:]]*version[[:space:]]*=[[:space:]]*"[^"]*"/) exit 1
			value = $2
			if (value == "" || value ~ /[\r\n]/) exit 1
			print value
			found = 1
			exit
		}
		END { if (!found) exit 1 }
	' "$_rwv_file"
}

# Print the workspace version and require it to match the expected app version.
# Return 2 for a version mismatch and 1 when the workspace version is missing.
require_workspace_version() {
	_rqm_file=${1:-}
	_rqm_expected=${2:-}
	_rqm_version=$(read_workspace_version "$_rqm_file") || return 1
	[ -n "$_rqm_version" ] || return 1
	printf '%s\n' "$_rqm_version"
	[ "$_rqm_version" = "$_rqm_expected" ] || return 2
}
