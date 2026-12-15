#!/usr/bin/env bash
# Create an isolated, secret-free export for a LeptosKit Cloud production deploy.
#
# The export comes from `git archive` at one immutable commit, so local edits,
# untracked files, ignored files, and credentials never enter the Cloud build
# context.
#
#   website: copies deploy/landing/Dockerfile to the root Dockerfile and removes
#            the root [db] table from the exported leptoskit.toml.
#   relay:   verifies the root Dockerfile is a byte-for-byte copy of
#            deploy/relay/Dockerfile and leaves the root SQLite manifest intact.
set -euo pipefail

fail() {
	printf 'package-cloud-release: %s\n' "$*" >&2
	exit 1
}

usage() {
	printf 'usage: %s <website|relay> <revision> <destination> [--repo <repo>]\n' "$0" >&2
	exit 64
}

[ "$#" -ge 3 ] || usage
target=$1
revision=$2
destination=$3
shift 3
repo=$PWD
while [ "$#" -gt 0 ]; do
	case "$1" in
	--repo)
		[ "$#" -ge 2 ] || usage
		repo=$2
		shift 2
		;;
	*) usage ;;
	esac
done

case "$target" in
website | relay) ;;
*) fail "unknown target: $target" ;;
esac

commit=$(git -C "$repo" rev-parse --verify "${revision}^{commit}" 2>&1) ||
	fail "could not resolve commit '$revision' in $repo: $commit"

if [ -e "$destination" ] || [ -L "$destination" ]; then
	if [ ! -d "$destination" ] || [ -L "$destination" ]; then
		fail "destination already exists and is not a directory: $destination"
	fi
	if [ -n "$(find "$destination" -mindepth 1 -maxdepth 1 -print -quit)" ]; then
		fail "destination already exists and is not empty: $destination"
	fi
else
	mkdir -p "$destination" || fail "could not create destination: $destination"
fi

if ! git -C "$repo" archive --format=tar "$commit" | tar -xf - -C "$destination"; then
	fail "could not export commit $commit with git archive"
fi

config="$destination/leptoskit.toml"
[ -f "$config" ] || fail "leptoskit.toml is missing from the export"

