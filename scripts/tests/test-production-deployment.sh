#!/usr/bin/env bash
# Offline tests for the production Cloud deployment workflow and packaging.
# No network calls, real Cloud deploys, builds, or secrets are used.
set -euo pipefail

ROOT=$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)
WORKFLOW="$ROOT/.github/workflows/production.yml"
PLAN="$ROOT/docs/deployment-plan.md"
PACKAGE="$ROOT/scripts/package-cloud-release.sh"
INSTALL="$ROOT/scripts/install-leptoskit-cli.sh"
CANARY='CANARY-UNTRACKED-SECRET-DO-NOT-PACK'
TOKEN='CANARY-CLOUD-DEPLOY-TOKEN'
WORK=$(mktemp -d)
trap 'rm -rf "$WORK"' EXIT

fail() {
	printf 'FAIL: %s\n' "$*" >&2
	exit 1
}

pass() {
	printf 'ok - %s\n' "$*"
}

assert_status() {
	[ "$STATUS" -eq "$1" ] || fail "$2 (status $STATUS, output: $OUTPUT)"
}

assert_contains() {
	case "$1" in
	*"$2"*) ;;
	*) fail "$3 (missing '$2')" ;;
	esac
}

assert_not_contains() {
	case "$1" in
	*"$2"*) fail "$3 (found '$2')" ;;
	*) ;;
	esac
}

assert_file_eq() {
	cmp -s "$1" "$2" || fail "$3 ($1 differs from $2)"
}

assert_file_contains() {
	grep -Fq -- "$2" "$1" || fail "$3 ($1 missing '$2')"
}

assert_file_not_contains() {
	if grep -Fq -- "$2" "$1"; then
		fail "$3 ($1 contains '$2')"
	fi
}

assert_file_not_matches() {
	if grep -Eq -- "$2" "$1"; then
		fail "$3 ($1 matches '$2')"
	fi
}

assert_tree_lacks() {
	if grep -R -Fq -- "$2" "$1" 2>/dev/null; then
		fail "$3 ($1 contains '$2')"
	fi
}

LEPTOSKIT_TOML=$(cat <<'EOF'
schema_version = 0

[app]
name = "quant"

# The root table reaches `lk cloud`; named targets set their own database.
[db]
dialect = "sqlite"
crate = "relay_db"
migrations = "crates/relay_db/migrations"
url_env = "DATABASE_URL"

[cloud.environments.production]
size = "xs"
min = 1
max = 1
sleep = "never"

[targets.landing]
platform = "web"

[targets.relay]
platform = "server"

[targets.relay.db]
dialect = "sqlite"
crate = "relay_db"
migrations = "crates/relay_db/migrations"
url_env = "DATABASE_URL"
EOF
)
LEPTOSKIT_TOML+=$'\n'
LANDING_DOCKERFILE=$'# syntax=docker/dockerfile:1\nFROM scratch AS landing\n'
RELAY_DOCKERFILE=$'# syntax=docker/dockerfile:1\nFROM scratch AS relay\n'

make_repo() {
	local repo=$1 config=$2 root_dockerfile=${3:-$RELAY_DOCKERFILE}
	mkdir -p "$repo/deploy/landing" "$repo/deploy/relay" "$repo/assets"
	git -C "$repo" init -q
	git -C "$repo" config user.name 'Quant Test'
	git -C "$repo" config user.email 'test@localhost'
	printf '%s' "$config" >"$repo/leptoskit.toml"
	printf '%s' "$LANDING_DOCKERFILE" >"$repo/deploy/landing/Dockerfile"
	printf '%s' "$RELAY_DOCKERFILE" >"$repo/deploy/relay/Dockerfile"
	printf '%s' "$root_dockerfile" >"$repo/Dockerfile"
	printf 'tracked asset\n' >"$repo/assets/logo.txt"
	printf '.env\n*.sqlite3\n' >"$repo/.gitignore"
	git -C "$repo" add -A
	git -C "$repo" commit -q -m fixture
}

run_package() {
	local repo=$1 target=$2 revision=$3 destination=$4
	set +e
	OUTPUT=$("$PACKAGE" "$target" "$revision" "$destination" --repo "$repo" 2>&1)
	STATUS=$?
	set -e
}

extract_step_run() {
	local step=$1
	awk -v step="$step" '
		$0 == "      - name: " step { found = 1; next }
		found && /^        run: \|$/ { inrun = 1; next }
		inrun {
			if ($0 ~ /^          /) { sub(/^          /, "", $0); print; next }
			if ($0 ~ /^[[:space:]]*$/) { print; next }
			exit
		}
		found && /^      - name: / { exit }
	' "$WORKFLOW"
}

make_mock_lk() {
	local bin=$1
	mkdir -p "$bin"
	cat >"$bin/lk" <<'MOCK'
#!/usr/bin/env bash
set -euo pipefail
printf '%s\n' "$*" >>"${LK_ARGV_LOG:?}"
case "${1:-} ${2:-}" in
	"cloud deployments")
		if [ "${LK_DEPLOYMENTS_FAIL:-0}" = 1 ]; then
			printf '%s\n' "${LK_DEPLOYMENTS_JSON-[]}"
			printf '%s\n' "${LK_DEPLOYMENTS_JSON-[]}" >&2
			exit 1
		fi
		printf '%s\n' "${LK_DEPLOYMENTS_JSON-[]}"
		;;
	"cloud deploy")
		printf '%s' "${LEPTOSKIT_CLOUD_TOKEN:-}" >"${LK_TOKEN_LOG:?}"
		printf '%s\n' "$PWD" >"${LK_PWD_LOG:?}"
		;;
	*)
		printf 'unexpected mock lk invocation: %s\n' "$*" >&2
		exit 1
		;;
esac
MOCK
	chmod +x "$bin/lk"
}

run_deploy_step() {
	local target=$1 step=$2 repo=$3 export_dir=$4 json=$5 base=$6 failure=${7:-0}
	local script argv_log="$base/$target.argv" token_log="$base/$target.token" pwd_log="$base/$target.pwd"
	script=$(extract_step_run "$step")
	[ -n "$script" ] || fail "could not extract run block for $step"
	: >"$argv_log"
	rm -f "$token_log" "$pwd_log"
	set +e
	OUTPUT=$(
		cd "$repo" &&
			PATH="$base/bin:$PATH" \
				LK_DEPLOYMENTS_JSON="$json" \
				LK_DEPLOYMENTS_FAIL="$failure" \
				LK_ARGV_LOG="$argv_log" \
				LK_TOKEN_LOG="$token_log" \
				LK_PWD_LOG="$pwd_log" \
				LEPTOSKIT_CLOUD_TOKEN="$TOKEN" \
				RELEASE_DIR="$export_dir" \
				bash -euo pipefail -c "$script" 2>&1
	)
	STATUS=$?
	set -e
}

assert_deploy_rejected() {
	local target=$1 step=$2 repo=$3 export_dir=$4 base=$5 query=$6 json=$7 label=$8 expected=$9 failure=${10:-0}
	run_deploy_step "$target" "$step" "$repo" "$export_dir" "$json" "$base" "$failure"
	[ "$STATUS" -ne 0 ] || fail "$target deploy accepted $label"
	assert_contains "$OUTPUT" "$expected" "$target rejection message for $label"
	assert_not_contains "$OUTPUT" "$CANARY" "$target rejection echoed raw response for $label"
	assert_not_contains "$OUTPUT" "987654321" "$target rejection echoed arbitrary field for $label"
	[ "$(wc -l <"$base/$target.argv" | tr -d ' ')" -eq 1 ] || fail "$target rejection $label still called deploy"
	assert_file_contains "$base/$target.argv" "$query" "$target rejection query for $label"
	assert_file_not_matches "$base/$target.argv" '^cloud deploy ' "$target rejection submit for $label"
	[ ! -e "$base/$target.token" ] || fail "$target rejection $label still submitted"
}

# Website export: isolated, database-free, and rejects invalid manifests.
base="$WORK/website"
mkdir -p "$base"
repo="$base/repo"
make_repo "$repo" "$LEPTOSKIT_TOML"
printf '# dirty local edit\n' >>"$repo/deploy/landing/Dockerfile"
printf 'SECRET=%s\n' "$CANARY" >"$repo/.env"
printf '{"secret":"%s"}\n' "$CANARY" >"$repo/vault.json"
printf '%s\n' "$CANARY" >"$repo/relay.sqlite3"
printf '%s\n' "$CANARY" >"$repo/untracked.txt"
destination="$base/export"
run_package "$repo" website HEAD "$destination"
assert_status 0 "website export"
assert_not_contains "$OUTPUT" "$CANARY" "website export output"
[ ! -e "$destination/.git" ] || fail "website export contains .git"
git -C "$repo" show HEAD:deploy/landing/Dockerfile >"$base/expected-landing"
assert_file_eq "$destination/Dockerfile" "$base/expected-landing" "website root Dockerfile"
assert_file_not_matches "$destination/leptoskit.toml" '^\[db\]$' "website root [db] removal"
assert_file_contains "$destination/leptoskit.toml" '[targets.landing]' "website landing target"
assert_file_contains "$destination/leptoskit.toml" '[targets.relay.db]' "website relay target db"
assert_file_contains "$destination/leptoskit.toml" 'sleep = "never"' "website production sleep"
assert_tree_lacks "$destination" "$CANARY" "website export"
pass "website export is isolated and database-free"