remove_root_table() {
	local file=$1 table=$2 tmp status
	tmp="${file}.tmp.$$"
	if awk -v table="$table" '
		{
			line = $0
			if (line ~ /^[[:space:]]*\[/) {
				name = line
				sub(/^[[:space:]]*\[+/, "", name)
				sub(/\].*$/, "", name)
				gsub(/^[[:space:]]+|[[:space:]]+$/, "", name)
				gsub(/["\047]/, "", name)
				if (name == table || index(name, table ".") == 1) {
					buffer = ""
					skip = 1
					removed = 1
					next
				}
				if (buffer != "") {
					printf "%s", buffer
					buffer = ""
				}
				skip = 0
			}
			if (skip) next
			if (line ~ /^[[:space:]]*(#.*)?$/) {
				buffer = buffer line "\n"
				next
			}
			if (buffer != "") {
				printf "%s", buffer
				buffer = ""
			}
			print line
		}
		END {
			if (buffer != "") printf "%s", buffer
			if (!removed) exit 42
		}
	' "$file" >"$tmp"; then
		mv "$tmp" "$file"
	else
		status=$?
		rm -f "$tmp"
		if [ "$status" -eq 42 ]; then
			fail "leptoskit.toml has no root [$table] table to remove"
		fi
		fail "could not rewrite leptoskit.toml"
	fi
}

validate_website() {
	local file=$1
	if grep -Eq '^[[:space:]]*\[db([.]|\])' "$file"; then
		fail "website export still defines a root [db] table"
	fi
	if grep -Eq '^[[:space:]]*\[services([.]|\])' "$file"; then
		fail "website export must not define root services"
	fi
	if ! grep -Eq '^[[:space:]]*\[targets\.landing\][[:space:]]*(#.*)?$' "$file"; then
		fail "leptoskit.toml has no [targets.landing] table"
	fi
	if grep -Eq '^[[:space:]]*\[targets\.landing\.(db|services)([.]|\])' "$file"; then
		fail "landing target must not define a database or services"
	fi
	if awk '
		{
			line = $0
			if (line ~ /^[[:space:]]*\[/) {
				name = line
				sub(/^[[:space:]]*\[+/, "", name)
				sub(/\].*$/, "", name)
				gsub(/^[[:space:]]+|[[:space:]]+$/, "", name)
				gsub(/["\047]/, "", name)
				section = name
				next
			}
			if (section == "targets.landing" && line ~ /^[[:space:]]*(db|services)[[:space:]]*=/) {
				bad = 1
			}
		}
		END { exit bad ? 7 : 0 }
	' "$file"; then
		return 0
	else
		status=$?
		if [ "$status" -eq 7 ]; then
			fail "landing target must not define a database or services"
		fi
		fail "could not validate leptoskit.toml"
	fi
}

validate_relay() {
	local file=$1 status
	if awk '
		function trim(s) {
			sub(/^[[:space:]]+/, "", s)
			sub(/[[:space:]]+$/, "", s)
			return s
		}
		function scalar(s) {
			sub(/[[:space:]]*#.*$/, "", s)
			s = trim(s)
			if (s ~ /^".*"$/) {
				sub(/^"/, "", s)
				sub(/"$/, "", s)
			}
			return s
		}
		function check(section, key, want, message) {
			id = section SUBSEP key
			if (!seen[id] || val[id] != want) {
				print message > "/dev/stderr"
				bad = 1
			}
		}
		BEGIN { bad = 0 }
		{
			line = $0
			trimmed = trim(line)
			if (trimmed == "" || trimmed ~ /^#/) next
			if (trimmed ~ /^\[/) {
				name = trimmed
				sub(/^\[+/, "", name)
				sub(/\].*$/, "", name)
				section = scalar(name)
				next
			}
			eq = index(trimmed, "=")
			if (eq > 0 && section != "") {
				key = trimmed
				sub(/[[:space:]]*=.*$/, "", key)
				key = trim(key)
				raw = substr(trimmed, eq + 1)
				id = section SUBSEP key
				seen[id] = 1
				val[id] = scalar(raw)
			}
		}
		END {
			if (!seen["db" SUBSEP "dialect"] && !seen["db" SUBSEP "crate"] && !seen["db" SUBSEP "migrations"]) {
				print "relay export must retain a root SQLite [db] table" > "/dev/stderr"
				bad = 1
			}
			check("db", "dialect", "sqlite", "relay export must retain a root SQLite [db] table")
			check("db", "crate", "relay_db", "relay export root [db] must name relay_db migrations")
			if (!seen["db" SUBSEP "migrations"] || val["db" SUBSEP "migrations"] == "") {
				print "relay export root [db] must name relay_db migrations" > "/dev/stderr"
				bad = 1
			}
			check("cloud.environments.production", "min", "1", "relay production environment must remain one always-on replica")
			check("cloud.environments.production", "max", "1", "relay production environment must remain one always-on replica")
			check("cloud.environments.production", "sleep", "never", "relay production environment must remain one always-on replica")
			exit bad ? 1 : 0
		}
	' "$file"; then
		return 0
	else
		status=$?
		if [ "$status" -ne 1 ]; then
			fail "could not validate leptoskit.toml"
		fi
		fail "relay manifest validation failed"
	fi
}

if [ "$target" = website ]; then
	landing_dockerfile="$destination/deploy/landing/Dockerfile"
	[ -f "$landing_dockerfile" ] || fail "deploy/landing/Dockerfile is missing"
	cp "$landing_dockerfile" "$destination/Dockerfile" ||
		fail "could not copy deploy/landing/Dockerfile to the export root"
	remove_root_table "$config" db
	validate_website "$config"
else
	root_dockerfile="$destination/Dockerfile"
	relay_dockerfile="$destination/deploy/relay/Dockerfile"
	if [ ! -f "$root_dockerfile" ] || [ ! -f "$relay_dockerfile" ]; then
		fail "relay root Dockerfile or deploy/relay/Dockerfile is missing"
	fi
	if ! cmp -s "$root_dockerfile" "$relay_dockerfile"; then
		fail "root Dockerfile must be a byte-for-byte copy of deploy/relay/Dockerfile"
	fi
	validate_relay "$config"
fi

printf 'Packaged %s export of %s in %s\n' "$target" "$commit" "$destination"