base="$WORK/website-services"
mkdir -p "$base"
repo="$base/repo"
make_repo "$repo" "${LEPTOSKIT_TOML}"$'\n[services.demo]\n'
run_package "$repo" website HEAD "$base/export"
[ "$STATUS" -ne 0 ] || fail "website accepted root services"
assert_contains "$OUTPUT" "services" "website services rejection"

base="$WORK/website-landing-db"
mkdir -p "$base"
repo="$base/repo"
make_repo "$repo" "${LEPTOSKIT_TOML}"$'\n[targets.landing.db]\ndialect = "sqlite"\ncrate = "relay_db"\nmigrations = "crates/relay_db/migrations"\n'
run_package "$repo" website HEAD "$base/export"
[ "$STATUS" -ne 0 ] || fail "website accepted landing database"
assert_contains "$OUTPUT" "landing target" "website landing database rejection"

base="$WORK/nonempty"
mkdir -p "$base"
repo="$base/repo"
make_repo "$repo" "$LEPTOSKIT_TOML"
destination="$base/export"
mkdir -p "$destination"
printf 'keep\n' >"$destination/existing.txt"
run_package "$repo" website HEAD "$destination"
[ "$STATUS" -ne 0 ] || fail "packaging overwrote non-empty destination"
assert_contains "$OUTPUT" "not empty" "non-empty destination rejection"
pass "packaging rejects invalid website manifests and non-empty destinations"

# Relay export: root Dockerfile, root SQLite, always-on production replica.
base="$WORK/relay"
mkdir -p "$base"
repo="$base/repo"
make_repo "$repo" "$LEPTOSKIT_TOML"
printf 'SECRET=%s\n' "$CANARY" >"$repo/.env"
destination="$base/export"
run_package "$repo" relay HEAD "$destination"
assert_status 0 "relay export"
assert_not_contains "$OUTPUT" "$CANARY" "relay export output"
assert_file_eq "$destination/Dockerfile" "$base/repo/Dockerfile" "relay root Dockerfile"
assert_file_eq "$destination/Dockerfile" "$destination/deploy/relay/Dockerfile" "relay Dockerfile copy"
git -C "$repo" show HEAD:leptoskit.toml >"$base/expected-config"
assert_file_eq "$destination/leptoskit.toml" "$base/expected-config" "relay manifest retention"
assert_file_contains "$destination/leptoskit.toml" 'dialect = "sqlite"' "relay SQLite dialect"
assert_file_contains "$destination/leptoskit.toml" 'crate = "relay_db"' "relay database crate"
assert_file_contains "$destination/leptoskit.toml" 'migrations = "crates/relay_db/migrations"' "relay migrations"
assert_file_contains "$destination/leptoskit.toml" 'min = 1' "relay min replica"
assert_file_contains "$destination/leptoskit.toml" 'max = 1' "relay max replica"
assert_file_contains "$destination/leptoskit.toml" 'sleep = "never"' "relay sleep never"
assert_tree_lacks "$destination" "$CANARY" "relay export"
pass "relay export retains root Dockerfile, SQLite, and one always-on replica"

base="$WORK/relay-drift"
mkdir -p "$base"
repo="$base/repo"
make_repo "$repo" "$LEPTOSKIT_TOML" "$LANDING_DOCKERFILE"
run_package "$repo" relay HEAD "$base/export"
[ "$STATUS" -ne 0 ] || fail "relay accepted drifted root Dockerfile"
assert_contains "$OUTPUT" "deploy/relay/Dockerfile" "relay Dockerfile drift rejection"

base="$WORK/relay-sleep"
mkdir -p "$base"
repo="$base/repo"
config=$(printf '%s' "$LEPTOSKIT_TOML" | sed 's/sleep = "never"/sleep = "auto"/')
make_repo "$repo" "$config"
run_package "$repo" relay HEAD "$base/export"
[ "$STATUS" -ne 0 ] || fail "relay accepted non-always-on production"
assert_contains "$OUTPUT" "always-on" "relay always-on rejection"
pass "relay export rejects drifted Dockerfile and non-always-on production"

# Mocked deploy steps: expected argv, token placement, and concurrency guard.
base="$WORK/deploy"
mkdir -p "$base"
repo="$base/repo"
make_repo "$repo" "$LEPTOSKIT_TOML"
run_package "$repo" website HEAD "$base/website-export"
assert_status 0 "website fixture export"
run_package "$repo" relay HEAD "$base/relay-export"
assert_status 0 "relay fixture export"
make_mock_lk "$base/bin"

website_query='cloud deployments --project quant --environment production --url https://cloud.leptoskit.dev --json --limit 100'
website_deploy='cloud deploy --project quant --app-target landing --environment production --url https://cloud.leptoskit.dev'
relay_query='cloud deployments --project quant-relay --environment production --url https://cloud.leptoskit.dev --json --limit 100'
relay_deploy='cloud deploy --project quant-relay --environment production --url https://cloud.leptoskit.dev'

for target in website relay; do
	if [ "$target" = website ]; then
		step='Deploy website to LeptosKit Cloud'
		query=$website_query
		deploy=$website_deploy
	else
		step='Deploy relay to LeptosKit Cloud'
		query=$relay_query
		deploy=$relay_deploy
	fi
	run_deploy_step "$target" "$step" "$repo" "$base/$target-export" '[]' "$base"
	assert_status 0 "$target mocked deploy"
	[ "$(wc -l <"$base/$target.argv" | tr -d ' ')" -eq 2 ] || fail "$target deploy made unexpected lk calls"
	assert_file_contains "$base/$target.argv" "$query" "$target deployment guard query"
	assert_file_contains "$base/$target.argv" "$deploy" "$target deploy command"
	[ "$(cat "$base/$target.token")" = "$TOKEN" ] || fail "$target deploy did not receive project token"
	[ "$(cat "$base/$target.pwd")" = "$(cd "$base/$target-export" && pwd)" ] || fail "$target deploy ran outside export"
	assert_not_contains "$(cat "$base/$target.argv")" "$TOKEN" "$target argv"
	assert_not_contains "$OUTPUT" "$TOKEN" "$target output"
	assert_tree_lacks "$base/$target-export" "$TOKEN" "$target export"
done
pass "both isolated exports deploy with mocked lk and expected argv/token placement"

for target in website relay; do
	if [ "$target" = website ]; then
		step='Deploy website to LeptosKit Cloud'
		query=$website_query
		deploy=$website_deploy
		project=quant
	else
		step='Deploy relay to LeptosKit Cloud'
		query=$relay_query
		deploy=$relay_deploy
		project=quant-relay
	fi

	# Every exact LK 0.5.1 terminal state is accepted; extra response fields
	# are ignored and never echoed.
	terminal_json=$(printf '[{"id":"%s","project":"%s","number":4,"state":{"state":"live"},"unknown":"%s"},{"id":"%s","project":"%s","number":3,"state":{"state":"superseded"},"unknown":"%s"},{"id":"%s","project":"%s","number":2,"state":{"state":"failed","stage":"building","blocker":"build_failed"},"unknown":"%s"},{"id":"%s","project":"%s","number":1,"state":{"state":"cancelled"},"unknown":"%s"}]' "$CANARY" "$project" "$CANARY" "$CANARY" "$project" "$CANARY" "$CANARY" "$project" "$CANARY" "$CANARY" "$project" "$CANARY")
	run_deploy_step "$target" "$step" "$repo" "$base/$target-export" "$terminal_json" "$base"
	assert_status 0 "$target terminal deployments allow deploy"
	[ "$(wc -l <"$base/$target.argv" | tr -d ' ')" -eq 2 ] || fail "$target terminal deploy made unexpected lk calls"
	assert_file_contains "$base/$target.argv" "$query" "$target terminal deployment query"
	assert_file_contains "$base/$target.argv" "$deploy" "$target terminal deploy command"
	[ "$(cat "$base/$target.token")" = "$TOKEN" ] || fail "$target terminal deploy did not receive project token"
	assert_not_contains "$OUTPUT" "$CANARY" "$target terminal output"
	assert_not_contains "$OUTPUT" "blocker" "$target terminal arbitrary field"
	assert_not_contains "$OUTPUT" "build_failed" "$target terminal arbitrary field"

	validation_error='failed terminal-state validation'
	for state in queued building migrating rolling_out; do
		json=$(printf '[{"id":"%s","project":"%s","number":987654321,"state":{"state":"%s"},"extra":"%s"}]' "$CANARY" "$project" "$state" "$CANARY")
		assert_deploy_rejected "$target" "$step" "$repo" "$base/$target-export" "$base" "$query" "$json" "active state $state" "$validation_error"
		assert_not_contains "$OUTPUT" "$state" "$target rejection echoed active state $state"
	done
	for state in paused mystery LIVE canceled; do
		json=$(printf '[{"id":"%s","project":"%s","number":987654321,"state":{"state":"%s"},"extra":"%s"}]' "$CANARY" "$project" "$state" "$CANARY")
		assert_deploy_rejected "$target" "$step" "$repo" "$base/$target-export" "$base" "$query" "$json" "unknown state $state" "$validation_error"
		assert_not_contains "$OUTPUT" "$state" "$target rejection echoed unknown state $state"
	done

	missing_state=$(printf '[{"id":"%s","number":987654321}]' "$CANARY")
	assert_deploy_rejected "$target" "$step" "$repo" "$base/$target-export" "$base" "$query" "$missing_state" "missing state object" "$validation_error"
	missing_state_value=$(printf '[{"id":"%s","number":987654321,"state":{}}]' "$CANARY")
	assert_deploy_rejected "$target" "$step" "$repo" "$base/$target-export" "$base" "$query" "$missing_state_value" "missing state value" "$validation_error"
	null_state_value=$(printf '[{"id":"%s","number":987654321,"state":{"state":null}}]' "$CANARY")
	assert_deploy_rejected "$target" "$step" "$repo" "$base/$target-export" "$base" "$query" "$null_state_value" "null state value" "$validation_error"
	non_object_state=$(printf '[{"id":"%s","number":987654321,"state":"live"}]' "$CANARY")
	assert_deploy_rejected "$target" "$step" "$repo" "$base/$target-export" "$base" "$query" "$non_object_state" "non-object state" "$validation_error"
	mixed_active=$(printf '[{"id":"%s","number":987654321,"state":{"state":"live"}},{"id":"%s","number":987654321,"state":{"state":"queued"}}]' "$CANARY" "$CANARY")
	assert_deploy_rejected "$target" "$step" "$repo" "$base/$target-export" "$base" "$query" "$mixed_active" "mixed terminal and active states" "$validation_error"
	mixed_missing=$(printf '[{"id":"%s","number":987654321,"state":{"state":"live"}},{"id":"%s","number":987654321}]' "$CANARY" "$CANARY")
	assert_deploy_rejected "$target" "$step" "$repo" "$base/$target-export" "$base" "$query" "$mixed_missing" "mixed terminal and missing states" "$validation_error"

	non_array=$(printf '{"id":"%s","number":987654321}' "$CANARY")
	assert_deploy_rejected "$target" "$step" "$repo" "$base/$target-export" "$base" "$query" "$non_array" "non-array response" "$validation_error"
	assert_deploy_rejected "$target" "$step" "$repo" "$base/$target-export" "$base" "$query" 'null' "null response" "$validation_error"
	assert_deploy_rejected "$target" "$step" "$repo" "$base/$target-export" "$base" "$query" '' "empty response" "$validation_error"
	malformed=$(printf '{"id":"%s","number":987654321' "$CANARY")
	assert_deploy_rejected "$target" "$step" "$repo" "$base/$target-export" "$base" "$query" "$malformed" "malformed JSON" "$validation_error"
	multiple=$(printf '[]\n[{"id":"%s","number":987654321,"state":{"state":"live"}}]' "$CANARY")
	assert_deploy_rejected "$target" "$step" "$repo" "$base/$target-export" "$base" "$query" "$multiple" "multiple JSON responses" "$validation_error"
	command_error=$(printf '{"id":"%s","number":987654321}' "$CANARY")
	assert_deploy_rejected "$target" "$step" "$repo" "$base/$target-export" "$base" "$query" "$command_error" "command error" "could not list Cloud deployments for $target" 1
done
pass "both targets accept empty or terminal listings and fail closed on active, unknown, missing, malformed, multiple, or failed responses without echoing fields"

# Workflow and documentation invariants.
workflow=$(cat "$WORKFLOW")
plan=$(cat "$PLAN")
install_text=$(cat "$INSTALL")

for required in \
	'workflow_dispatch:' \
	'- website' \
	'- relay' \
	"github.ref != 'refs/heads/main'" \
	"github.ref == 'refs/heads/main' && inputs.target == 'website'" \
	"github.ref == 'refs/heads/main' && inputs.target == 'relay'" \
	'environment: production-website' \
	'environment: production-relay' \
	"scripts/install-leptoskit-cli.sh \"\$bin_dir\"" \
	'scripts/package-cloud-release.sh website' \
	'scripts/package-cloud-release.sh relay' \
	'lk cloud deployments --project quant ' \
	'lk cloud deployments --project quant-relay ' \
	'live' \
	'superseded' \
	'failed' \
	'cancelled' \
	"\${{ secrets.LEPTOSKIT_CLOUD_TOKEN }}" \
	'permissions:' \
	'contents: read' \
	'cancel-in-progress: false'; do
	assert_contains "$workflow" "$required" "production workflow"
done
assert_not_contains "$workflow" 'cargo install' "production workflow"
assert_not_contains "$workflow" 'rustup' "production workflow"
assert_not_contains "$workflow" 'package-cloud-release.py' "production workflow"
assert_not_contains "$workflow" 'production-secrets' "production workflow"
assert_not_contains "$workflow" 'OP_SERVICE_ACCOUNT_TOKEN' "production workflow"
assert_not_contains "$workflow" 'lk cloud secret' "production workflow"
assert_not_contains "$workflow" 'contents: write' "production workflow"
assert_not_contains "$workflow" 'pull_request_target' "production workflow"
assert_not_contains "$workflow" 'set -x' "production workflow"
assert_contains "$workflow" 'actions/checkout@11d5960a326750d5838078e36cf38b85af677262 # v4.4.0' "production workflow checkout pin"
[ "$(grep -c 'persist-credentials: false' "$WORKFLOW")" -eq 2 ] || fail "checkout persist-credentials count"
[ "$(grep -c "scripts/install-leptoskit-cli.sh \"\$bin_dir\"" "$WORKFLOW")" -eq 2 ] || fail "shared CLI install count"
[ "$(grep -c 'secrets.LEPTOSKIT_CLOUD_TOKEN' "$WORKFLOW")" -eq 2 ] || fail "scoped token secret count"

pin=$(cd "$ROOT" && python3 scripts/leptoskit_sdk.py version)
[ "$pin" = '0.5.1' ] || fail "unexpected repository SDK pin: $pin"
assert_contains "$install_text" "$pin" "CLI installer version"
assert_contains "$install_text" 'https://github.com/leptoskit/leptoskit/releases/download/v0.5.1/leptoskit-x86_64-unknown-linux-musl-v0.5.1.tar.gz' "CLI installer release URL"
assert_contains "$install_text" '436c4c0e5c511fc51cf9bb742703c5672de77754ed1ab204b417b64f3664d36f' "CLI installer checksum"
assert_contains "$install_text" "grep -Fxq 'lk'" "CLI installer archive entry"
assert_contains "$install_text" 'python3 scripts/leptoskit_sdk.py version' "CLI installer repository pin check"
assert_contains "$install_text" "\"\$destination/lk\" --version" "CLI version verification"
[ ! -e "$ROOT/scripts/package-cloud-release.py" ] || fail "new Python packaging script exists"
[ ! -e "$ROOT/scripts/tests/test_production_deployment.py" ] || fail "new Python test file exists"

for required in \
	'.github/workflows/production.yml' \
	'production-website' \
	'production-relay' \
	'scripts/package-cloud-release.sh website' \
	'scripts/package-cloud-release.sh relay' \
	'scripts/install-leptoskit-cli.sh' \
	'--app-target landing' \
	'--project quant' \
	'--project quant-relay' \
	'quant-relay' \
	'SQLite' \
	'always-on' \
	'queued' \
	'building' \
	'rolling_out' \
	'Do not add invite credentials' \
	'remote admin command' \
	'automatic SQLite backups are not'; do
	assert_contains "$plan" "$required" "deployment plan"
done
for forbidden in \
	'package-cloud-release.py' \
	'production-secrets' \
	'OP_SERVICE_ACCOUNT_TOKEN' \
	'lk cloud secret set' \
	'INVITES' \
	'with daily backups' \
	'Fly remains the path' \
	"builds only the repository's root" \
	'lk cloud db backups` lists a backup'; do
	assert_not_contains "$plan" "$forbidden" "deployment plan"
done
pass "workflow, installer, and deployment plan satisfy structural checks"

printf 'all production deployment tests passed\n'
