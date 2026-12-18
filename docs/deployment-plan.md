# whelmo deployment plan

This is the runbook for releasing whelmo. Follow the steps for the target being
deployed, keep the release evidence, and stop that target's rollout if its
verification fails. Update this document when deployment behavior changes.

All commands run from the repository root unless stated otherwise. whelmo has
one `leptoskit.toml`, one Cargo workspace and one lockfile. Separate hosting
resources and release artifacts remain destinations of this one application.

## Rename and continuity

whelmo is the product name; earlier documentation called it Quant. Technical
names intentionally keep the legacy `quant` spelling so existing vaults,
grants, pairings, clients, scripts, updates and deployments continue without a
migration. In particular:

- **Binaries and bundles:** `quant`, `quantd`, `quant.exe`, `quantd.exe`,
  `Quant.app`, and archive names such as `Quant-macos-arm64.zip` and
  `Quant-notary.zip`. The user-facing app name and display name are whelmo; the
  bundle file itself stays `Quant.app`.
- **Identifiers and paths:** `dev.leptoskit.quant` (including `.preview`,
  `.uitest` and `.daemon`), `leptoskit.toml`'s `[app].name = "quant"`,
  `quant.db`, repository and crate directories such as `quant/` and
  `crates/quant_*`, `/tmp/quant-<uid>`, `~/Library/Application Support/Quant`,
  `%LOCALAPPDATA%\Quant`, and the existing `Quant Audio` Drive backup folder.
- **Protocols, configuration and operations:** `quant://` links, `QUANT_*`
  environment variables, `X-Quant-Web`, `QUANT-SIG-*` and `x-quant-*` headers,
  CLI profiles, `quant-*` service labels and MCP tool names, 1Password vault or
  item names (`quant`), `quant-ifiok.leptoskit.dev`, Cloud projects `quant` and
  `quant-relay`, and image names such as `quant-relay`.

The brand, documentation, store listings, purchased public website domain
`whelmo.com` and GitHub repository URL (`https://github.com/leptoskit/whelmo`)
use whelmo. Cloud project `quant` and its `quant-ifiok.leptoskit.dev` hostname
keep their legacy names. Do not rename the legacy identifiers above as part of
brand copy: existing installs, vaults, links, credentials and deployed
resources depend on them. Historical release and verification evidence stays
recorded under the Quant name.

## 1. Release scope and order

| Destination | Artifact and location | First release path |
| --- | --- | --- |
| `landing` | SSR server and browser bundle; `deploy/landing/` | Staging, then public website via the main-only LeptosKit Cloud workflow (section 12) or the Fly reference path (section 6). No vault credentials or database. |
| `relay` | Relay server image; `deploy/relay/` (the root `Dockerfile` is a copy for LeptosKit Cloud) | LeptosKit Cloud with one always-on replica (section 12), or Fly staging then an invite-gated pilot on one persistent instance (section 7). |
| `desktop` | Signed macOS app plus the `quant` CLI/daemon | Local install, owner pilot, then signed public distribution after packaging gates pass. |
| `desktop-preview` | whelmo Preview macOS app (`dev.leptoskit.quant.preview`) with labelled synthetic data and no vault service or Touch ID plugin | Local design review and screenshots only. See the [preview guide](ui-preview.md). |
| `web` | Product browser frontend and local owner gateway | Loopback development builds. Distribution follows the web gate in section 10. |
| `android` | Debug APK in CI. A signed phone AAB is the Play upload candidate. | Development builds on the owner's own phone only ([guide](phone.md)). No release until the Android gates in section 10 pass. |
| `ios` | Unsigned device build of the phone app (collector incl. HealthKit, BLE, WatchConnectivity; optional Vault/Ask companion) | Development builds in the simulator or on the owner's own iPhone only ([guide](phone.md)). No release until the iOS gates in section 10 pass. |
| `wearos` | Debug watch APK in CI. A separate signed Wear OS AAB is the Play upload candidate. | Development builds only ([wearables guide](wearables.md)). No release until watch hardware, battery, thermal, and store gates in section 10 pass. |
| `watchos` | Unsigned Apple Watch app with WidgetKit extension ([Xcode host](../platforms/watchos/README.md)) | Development packages. Distribution requires the signed-app and watch hardware gates in section 10. |
| `harmonyos` / `harmonyos-watch` | Experimental HarmonyOS phone/tablet and Huawei Watch HAP (`platforms/harmonyos`) | Experimental development builds only ([wearables guide](wearables.md)). No release until HarmonyOS SDK/device gates in section 10 pass. |

Deploy the landing site independently when ready. Prove the relay with a
synthetic vault and existing CLI clients before connecting an owner's vault.
Release the desktop to an owner pilot after its packaging and startup gates
pass. Mobile publication follows the platform gates in section 10.

The owner's machine runs the vault and capture daemon. Neither the landing
deployment nor the relay receives the owner's database, media, passphrase,
private keys, or decrypted requests. Hosted vaults remain a future design,
not part of this release. See [hosting](hosting.md).

## 2. Close the relevant release prerequisites

These are implementation or verification tasks, not capabilities this plan
claims are already present. Each affects only the destinations listed.

| Destination | Prerequisite | Evidence required before distribution |
| --- | --- | --- |
| All | Record an immutable candidate and test results. Current CI checks builds/tests; it does not publish a complete release. `ci`, `application-targets` and `containers` can be started by hand (`gh workflow run ci.yml --ref <ref>`, likewise `apps.yml` and `containers.yml`; `ci.yml` and `apps.yml` also accept `-f ref=<sha>` for an exact commit). That matters because merges made by `sync-leptoskit.yml` use the repository token, which starts no `push` run, so the newest `main` commit can have no recorded run of its own. | Exact whelmo SHA, SDK release, tool versions, checks, artifact hashes and rollback references. |
| Containers | Verify both actual Docker builds. Both Dockerfiles copy `rust-toolchain.toml` and install that toolchain before installing the SDK CLI, pin the Rust and Debian base images by multi-architecture digest, verify the binaryen and esbuild downloads by SHA-256 (landing), and run as the numeric user `10001:10001`. `containers.yml` builds each image for `linux/amd64`, runs it read-only as that user, checks the landing's `/`, `/privacy`, unknown-route 404 and the hydration bundle files its HTML names, and gates the relay on persistence and recovery: it seeds a synthetic invite with `/app/server invite add`, restarts on the same volume, stops writers cleanly, restores a copy into a fresh volume and finds the same invite with `/app/server invite list`. A fresh database, an empty backup or a failed restore fails the job. | A green `containers` run on the candidate commit, with pinned digests refreshed deliberately as their own change; the persisted and restored invite rows are the restart and restore evidence. |
| Containers | Set owned app names, region, domains, registry access and machine capacity. Both checked-in Fly app names are template values (`quant-landing` in `deploy/landing/fly.toml` and `relay` in `deploy/relay/fly.toml`), and neither file sets a primary region; the commands in sections 6 and 7 pass it explicitly. | Reviewed environment inventory and successful staging deployment. |
| Landing | Keep public claims aligned with what is released, and keep the signed Apple silicon download gated off until the archive exists. The checked-in `MACOS_RELEASE_AVAILABLE` flag in [install.rs](../crates/landing_app/src/components/install.rs) is `false`, so the hero and start-section primary actions point to the [macOS source guide](start-here.md). Enable it only after `Quant-macos-arm64.zip` at the stable GitHub latest-release download URL is Developer ID signed, notarized and stapled, passes Gatekeeper, and is published (section 8); never publish a download link for an unverified or missing archive. The site also states that screenshots leave out known password managers and detected private windows rather than promising "never". | Reviewed landing copy, `/privacy` and `/support` against released platforms and behavior before promotion (section 6). While the gate is off, rendered pages contain the source guide and no release download URL. Before enabling the gate, a verified notarized ZIP at the download URL and a reviewed change to `MACOS_RELEASE_AVAILABLE`; after enabling, rerun the landing SSR and browser checks and confirm the download link resolves in staging. |
| Relay | Prove persistent migrations, consistent backups, restore and client reconnection. | Restore drill, previous image digest and schema compatibility result. |
| Desktop | Verify the separated daemon/UI login entries (resolved in code). The daemon's LaunchAgent label is `dev.leptoskit.quant.daemon`; the menu-bar app's login entry keeps the bundle identifier `dev.leptoskit.quant`. `quant service install` and `uninstall` move or remove an entry the old installer wrote under the old label, recognised by its `daemon` argument, and never touch the app's own entry. | On an installed build, toggling "Open whelmo at login" leaves the daemon's entry alone (section 8). |
| Desktop | The `desktop` job uploads `quant-desktop-macos-dev`, an ad-hoc ZIP containing the menu-bar app and daemon in the documented installation layout. Section 8 defines the Developer ID packaging path. | Fresh-machine installation, daemon discovery and signed upgrade/uninstall tests. |
| Desktop | Produce a distribution signature. The SDK build currently applies an ad-hoc signature; `--release` alone is insufficient. | Developer ID signature, required entitlements, notarization and Gatekeeper checks. |
| Desktop | Verify capture consent for the `quant` executable. The desktop packaging job checks its embedded `Info.plist`, including the `dev.leptoskit.quant.daemon` identifier, microphone and speech purpose strings, and versions. It verifies both signatures after extracting the development ZIP. | Verify first-use attribution, denial and revocation, and approved capture and transcription from an installed build (section 8). |
| Desktop | Synchronize package/app versions and architecture support. | Workspace/config version, plist version/build number from the checked-in `build.json` counter, CLI version and native architecture recorded together. Store workflows and verification fail on version or build counter mismatches before protected secrets. |
| Web/mobile | Verify the owner console and [watchOS packaging](../platforms/watchos/README.md), and measure the mobile and watch development builds. `web`, `android`, `ios`, `wearos`, `watchos`, `harmonyos` and `harmonyos-watch` are selectable for development builds. | Acceptance evidence for the exact candidate in section 10. |
| Android and Wear OS | Confirm the SDK pin includes the foreground-service fix in https://github.com/leptoskit/leptoskit/pull/1027, which the pinned SDK already has. Before that fix, the Android app crashed about a second after launch on Android 14 and later because the SDK's background plugin restarted its foreground service without a service type (`InvalidForegroundServiceTypeException`), reproduced on Android 14 and Android 16 phones. | Before any Android or Wear OS build is handed to anyone, the app is seen to stay running on an Android 14 or later device with its collecting notification showing. |

Do not label a target production-ready while its prerequisites remain open.
A website release does not imply the desktop or mobile collectors are ready.

## 3. Prepare the environment and release record

Use separate staging and production hosting resources, volumes, credentials,
synthetic identities and DNS names. Staging must never mount a production
vault or replay an owner's captured data.

Before the first deployment, record these values in the operator's deployment
inventory. Environment variables below are names to populate, not existing
resources or credentials supplied by this repository.

| Value | Purpose |
| --- | --- |
| `QUANT_ENV` | `staging` or `production`. |
| `QUANT_FLY_ORG`, `QUANT_REGION` | Hosting account and explicit primary region. |
| `QUANT_LANDING_APP`, `QUANT_RELAY_APP` | Distinct, owned Fly app names for this environment. |
| `QUANT_SITE_ORIGIN`, `QUANT_RELAY_ORIGIN` | HTTPS origins used for smoke tests. Clients use a `wss://` relay URL. |
| `QUANT_REGISTRY` | Container repository prefix accessible by the deployment platform. |
| `QUANT_RELAY_VOLUME_GB` | Capacity chosen for relay metadata and backup headroom. |
| `QUANT_LANDING_IMAGE`, `QUANT_RELAY_IMAGE` | Tested immutable image references, including `@sha256:...`. |
| Previous image/package references | Artifacts retained for rollback. |
| Release operator and incident contact | Who deploys, observes the pilot and performs recovery. |

Keep hosting tokens and Apple signing/notarization credentials in the operator's
keychain or deployment secret store, scoped to their destination. Release
evidence contains credential names, not values. Pairing links and invite codes
also stay out of public logs and release notes.

For every candidate, keep a private release record containing:

- whelmo commit/tag, version, SDK release and lockfile hash.
- Rust, Leptoskit CLI, Binaryen, Node, Xcode and hosting CLI versions used.
- Target/platform, container architecture or supported Mac architecture.
- Check results for that exact revision, artifact checksums/image digests,
  and signing/notarization results where applicable.
- Migration identifiers, pre-deploy backup references, restore-test result,
  previous artifacts and schema compatibility.
- Deployment timestamps, environment/resource identifiers, smoke-test results,
  observation results and the decision to promote or roll back.

## 4. Freeze and validate the candidate

### Release version and build counter

The release version lives once in `Cargo.toml` `[workspace.package].version`;
all Cargo workspace crates inherit it, `Cargo.lock` records the matching
workspace versions, and `leptoskit.toml` `[app].version` matches it. The
private Cargo package `quant_app` is the sole `primary` release owner in
`monochange.toml`. The checked-in `build.json` `build` counter supplies the
iOS/macOS `CFBundleVersion` and the phone Android `versionCode`; it increments
on every prepared release and never resets. The Wear OS watch uses separate
reserved codes in the release record, not the phone counter. Follow the
[release runbook](release.md) for changesets, `monochange preview`/`prepare`,
tagging, manual replacement increments, the Apple 1.0 build 1 exception and
Play code history. Store workflows and generation/verification read these
checked-in files and fail on version or build mismatches before protected
secrets are used. Never retag an existing release tag. At this baseline the
uploaded Apple iOS/macOS 1.0 build 1 is recorded as version `1.0.0` with
`{"build": 1}` and must not be reused.

### Update before freezing

During candidate preparation, adopt the newest published Leptoskit release in
the pinned compatibility line (also automated every 30 minutes by
[sync-leptoskit.yml](../.github/workflows/sync-leptoskit.yml), which opens a PR,
runs [ci.yml](../.github/workflows/ci.yml),
[apps.yml](../.github/workflows/apps.yml) and
[containers.yml](../.github/workflows/containers.yml), and squash-merges only
when every check passes). The bot adopts a release only when every crate whelmo
uses and `leptoskit_cli` published at one version, and it stops rather than
rewrite a sync branch that carries a human's compatibility work. Two caveats
apply to that bot: its merge uses the repository token and starts no `push` run
on `main` (see section 2 for running workflows by
hand), and the `pull_request` runs GitHub creates for the bot's pull request
wait for approval and are marked failed when the bot merges, with no jobs having
run. The verification that counts is the `verify-ci`, `verify-apps` and
`verify-containers` jobs inside the sync run.

To update by hand:

```sh
python3 scripts/update-leptoskit.py --no-check
python3 scripts/check-project.py
```

Review and commit the root manifest, lockfile and both Docker CLI pins together.
Then freeze the whelmo SHA. Reuse those pinned inputs through staging and
production; do not resolve a newer SDK or regenerate the lockfile on the
production host. Any source or dependency change creates a new candidate.

Read the SDK pin and install its matching CLI on the build machine:

```sh
QUANT_SDK_VERSION=$(python3 scripts/leptoskit_sdk.py version)
cargo install --locked leptoskit_cli --version "=$QUANT_SDK_VERSION"
```

Use the repository's `rust-toolchain.toml`, not an unrelated system toolchain.
Build from a clean checkout without local SDK overrides. Run independent
platform builds in separate jobs; use bounded build concurrency rather than
building every SDK/platform feature together on the owner's machine.
The workspace's Git pin of `ring` uses Perl to generate assembly at build time.

### Required evidence

```sh
git status --short
python3 scripts/check-project.py
cargo metadata --locked --no-deps --format-version 1 > /tmp/quant-release-metadata.json
cargo fmt --all --check
leptoskit targets
```

For shared core changes, require the core Clippy/tests on macOS and Linux as
defined in [ci.yml](../.github/workflows/ci.yml). For each shipping target,
require its package checks, tests, Leptoskit lint and production build from
[apps.yml](../.github/workflows/apps.yml), and for container targets require the
image build and read-only route, restart and restore smoke test from
[containers.yml](../.github/workflows/containers.yml). Run the landing's
hydrated browser regression checks against the production bundle, not just an
SSR response. Test SQLCipher and migrations when the SDK or SQLite dependencies
change.

Use results for the exact candidate from CI or equivalent local checks. The
project permits local validation when CI is backlogged; waiting for every CI
job is not mandatory. Record which checks ran and where. An authorized
`--no-verify` push skips a Git hook, not this release evidence. A queued check
is not a passing check, and a documentation-only change does not need a full
native rebuild.

Run the shipping-target commands below. On macOS, add the repository's build
hook to `PATH` with `export PATH="$PWD/platforms/macos:$PATH"` before invoking
Leptoskit directly.

```sh
leptoskit --app-target landing lint --no-clippy --deny-warnings
leptoskit --app-target landing build --release
leptoskit --app-target relay lint --no-clippy --deny-warnings
leptoskit --app-target relay build --release
leptoskit --app-target desktop lint --no-clippy --deny-warnings
SDKROOT="$(xcrun --sdk macosx --show-sdk-path)" \
  leptoskit --app-target desktop build --release
cargo build --locked --release -p quant_cli --bin quant
```

Run the desktop build on a supported Mac. The `desktop` job of
`application-targets` also runs
`cargo build --locked --release -p quant_cli --bin quant` and checks the
staged executable's [privacy metadata and signature](desktop.md#capture-permissions).
A green `application-targets` run covers these checks for the candidate.
Package/architecture checks and container builds are additional gates; a local
Rust build does not substitute for them.

## 5. Build artifacts once

Use the repository root as both containers' build context. Initially build
Linux `amd64`, matching the existing Linux CI path; qualify any additional
architecture separately. After closing the container prerequisites in section
2, build and push candidate images to the configured registry:

```sh
QUANT_RELEASE_SHA=$(git rev-parse HEAD)
docker buildx build --platform linux/amd64 \
  --file deploy/landing/Dockerfile \
  --tag "$QUANT_REGISTRY/landing:$QUANT_RELEASE_SHA" \
  --metadata-file /tmp/quant-landing-image.json --push .
docker buildx build --platform linux/amd64 \
  --file deploy/relay/Dockerfile \
  --tag "$QUANT_REGISTRY/relay:$QUANT_RELEASE_SHA" \
  --metadata-file /tmp/quant-relay-image.json --push .
```

Record each registry digest from the build metadata, verify the pushed image,
and populate the immutable image variables from it. Preserve the metadata in
the release record. Promote these exact images; do not rebuild a tag for
production. Docker documents these build, platform, push and metadata options
in its [Buildx reference](https://docs.docker.com/reference/cli/docker/buildx/build/).

Run both images in staging with the intended runtime restrictions: unprivileged
user, read-only application filesystem, temporary scratch space, and only the
relay's `/data` mount writable. Verify UID 10001 can write its mounted database.
The landing container has no persistent data mount. Keep `.dockerignore`
exclusions for vaults, databases, local environments and build artifacts.

The macOS artifact comes from `.leptoskit/macos/App.app`; the CLI/daemon comes
from the candidate's native Cargo build. The preview build uses the same output
path. The desktop build helper puts the repository's metadata hook on `PATH`
and selects the named SDK target. The SDK runs the hook before signing and
seals the generated plist in the bundle. The hook writes `CFBundleVersion` from
the checked-in `build.json` counter; `scripts/package-macos.sh`,
`scripts/check-macos-bundles.sh` and the macOS store verification reject a
mismatch with that counter.

Run `scripts/check-macos-bundles.sh --release` to build and verify both signed
variants and their native registrations. It leaves the product app in the
output path. Before staging the desktop artifact, verify that
`Contents/Info.plist` gives it the identifier `dev.leptoskit.quant`, the name
and display name `whelmo`, and the Boolean `LSUIElement=true`. Copy the app and
CLI into a versioned packaging directory before signing. Preserve the final
signed package and its checksums. The build directory is for local builds.

## 6. Deploy and verify the landing site

The existing Fly files are a reference and fallback hosting path; the
main-only production website workflow deploys to LeptosKit Cloud project
`quant` with `--app-target landing` (section 12). Fly app names here are
deployment resources, not additional Leptoskit applications or workspaces.
Use explicit `--app` and `--config` arguments to avoid the template names or
an accidental environment selection.

For a new environment only, create the owned landing app:

```sh
fly apps create "$QUANT_LANDING_APP" --org "$QUANT_FLY_ORG"
```

Configure the environment's DNS/certificate and registry access, then deploy
the tested image:

```sh
fly deploy --config deploy/landing/fly.toml \
  --app "$QUANT_LANDING_APP" --primary-region "$QUANT_REGION" \
  --image "$QUANT_LANDING_IMAGE" --ha=false
fly status --app "$QUANT_LANDING_APP"
fly checks list --app "$QUANT_LANDING_APP"
curl --fail --show-error --silent "$QUANT_SITE_ORIGIN/healthz"
curl --fail --show-error --silent "$QUANT_SITE_ORIGIN/readyz"
```

Fly supports deployment from an existing image and explicit configuration;
`--ha=false` avoids automatically adding spare Machines for this initial
single-instance rollout. See [fly deploy](https://docs.fly.io/flyctl/cmd/fly_deploy).

Confirm `/`, `/privacy`, `/support` and an unknown route return the expected content/status,
assets load, hydration completes, and the theme, menu, scroll-drawn line, agent
switches, film and `/support` FAQ work
at desktop and phone widths. Run `npm run test:browser` with `QUANT_SITE_URL`
set to this environment's site origin. Check TLS, redirects and absence of
vault/service routes or credentials in public assets.

Keep the landing server and its `/pkg` bundle from the same image digest on
rollout and rollback. The hydration files use fixed URLs, so avoid serving
different landing revisions at the same time. From a fresh browser context,
confirm that documents require revalidation and `/pkg` responds with
`Cache-Control: no-store`. A conditional bundle request carrying a previous
release's `If-Modified-Since` must return `200` with the current bytes. On the
first rollout of this policy, responses cached under the older freshness rules
can still be reused until the client or intermediary revalidates them.

Promote the same digest to production using production inventory values.
Keep downloads or capture claims limited to platforms actually released.
The signed Apple silicon download stays behind `MACOS_RELEASE_AVAILABLE` in
`crates/landing_app/src/components/install.rs` until the notarized, stapled
`Quant-macos-arm64.zip` is published at the stable release URL (section 2).
Verify the deployed page shows the source guide and no download URL while the
gate is off, and that the download resolves after it is enabled.
An unhealthy deployment or broken hydrated page is a rollback condition even
if `/healthz` responds successfully. For the Cloud production website, custom
apex `whelmo.com` and `www.whelmo.com` use the DNS records and TXT
verification in section 12 before deployment. The proposed store support and
privacy links `https://whelmo.com/support` and `https://whelmo.com/privacy` are
not claimed live until that verified deployment passes the `/support` and
`/privacy` checks.

## 7. Deploy and verify the relay

### Persistent state and first deployment

For a new environment only:

```sh
fly apps create "$QUANT_RELAY_APP" --org "$QUANT_FLY_ORG"
fly volumes create data --app "$QUANT_RELAY_APP" \
  --region "$QUANT_REGION" --size "$QUANT_RELAY_VOLUME_GB"
```

Record the volume ID. Keep one active relay instance with one database volume
in that region. whelmo's current relay has process-local connection routing;
adding replicas does not create shared routing or database replication.
Accept a maintenance interruption for pilot upgrades. Fly volumes attach to
one Machine and do not replicate automatically; see
[volume behavior](https://docs.fly.io/volumes/overview).

Use `/data/relay.sqlite3`, as configured by the container's `DATABASE_URL`.
Before upgrading an existing relay, take and verify the backup described in
section 9. The server applies migrations during startup, before readiness.
No separate migration job is currently configured.

```sh
fly deploy --config deploy/relay/fly.toml \
  --app "$QUANT_RELAY_APP" --primary-region "$QUANT_REGION" \
  --image "$QUANT_RELAY_IMAGE" --strategy immediate --ha=false
fly status --app "$QUANT_RELAY_APP"
fly checks list --app "$QUANT_RELAY_APP"
curl --fail --show-error --silent "$QUANT_RELAY_ORIGIN/healthz"
curl --fail --show-error --silent "$QUANT_RELAY_ORIGIN/readyz"
```

Verify exactly one serving instance and the intended volume before enabling
client traffic. Use `wss://`, preserve the external host through any proxy,
and keep automatic idle shutdown disabled. Keep proxy timeouts compatible
with the daemon's 30-second ping interval.

Bootstrap registration on the persistent database before opening the endpoint
to general traffic. The hosted pilot runs with
`RELAY_REGISTRATION="invite-only"` from `deploy/relay/fly.toml`, so a fresh
volume refuses every new rendezvous id until an invite exists. Run the image's
`/app/server invite add` through a private operator console before the pilot
daemon starts, or it will be refused and retry. Keep the initial endpoint
restricted to the pilot until the invite exists and a daemon without one has
been refused. Store the generated code privately; do not embed it in the image
or a public release record. Do not set `RELAY_REGISTRATION=open` on the pilot.

### End-to-end acceptance

Use a synthetic daemon and a second client, then repeat for the owner pilot:

1. Configure the daemon with
   `quant relay set wss://<relay-host> --invite <pilot-code>`. Confirm
   `quant relay status` and outbound connection.
2. Pair and approve the client with limited scopes, lookback and expiry.
3. Make the direct path unreachable and prove the request actually used the
   relay; a healthy direct request is not a relay test.
4. Verify certificate-pin mismatch rejection, unapproved-client rejection,
   insufficient-scope rejection, a successful permitted request and its audit
   entry. Verify revoked grants stop working.
5. Restart the relay. Confirm existing daemons reconnect by proof of key
   without a new invite, and registrations, invite state and usage counters
   survive. An empty database is a failed persistence test, not a successful
   restart.
6. Exercise configured limits and an interrupted upload/retry without duplicate
   ingestion or unbounded backlog. Check logs contain no payloads or keys.

Retain evidence from [relay tests](../crates/quant_relay_server/tests/relay.rs)
and the deployed smoke test. Health checks alone cannot prove encrypted routing.
Finish staging acceptance before using the same image in the production pilot.

The Compose and systemd files in `deploy/relay/` are alternative supervisors.
Select one hosting path per environment; preserve the same persistence, backup,
TLS, health and rollback requirements when using either alternative.

## 8. Package and release macOS

### Distribution package

Close the desktop prerequisites in section 2 first. Preserve the app's bundle
ID `dev.leptoskit.quant`, the CLI's signing identifier
`dev.leptoskit.quant.daemon`, and the signing team across updates unless an
identity migration has been designed and tested.

The ZIP contains a single `Quant.app`. Installing it in `/Applications` puts
the menu-bar executable at `/Applications/Quant.app/Contents/MacOS/App` and the
CLI and daemon at `/Applications/Quant.app/Contents/MacOS/quant`. Replace the
whole bundle on upgrade so removed resources cannot survive and invalidate
the signature. See [installing, upgrading and removing whelmo](desktop.md#install-and-upgrade).

Build both artifacts from the same checkout with the pinned Leptoskit CLI
and Rust toolchain, on the architecture being packaged:

```sh
leptoskit --app-target desktop build --release
cargo build --locked --release -p quant_cli --bin quant
scripts/package-macos.sh dev .leptoskit/macos/App.app target/release/quant \
  "/tmp/quant-desktop-macos-$(uname -m)-$(git rev-parse HEAD)-dev.zip"
```

The desktop CI job uploads this ad-hoc build as `quant-desktop-macos-dev`.
The ZIP filename records the actual checked-out revision and architecture.
Use a separate copy for Developer ID signing. Set `QUANT_TEAM_ID` to the
release team, `QUANT_APP_SIGN_ID` to its Developer ID Application identity,
and `QUANT_APP_PROFILE` to its Developer ID provisioning profile for
`dev.leptoskit.quant`. The app's team-qualified application identifier
provides a stable default access group for Touch ID. The daemon uses the
Audio Input entitlement under the hardened runtime and still needs the
owner's permission. [macOS provisioning profiles](https://developer.apple.com/documentation/technotes/tn3125-inside-code-signing-provisioning-profiles)
and [hardened runtime resource access](https://developer.apple.com/documentation/xcode/configuring-the-hardened-runtime).

```sh
stage=$(mktemp -d)
app="$stage/Quant.app"
ditto .leptoskit/macos/App.app "$app"
install -m 0755 target/release/quant "$app/Contents/MacOS/quant"
cp "$QUANT_APP_PROFILE" "$app/Contents/embedded.provisionprofile"
sed "s/@TEAM_ID@/${QUANT_TEAM_ID}/g" platforms/macos/App.entitlements > "$stage/App.entitlements"
codesign --force --sign "$QUANT_APP_SIGN_ID" --options runtime --timestamp \
  --identifier dev.leptoskit.quant.daemon --entitlements platforms/macos/Daemon.entitlements \
  "$app/Contents/MacOS/quant"
codesign --force --sign "$QUANT_APP_SIGN_ID" --options runtime --timestamp \
  --entitlements "$stage/App.entitlements" "$app"
scripts/package-macos.sh release "$QUANT_TEAM_ID" "$app" "$stage/Quant-notary.zip"
```

The release command verifies the menu-bar bundle, embedded CLI metadata and
both code signatures before writing the archive. It checks the Developer ID
Application certificate chain and team, hardened runtime, secure timestamp,
reviewed entitlements, and app profile identifiers. It also verifies a
disposable expansion of the ZIP. Each ZIP carries one matching architecture
for both executables. Keep the default designated requirements when signing.

After signing, submit the candidate with a preconfigured keychain profile:

```sh
xcrun notarytool submit "$stage/Quant-notary.zip" \
  --keychain-profile "$QUANT_NOTARY_PROFILE" --wait
xcrun notarytool log "$QUANT_NOTARY_SUBMISSION_ID" \
  --keychain-profile "$QUANT_NOTARY_PROFILE" "$stage/notary-log.json"
# Continue after the submission is accepted and the log is reviewed.
xcrun stapler staple "$app"
xcrun stapler validate "$app"
spctl --assess --type execute --verbose=2 "$app"
scripts/package-macos.sh release "$QUANT_TEAM_ID" "$app" \
  "$stage/Quant-$(uname -m)-$(git rev-parse HEAD).zip"
```

Record the checked-out commit, pinned toolchain and SDK, architecture,
notarization ID and log, and the final ZIP's SHA-256. Set
`QUANT_NOTARY_SUBMISSION_ID` from the submission result. Verify the downloaded
ZIP before moving its app to the installation path. [Apple's notarization workflow](https://developer.apple.com/documentation/security/customizing-the-notarization-workflow).

For a local packaging smoke check, expand the ZIP under a temporary directory
and move the bundle into a scratch `Applications` folder. Expand a second
archive separately, move the first bundle aside, then move the second bundle
to the same path. After both moves, check the nested signatures with
`codesign --verify --deep --strict` and run only the bundled CLI's
`--version`. Compare disposable vault and client configuration snapshots
across the replacement and confirm only the bundle moved. Keep the first
bundle available to repeat the same replacement in reverse.

### Installed-build acceptance

Test the downloaded package on a clean supported Mac, not only on the build
machine. The current app plist declares macOS 14 minimum support; either prove
that version or adjust the declaration before distribution. Advertise only
architectures whose final packages were tested.

- First launch, existing-vault discovery, interactive unlock and restricted
  pairing work. Touch ID works with the distribution signature, and declined
  authentication leaves a usable passphrase path.
- The daemon and UI each start correctly after login; toggling UI autostart
  does not alter the daemon. Closing the window hides it and keeps its guest
  loaded while the menu-bar service remains available. Quitting UI and stopping
  capture have clearly tested behavior.
- Use a clean macOS user session with a disposable vault and synthetic inputs.
  Exercise the installed daemon at its stable path through its LaunchAgent.
  Record which executable macOS attributes Microphone, Screen Recording and
  Speech Recognition to. Verify first-use prompts where requested, denial,
  revocation after a grant, and approved capture and transcription. Run
  `quant capture authorize-speech` in a terminal using the installed daemon
  executable, then verify the LaunchAgent can transcribe a new synthetic clip.
  Record the attribution of both invocations and confirm startup and background
  transcription never show a Speech Recognition prompt. Repeat after a signed
  upgrade and check pause/resume, screen lock, sleep/wake and offline recovery.
- Verify [call notes](desktop.md#call-notes) with the matching app and daemon.
  With Listener off and Rewind restricted to calls, check that inputs stay
  closed while idle, open on a synthetic call and close after hangup or pause.
  Verify a decision opens its transcript passage, lock removes the view and
  forgetting the call removes the clip. Before rolling back to a daemon that
  ignores `rewind.calls_only`, disable Rewind and verify it stays off after
  rollback. Otherwise the older daemon can resume continuous buffering.
- Screen OCR runs on demand in an internal mode of the signed `quant`
  executable. A fresh Vision worker has up to 15 seconds for Fast or 120
  seconds for Accurate to allow for model compilation. Once warmed up,
  OCR has a five-second deadline. When a Vision error supports fallback,
  Accurate and Fast share the same deadline.
  A timeout or frame larger than the 64 MiB OCR input limit leaves text
  absent and still stores metadata and any enabled JPEG. Pause and
  shutdown cancel OCR and reap the worker during warmup too. Verify both
  OCR modes with a synthetic frame and check pause/resume on the
  installed daemon.
- A previous-version vault upgrades without losing records, media, grants,
  client identities or audit continuity. Uninstall preserves owner data unless
  deletion is separately requested through the existing owner-controlled path.
- Measure UI-only idle use separately from capture/transcription. Record CPU,
  resident memory, wakeups, disk growth and thermal state over at least one
  hour, including repeated window open/close. Look for sustained CPU activity
  at idle and memory growth across repeated window open and close. Set and
  record measured budgets before the pilot; do not invent a claim of negligible
  resource use.

Run a 24-hour owner pilot covering normal use and a relay outage before widening
distribution. Collect operational metrics without captured content. Publish
the final signed package, checksums, version/compatibility notes and known
limitations only after acceptance. Code push remains disabled in the root
configuration; this plan does not introduce a second update channel.

## 9. Backup, rollback and operation

### Backups and restore drills

There is no `quant backup` or `quant restore` command today. Use a documented,
tested storage-copy procedure and keep its exact steps with the release record.

For a vault, stop the daemon and other writers cleanly, then copy the complete
vault directory, including `vault.json`, `quant.db`, sealed `media/` and any
remaining SQLite WAL/journal files as one consistent set. Preserve required
client configuration and identities privately. Protect the backup with owner
access controls and encryption; keep passphrase recovery material separately.
Never put an owner's vault or keychain export in a release artifact.
Exclude ephemeral Unix sockets from the archive; restore persistent files with
their owner-only permissions intact.

For the relay, stop writers for a consistent database/volume backup, preserve
any WAL/journal files, and save it outside the active volume. Record snapshot
IDs and image/schema versions. Automatic Fly snapshots are supplementary,
not the only backup; see [snapshot recovery](https://docs.fly.io/volumes/snapshots).
The container gate repeats that copy path: it seeds a synthetic invite through
`/app/server invite add`, stops the relay cleanly, copies `/data` and restores
it into a fresh volume, then requires `/app/server invite list` to find the
same row. A fresh or empty database is a failed restore.

Take backups before every state-changing upgrade and schedule regular backups
between releases. Choose retention, maximum acceptable data loss and recovery
time for the pilot, then measure them in a restore drill. Verify backups on
an isolated copy: unlock the vault, query known records and verify the audit
chain; for relay state, verify registrations/invites/counters and reconnect a
synthetic client. Keep the original copy untouched until recovery succeeds.

Vault open and unlock fail if `vault.json` is present and `quant.db` is
missing, empty, or uninitialized. Stop all vault writers, preserve the
incomplete directory, and restore a verified, consistent vault backup into a
separate directory. Use the manifest, database, media and any SQLite sidecars
from the same backup. Unlock the restored copy and verify known records and the
audit chain before returning it to service.

An interrupted `quant init` can leave files in the requested directory before
publishing `vault.json`. Keep that directory for inspection. If the operation
was creating a fresh vault, rerun `quant init` with a new or empty directory.
The default vault directory keeps its existing `Quant` path and may already
contain `clients/` and `logs/` directories. Initialization preserves both when
creating the first local vault.

### Rollback decisions

| Failure | Action |
| --- | --- |
| Landing health, assets or hydration regression | Redeploy the previous image digest with the same environment configuration; rerun route and browser checks. |
| Relay binary failure, schema remains backward compatible | Redeploy the previous digest with `--strategy immediate --ha=false`; preserve the volume and verify client reconnection. |
| Relay migration is incompatible with the old binary | Stop writers, restore the verified pre-upgrade backup to a recovery volume, then run the matching old image. Account for post-backup registrations and counters before reopening traffic. |
| Desktop regression with compatible vault format | Stop the affected processes, reinstall the prior signed package and retain the existing data/keychain configuration. |
| Desktop migration is incompatible | Preserve the failed state for recovery, restore a consistent vault copy and use its matching prior package. Do not run an old daemon against an untested newer schema. |
| Key exposure or authorization regression | Stop the affected access path and follow an incident recovery procedure before ordinary rollout resumes. An image rollback alone does not revoke leaked credentials. |

Migrations run on relay startup and vault open. Do not apply down migrations
automatically or assume an old image can open newer state. Where restore loses
newer data, retain the post-failure copy and record that loss/reconciliation.

The current vault schema is 10 (`PRAGMA user_version = 10`). Migration 9
added `companion_messages` and `companion_citations`. Migration 10 added
indexes. This build reads the schema version after the key check and rejects
negative versions and versions above 10 before configuring WAL or applying
migrations. Binaries built before this guard may silently open newer state.

Before rolling back across a schema increase, stop all writers cleanly and
retain a copy of the post-upgrade vault for reconciliation. Restore the
verified pre-upgrade backup (`vault.json`, `quant.db`, sealed `media/` and
any WAL or journal files) before starting the older daemon. This applies even
when the upgrade only added indexes.

### Observation and handover

During rollout, watch readiness, error rates, relay reconnects, resource use,
disk/volume headroom and capture/spool recovery. A synthetic end-to-end probe
should exercise the relay; site uptime alone is insufficient. Logs and alerts
must exclude transcripts, screenshots, raw audio, signing material, pairing
links and invite codes.

Before handover, identify who receives alerts and prove they can access the
previous artifacts and recover a backup. Record the deployed digests/package
hashes and outcome after the observation window. Stop promotion or roll back
on data-integrity failures, unauthorized reads, repeated crashes, failure to
reconnect, or sustained resource growth beyond the measured release budget.

## 10. Gates for future product web and mobile releases

Do not deploy unreleased web or mobile targets. The owner console is for
loopback development. Mobile development builds still need the device
evidence below.

Run these package gates from a clean source export or checkout of the
candidate, using the pinned CLI and the [watchOS host prerequisites](../platforms/watchos/README.md).

```sh
scripts/watchos-device.sh build simulator
scripts/watchos-device.sh build device
```

Record the locked `ring` revision, BLAKE3 version and Rust build phase result
for the `arm64_32` device archive. Keep both package inspection results and
checksums with the exact candidate SHA and Xcode, Rust and SDK versions.
Rerun the pinned vault TLS, authenticated relay and companion sync regressions
when changing those dependencies. If package inspection fails, retain the
log, correct the inputs and rebuild from a fresh export before qualifying
another package. A signed candidate must also pass the watch hardware checks
below.

A first release of each platform requires:

| Platform | Required implementation and acceptance |
| --- | --- |
| Product web | Authenticated transport and owner sessions, scoped/rate-limited API access, route/asset isolation from landing, browser session security, and proof that the relay/public site cannot access vault keys. |
| Android | Native host, collector and encrypted bounded spool; permission/foreground lifecycle; continuous-audio chunking with silent chunks suppressed; location, motion, steps, thermal/usage integrations as actually supported; app-usage access through the platform's explicit settings flow. Administrative privileges must never stand in for specific consent or unsupported capture capabilities. |
| iOS | Native host and permitted background collection, explicit consent and visible capture state, encrypted bounded spool, interruption/restart handling, and evidence of what continues when backgrounded/locked. Document unsupported data sources instead of promising Android-equivalent capture. |
| Wear OS (`wearos`) | Signed package and Wear OS 3+ device verification (Pixel Watch and Samsung Galaxy Watch), Health Services / optional Samsung Health Sensor SDK permission flows, Tile/Complication record/pause updates and lock/unpair/expiry behavior, companion sync fallback, and real-device battery/thermal measurements. |
| watchOS (`watchos`) | A signed watchOS 10 app containing the guest resources and WidgetKit extension, verified interactions through the guest presenter, an encrypted spool, Apple Watch hardware verification, `HealthKit` workout/passive delivery, `WatchConnectivity` companion sync, complication timelines, and real-device battery/thermal measurements. |
| HarmonyOS (`harmonyos`, `harmonyos-watch`) | Verify the [generated entry for both targets](wearables.md#harmonyos-host-source-check). Build and verify signed HAPs with the official HarmonyOS SDK and Hvigor, then test launch, permission prompts, and Sensor/Health/WearEngine integrations on hardware. Both targets remain experimental until those checks pass. |

For Android and iOS, require emulator/simulator regression tests and real-device
permission, background, battery and thermal measurements. Emulators do not
establish battery-life or overheating behavior. Test silence, five-minute
audio boundaries, upload retry/deduplication, bounded disk/memory, low storage,
low battery, network loss and revocation of each capture permission. Confirm
captured data is not exported to public infrastructure or unapproved models.

For iOS, run `scripts/build-ios.sh device` and `scripts/build-ios.sh simulator`
against the pinned SDK and retain both deployment check results with the
candidate revision. The linked apps must declare iOS 17.0. Every object in
each native archive must target the corresponding platform and require
iOS 17.0 or earlier. Verify the same minimum on signed release artifacts and
exercise the app on the oldest supported iOS version before distribution.

The existing Apple shared iOS/macOS record is `6848247378`. It accepted the
app name `whelmo` exactly, and the iOS and macOS drafts are manual release; no
workflow uploads, submits, or releases them. The uploaded Apple iOS/macOS 1.0
build 1 is the baseline exception recorded as version `1.0.0` with
`build.json` `{"build": 1}`; replacements must manually increment the counter
as described in [the release runbook](release.md). This plan does not assert
the record's current review or availability status; verify App Store Connect
before submission.

Also exercise an external `quant://link` on both platforms, cold and while
running: whelmo must open with a reviewable Connect card, send nothing until
Connect is tapped, and never replace a paired vault merely because a link
arrived. Pasting the link must remain available as the fallback, and the
receiving platform must not request camera permission.

Produce signed platform packages with version/build numbers, privacy metadata
and an internal-testing distribution first. Record supported OS versions and
device classes, migration behavior and a recovery strategy; mobile storefronts
may require a replacement release rather than an immediate downgrade. Verify
current platform/store requirements when that release is implemented.

### Android and Wear OS bundle verification

Both hosts use `dev.leptoskit.quant` and belong under one Play listing.
Use the mobile track for the phone AAB and the dedicated Wear OS track
for the watch AAB.
Reserve each code in the release record before building. The phone Android
workflow and scripts use the checked-in `build.json` counter as `versionCode`;
that counter never resets and follows the manual replacement rules in
[the release runbook](release.md). The Wear OS watch AAB is built separately
and uses a separate reserved `WATCH_VERSION_CODE` in the release record, never
the same code as the phone. A code must be positive, at most 2,100,000,000,
higher than the previous releases for its form factor, and unused across the
entire listing, including test tracks and the other form factor. Keep the Play
code history across phone and Wear OS, document separate Wear OS codes in the
release record, and increment `build.json` manually only when the phone or a
replacement needs a fresh code. Never retag an existing release. The local
verifier checks the bundle against the checked-in or recorded code.
[Dedicated Play tracks](https://support.google.com/googleplay/android-developer/answer/13295490),
[Wear OS packaging](https://developer.android.com/training/wearables/packaging),
[Android version codes](https://developer.android.com/studio/publish/versioning).

From a clean checkout of the candidate, use the Leptoskit CLI release
pinned in `Cargo.toml`, JDK 17, Android SDK platform 36, an Android NDK and
CMake, and Rust targets `aarch64-linux-android` and `wasm32-unknown-unknown`.
Set `BUNDLETOOL_JAR` to the official standalone
[bundletool 1.18.3 JAR](https://github.com/google/bundletool/releases/tag/1.18.3).
For a rehearsal, put a fresh disposable keystore outside the checkout and
set `LEPTOSKIT_ANDROID_KEYSTORE`, `LEPTOSKIT_ANDROID_KEYSTORE_PASSWORD`,
`LEPTOSKIT_ANDROID_KEY_ALIAS` and `LEPTOSKIT_ANDROID_KEY_PASSWORD` to its
values. Use the rehearsal key's public certificate fingerprint for the
local check and keep the resulting artifacts out of release channels. For
a Play candidate, use the registered upload key from the deployment secret
store and the expected SHA-256 fingerprint from Play's upload certificate.
Play signs the APKs it delivers with the app signing key. Keep the
existing package and app signing identity for upgrades.
[Play App Signing](https://developer.android.com/studio/publish/app-signing).

Read the checked-in counter as `BUILD_VERSION_CODE=$(jq -r '.build' build.json)`
and set `UPLOAD_CERT_SHA256` to the public fingerprint. Run the two
build-and-verify pairs independently as needed. Never upload both targets with
the same code: the Wear OS build uses a separate `WATCH_VERSION_CODE` reserved
in the release record, not the phone counter. If the phone or a replacement
needs a fresh code that the checked-in counter does not already provide,
manually increment `build.json` first as described in the
[release runbook](release.md), record the consumed Play code history and never
retag an existing release.

```sh
BUILD_VERSION_CODE=$(jq -r '.build' build.json)
leptoskit --app-target android build --release --build-number "$BUILD_VERSION_CODE" &&
  java -cp "$BUNDLETOOL_JAR" scripts/VerifyAndroidBundle.java android \
    platforms/android/app/build/outputs/bundle/release/app-release.aab \
    "$BUILD_VERSION_CODE" "$UPLOAD_CERT_SHA256"

WATCH_VERSION_CODE="${WATCH_VERSION_CODE:?set the separate reserved Wear OS code from the release record}"
leptoskit --app-target wearos build --release --build-number "$WATCH_VERSION_CODE" &&
  java -cp "$BUNDLETOOL_JAR" scripts/VerifyAndroidBundle.java wearos \
    platforms/wearos/app/build/outputs/bundle/release/app-release.aab \
    "$WATCH_VERSION_CODE" "$UPLOAD_CERT_SHA256"
```

The `native build android` and `native build wearos` entry points also accept
`--release --build-number` and write the same target-specific outputs. The
local gate verifies the signature on every payload entry, validates the AAB
with bundletool, and checks the package, version, SDK levels, debuggable flag,
ARM64 JNI library and guest container. In the packaged manifest, it checks
that the exported phone enrollment activity accepts `quant://link` with a
VIEW filter containing BROWSABLE and DEFAULT. For Wear OS it checks watch
targeting and standalone mode, the exported Tile and Complication services
with their platform binding permissions and intent actions, and the
Complication's SHORT_TEXT type and update period of zero for push updates
or at least 300 seconds for periodic updates. Both bundles
target API 36. The phone has min SDK 26 and the watch has min SDK 30. Both
currently package only `arm64-v8a`, so devices that need a 32-bit or x86
binary are outside this package's device coverage.
[Play target API policy](https://support.google.com/googleplay/android-developer/answer/11926878).

Run `bash tests/android-release.sh` with `BUNDLETOOL_JAR`, `ANDROID_HOME`
and `ANDROID_NDK_HOME` set and Android SDK Build Tools 36.0.0 installed.
The test creates its own disposable key and checks signed synthetic phone
and watch bundles and rejection of unsigned, debuggable, or incomplete
bundles. CI still packages debug APKs for development.

Stable releases published from `main` run the
[Android store CI](store/android-ci.md) in
`.github/workflows/android-store.yml`, which signs and verifies the phone Play
AAB and the separately signed Solana APK in protected environments after their
signing credentials and expected certificates are provisioned. The manual
`main` dry run is credential-free and verifies inputs only. The workflow does
not build Wear OS, submit to any store, or replace the existing gates above.
On a verification or configuration mismatch, discard the artifacts and
correct the source or settings before retrying.

Keep the verifier output with the whelmo SHA, SDK release, tool versions, track,
prior version code, and previous artifact reference. Before Play testing,
check [16 KB page compatibility](https://developer.android.com/guide/practices/page-sizes)
for the generated APKs and their ELF libraries. Hardware, enrollment
upgrades and Play track acceptance remain release gates. If rollout fails,
halt the affected track and rebuild the last known-good source with a
fresh higher version code on that track. Verify the replacement AAB and
rerun the affected device checks before resuming.

### HarmonyOS development HAPs

Configure DevEco debug signing for the device. The helper uses `unzip`, `jq`,
Java, `hdc`, and DevEco's `hap-sign-tool.jar`. Set `HAP_SIGN_TOOL_JAR` to the
installed verifier's path or set `DEVECO_SDK_HOME` if the JAR is at
`default/openharmony/toolchains/lib/hap-sign-tool.jar` under that SDK.

```sh
scripts/harmonyos-device.sh run  # harmonyos-watch by default
QUANT_HARMONYOS_TARGET=harmonyos scripts/harmonyos-device.sh run
QUANT_HARMONYOS_TARGET=harmonyos scripts/harmonyos-device.sh install /path/to/phone-tablet.hap
```

The pinned Leptoskit CLI assembles `entry@default` under `platforms/harmonyos`
for both targets. `run` sets aside any previous signed output and requires a new
`entry/build/default/outputs/default/entry-default-signed.hap` from its build.
If the build or package verification fails, the helper restores the previous
file.
Both `run` and `install HAP` check the packaged `module.json` for the whelmo
entry module and the selected device types (`wearable` or `phone` and
`tablet`) and require the official verifier to accept the signature before
sending that copy to `hdc`. Explicit paths can be absolute or relative to
the repository root. Set `QUANT_HDC_TARGET` to select a device.

The helper serializes builds in each checkout. If a killed process leaves
`.leptoskit/harmonyos-device.lock`, confirm no build is running. Move any
`previous.hap` inside the lock directory to a separate path, then remove the
empty lock directory. Run separate DevEco or Leptoskit builds sequentially
in that checkout.

Run `sh scripts/test-harmonyos-device.sh` to exercise package selection and
installation gating with synthetic HAPs and a recording `hdc` mock.
For release evidence, retain the SHA-256 and verifier result for a genuine
signed HAP from each target, along with installation and launch results
from the corresponding hardware.

### Local product web gateway

Use the CLI from the SDK release pinned in `Cargo.toml` to build the
product guest, then serve it on the owner's gateway while `quant daemon`
is running.

```sh
leptoskit --app-target web build --release
cargo run --locked -p quant_web_server -- --assets dist/web
```

Open `http://127.0.0.1:7718`. Use the vault passphrase to see current daemon
status, capture sources and counts, and agent approvals and grants. Sign out
to revoke the browser handle at the gateway. Reloading or leaving the page
discards access in that document. After expiration or revocation, sign in
again. If status becomes unavailable, restore the local connection and use
**Refresh status**. After a throttled sign-in, wait for the daemon backoff
before trying again.

The gateway serves only the entry document, its stylesheet and bootstrap,
the whelmo mark, the JS/Wasm package files, and the generated JavaScript modules
the wasm module imports from `pkg/snippets`. It reads that short list from the
wasm import section before listening and serves exactly those files; other
files in `pkg/snippets` are not routes. A missing or unsupported generated
module stops startup instead of serving a partial console. Keep the build
directory and vault directory separate. The build files and their directories
must be owned by the gateway user or root, with no group or other write access.
Root-owned sticky directories such as `/tmp` can be ancestors of a private
build. A configured path can follow a trusted directory symlink, including
macOS system aliases. Inside the build, the served paths use real directories
and regular files with a single link. On macOS, ACL grants may allow read and
search access. Restart the gateway to load a new build.

To verify web and landing isolation, build both targets and start the landing
server on a separate loopback port.

```sh
leptoskit --app-target landing build --release
leptoskit --app-target web build --release
LEPTOS_ENV=PROD LEPTOS_SITE_ADDR=127.0.0.1:4202 LEPTOS_OUTPUT_NAME=landing_app \
  LEPTOS_SITE_ROOT="$PWD/dist/landing" target/release/landing
```

In another terminal with Node.js 24, check that landing is ready and run the
owner console test in Chromium and WebKit. Each run starts the gateway and a
real daemon with a disposable vault.

```sh
curl --fail --show-error --silent http://127.0.0.1:4202/readyz
npm ci
npx playwright install --with-deps chromium webkit --only-shell
QUANT_LANDING_URL=http://127.0.0.1:4202 \
  cargo test --locked -p quant_web_server --test browser -- --ignored --nocapture
QUANT_LANDING_URL=http://127.0.0.1:4202 QUANT_WEB_BROWSER=webkit \
  cargo test --locked -p quant_web_server --test browser -- --ignored --nocapture
```

The test compares on-screen status with the fixture daemon and exercises
throttling, offline recovery, expiry, logout revocation, reload, and route
isolation. Chromium writes screenshots to `test-results/` and WebKit writes
them to `test-results/webkit/`. The landing CI job uploads both directories
and the landing server log in the `landing-browser-results` artifact.

#### Owner API

Run the daemon and gateway under the same account. Use the same `--vault`
argument on both commands for a custom vault. The
gateway connects over the vault's private Unix socket. Its socket directory
must be owned by the current user, deny access to group and other users, and
have a real directory as the final path component. The gateway listens at
`http://127.0.0.1:7718` by default. `--port` changes both the port and the
accepted origin. Keep this HTTP listener on the trusted owner's machine,
without reverse proxies or port forwarding.

The guest uses relative URLs, `credentials: "omit"`, and `X-Quant-Web: 1` on
every API request. The browser supplies the exact `Origin` on both POST
requests. The guest clears the passphrase field on submission and keeps the
session handle in page memory for authenticated status and logout requests.
It discards the handle when the page is left, the session ends, or the owner
signs out. Keep credentials out of browser storage, URLs, cookies, and logs.

| Route | Request and response |
| --- | --- |
| `POST /api/owner/login` | Send `{"passphrase":"…"}` with `Content-Type: application/json`. Success returns `200` with `{"session":"…"}`, an opaque random handle. `401` means the passphrase was refused and `429` means the daemon is throttling unlock attempts. |
| `GET /api/owner/status` | Send `Authorization: Bearer <session>`. Returns JSON with `expires_at` and the daemon's `status` object. Prompt for a new login on `401`. |
| `POST /api/owner/logout` | Send `Authorization: Bearer <session>`. Returns `204` and revokes access at the gateway. The gateway also closes the daemon session when the daemon responds. Missing or invalid authorization returns `401`. |

The gateway holds a single owner session in memory and keeps the daemon
credential server-side. A fresh login replaces the session, and either
process restarting invalidates browser access. The daemon's 15-minute expiry
applies. Responses use `Cache-Control: no-store`.

Omit `--assets` to run the API alone. Run `cargo test --locked -p quant_web_server`
to exercise the listener with a disposable vault. Use the browser checks above
to verify an integrated candidate. Any future network listener needs HTTPS.

### Phone, Vault, and Ask pilot verification and recovery

- **Android 15 emulator evidence:** verified on unpublished integrated Quant
  revision `3a76f8f64aa23591ebdacbcd18c3b1529d64cf16` with pinned Leptoskit SDK
  `3d2887b72737ef9972a8374a5a6d79b24500ff5a` and debug APK SHA-256
  `896f3822ec050d84f421e934913ef21ccdbdf96c99043e1ff84403cfe74e3982`, paired
  against a disposable test daemon running the companion mailbox implementation
  at `c103ba0a4044800e71748689a7f765def70e7b5c`. Upgrading the app preserved the
  existing write-only collector pairing. Fixture-backed **Vault** listed 44
  streams and displayed 3 `health.heart_rate` samples (mean 72 bpm, min 68, max
  76). **Ask** posted a question and showed waiting; the test agent retrieved it
  via `quant_inbox`, fetched the measured values via `quant_series`, persisted
  its reply via `quant_inbox_answer`, and the reply appeared in the app. Prior
  desktop QR and Android `quant://link` acceptance were independently verified.
- **Open gates (no publication):** on-device iOS (simulator and physical
  iPhone), physical-device battery, thermal, and OS permission measurements, and
  release signing/store gates remain open.
- **Repeat with synthetic data:** set `QUANT_HOME` and `QUANT_CONFIG` to
  separate disposable directories. Run `quant init --no-keychain` and start
  `quant daemon --tcp 127.0.0.1:18771 --no-capture --no-relay` for the Android emulator,
  pair a synthetic writer (`quant pair --kind cli --scope health:write` and
  `quant approve <code>`) and pipe synthetic samples via
  `quant ingest --stream health.heart_rate --format csv` (or `--records` for
  JSON records), pair the emulator with `quant link --host 10.0.2.2 --port 18771`, approve the phone's companion
  request with `*:summary` (**Vault**) and `companion:write` (**Ask**), pair and
  approve an agent (`quant mcp`), and exercise `quant_inbox`, `quant_series`,
  and `quant_inbox_answer`.
- To withdraw access at the vault, use `quant clients` to identify the
  companion and run `quant revoke <id>`. The vault closes its unanswered
  messages. The phone clears companion state when it next checks the grant.
  **Remove access** on the phone deletes its local companion identity.
  Use the vault command when the grant itself needs to end. Both operations
  preserve the separate collector pairing and queued readings.

## 11. Deployment completion checklist

- [ ] Scope, environment and exact release revision recorded.
- [ ] Target prerequisites closed; tests refer to that revision.
- [ ] SDK/lockfile/toolchain and artifact checksums/digests recorded.
- [ ] State backed up; restore and downgrade compatibility demonstrated.
- [ ] Staging runs the actual artifacts and passes target acceptance.
- [ ] Production receives the same tested artifacts and intended configuration.
- [ ] Health, end-to-end behavior, permissions and resource use verified.
- [ ] Previous artifacts retained; operator can execute the recovery steps.
- [ ] Public claims/downloads match released platform capabilities.
- [ ] Observation outcome and operational handover recorded.

Before automating publication, add a release workflow that implements this
sequence: explicit target/environment selection, candidate validation, artifact
build and retention, staging verification, promotion by digest/package hash,
and an evidence record. Reuse the current target checks; do not conflate a
successful CI run with an already deployed release.

## 12. LeptosKit Cloud

LeptosKit Cloud is the SDK's managed hosting. The landing site and relay deploy
there as separate projects with separate environments: the website in project
`quant` with `--app-target landing`, and the relay in project `quant-relay`.
The vault, the daemon and the capture pipeline stay on the owner's machine, as
with any other host; the relay only joins clients to the daemon and sees TLS
bytes. The Fly files in sections 6 and 7 remain reference/alternative hosting
paths and the landing and relay fallbacks until the Cloud acceptance gates
pass.

### How the relay and website are wired for Cloud

At the pinned SDK, `lk cloud` reads the root `leptoskit.toml`; `--app-target`
selects a named target (its database, services and frontend) for that command.
For this repository's root application, the Cloud worker uses the archive's
root `Dockerfile` unless `[cloud].dockerfile` or an app directory selects
another path. The production workflow makes that layout explicit in each
isolated export:

- The repository's root `Dockerfile` is a byte-for-byte copy of
  `deploy/relay/Dockerfile`. `scripts/check-project.py` fails when they differ,
  and `scripts/update-leptoskit.py` and `sync-leptoskit.yml` update both.
- The top-level `[db]` names the relay's SQLite database. It gives the relay a
  1 GiB volume at `/data`, sets `DATABASE_URL` for the SQLite file there, and
  keeps the relay at one replica. The relay image also defaults to
  `/data/relay.sqlite3`. Cloud's `lk cloud db` backup/restore commands cover
  managed Postgres, not this SQLite volume; automatic SQLite backups are not
  proven or relied on here. Before a production relay upgrade, take and verify
  a consistent out-of-band copy of `/data` and record a restore drill.
- `[cloud.environments.production]` runs exactly one always-on replica
  (`size = "xs"`, `min = 1`, `max = 1`, `sleep = "never"`), because the relay
  keeps its connection routing in process memory.
- Registration is invite-only by default. Invite codes are credentials: do not
  put them in Cloud secrets or variables, GitHub environments or secrets, or
  workflow environment variables. The Cloud workflow does not deploy or expose
  a remote admin command, and this repository does not currently have a
  proven way to issue an invite directly into a Cloud container. Provisioning
  an invite into the Cloud relay's persistent SQLite volume remains an open
  operational gate; complete it with a tested, least-privilege procedure
  before opening the pilot. Do not set `RELAY_REGISTRATION` to `open` in
  production.

`lk cloud estimate` shows the resolved plan without signing in. It must read
one `production` environment with `dialect = "sqlite"` and scale 1 to 1.

### Production deployment workflows

`.github/workflows/production.yml` is a manual, main-only `workflow_dispatch`
workflow with independent `website` and `relay` targets. Its `ref-guard` job
rejects any ref other than `refs/heads/main`; both deployment jobs also require
`github.ref == 'refs/heads/main'`. Restrict each GitHub environment to `main`
and add required reviewers there as defense in depth. The two projects and
their environments stay separate: do not share a deploy token between
`production-website` and `production-relay`.

| Target | Project and Cloud command | Isolated export | Data and runtime | GitHub environment |
| --- | --- | --- | --- | --- |
| `website` | `quant`, `lk cloud deploy --project quant --app-target landing --environment production --url https://cloud.leptoskit.dev` | `scripts/package-cloud-release.sh website <sha> <dir>` copies `deploy/landing/Dockerfile` to the export's root `Dockerfile` and removes the root `[db]` table from the export's `leptoskit.toml`. | No services, database or runtime secret access; the deploy job only uses `production-website`'s project-scoped `LEPTOSKIT_CLOUD_TOKEN`. | `production-website` with its own `LEPTOSKIT_CLOUD_TOKEN` secret. |
| `relay` | `quant-relay`, `lk cloud deploy --project quant-relay --environment production --url https://cloud.leptoskit.dev` (no `--app-target`) | `scripts/package-cloud-release.sh relay <sha> <dir>` verifies the existing root `Dockerfile` is still a byte-for-byte copy of `deploy/relay/Dockerfile` and leaves the root manifest intact. | Retains the root SQLite `[db]` table and one always-on `production` replica (`min = 1`, `max = 1`, `sleep = "never"`). The deploy job only uses `production-relay`'s project-scoped `LEPTOSKIT_CLOUD_TOKEN`. | `production-relay` with its own `LEPTOSKIT_CLOUD_TOKEN` secret. |

Both targets export only files from `git archive` at the checked-out commit, so
local edits, untracked files and credentials cannot enter the build context.
Both jobs install the same pinned CLI release through
`scripts/install-leptoskit-cli.sh`: it reads the SDK pin with
`python3 scripts/leptoskit_sdk.py version`, requires that pin to match the
pinned CLI release URL and SHA-256 (`0.5.1`, verified before extracting the
`lk` archive entry), and checks `lk --version` against the pin. Update those
release constants together when the SDK pin moves. CLI installation and
isolated packaging run without secrets.

Before submitting each deployment, the final deploy step queries
`lk cloud deployments --project <slug> --environment production --json` and
refuses if any deployment is `queued`, `building`, `migrating` or
`rolling_out`, including deployments submitted outside this workflow. The
GitHub concurrency group only serializes workflow runs of the same target; it
cannot see external Cloud deployments, so the preflight is required. The
`LEPTOSKIT_CLOUD_TOKEN` for each project is injected only into that final
inline deploy step for the preflight and `lk cloud deploy`; it never appears in
source, command-line arguments, logs or the upload archive, and no repository
script runs with the token. Do not add invite credentials to secrets,
variables or environment.

The workflow selects existing projects by slug, so `quant` and `quant-relay`
do not require a committed `[cloud].project` value. Provision or link those
projects once before dispatching a production deployment. No credential-sync
environment, 1Password read, runtime secret sync or automatic rotation is
configured by this repository today.

### Website custom domain

The existing Cloud production website in project `quant` (`--app-target
landing`) uses custom apex `whelmo.com` and `www.whelmo.com`. Before deploying
the website with the custom domain, configure DNS at the domain's provider:

- `whelmo.com` (apex): `ALIAS` record to `quant-ifiok.leptoskit.dev`.
- `www.whelmo.com`: `CNAME` record to `quant-ifiok.leptoskit.dev`.
- Domain verification: add the TXT record supplied by LeptosKit Cloud and
  confirm verification succeeds before triggering the production website
  deploy. Do not invent the TXT value or deploy before verification passes.

After the verified deployment, check `https://whelmo.com/`,
`https://www.whelmo.com/`, `https://whelmo.com/privacy`,
`https://www.whelmo.com/privacy`, `https://whelmo.com/support` and
`https://www.whelmo.com/support` for TLS, redirects and the expected landing
content. The proposed store links `https://whelmo.com/privacy` and
`https://whelmo.com/support` are not claimed live until those checks pass.

This custom-domain setup changes only the website in project `quant`. There is
no relay change: keep project `quant-relay`, its production deployment target,
hostname/DNS, volume and secrets unchanged. The
`--url https://cloud.leptoskit.dev` argument remains the Cloud control-plane
URL for both projects and is not replaced by the custom domain.

### First deployment

Provision or link the two Cloud projects once, then sign in locally and inspect
the plan. The production workflow uses the explicit project slugs and does not
depend on a committed `[cloud].project`; if a manual `lk cloud launch` writes
one, review it separately. The control-plane commands in the workflow target
`https://cloud.leptoskit.dev`.

```sh
lk cloud login
lk cloud estimate
lk cloud project list
```

Use `lk cloud status`, `lk cloud logs --follow`, and
`lk cloud deployments` to inspect an environment, and `lk cloud rollback <n>`
to return to an earlier live deployment. For the website project, pass
`--app-target landing` when running manual `lk cloud` commands against an
export. For the relay project, keep the root SQLite manifest and one always-on
replica. Do not add invite credentials to Cloud secrets or environment
variables.

Once invite provisioning for the Cloud relay is available through a tested
least-privilege procedure (see above), point the owner's daemon at the relay,
using the hostname from `lk cloud status`, and check it stays connected:

```sh
quant relay set wss://<relay-host> --invite <code>
quant relay status
quant link        # the printed link now carries relay= and rid=
```

### Acceptance gates on the live service

These need the live control plane and stay open until someone records them for
the release:

- `/data` is writable by UID 10001. The image runs as `10001:10001`; if the
  volume mounts root-owned, the relay fails at its first migration, visible in
  `lk cloud logs`.
- A `wss://` connection survives more than two minutes idle through Cloud's
  proxy (the relay's idle timeout is `RELAY_IDLE_SECS`, 300 by default).
- A restart (`lk cloud deploy` of the same source) keeps registrations, spent
  invites and usage counters. A separately taken consistent copy of the SQLite
  data restores into a fresh volume with those rows intact. Cloud's
  `lk cloud db` backup commands cover managed Postgres, not SQLite; do not
  record a restore gate as met until an actual SQLite backup and restore drill
  succeeds.
- Invite provisioning on the Cloud relay is completed without storing invite
  codes in Cloud secrets, GitHub secrets/environments or workflow environment
  variables, and without relying on a remote admin command that is not
  deployed. A fresh daemon with the invite connects once and a daemon without
  one is refused.
- A phone and the CLI reach the daemon through the relay from outside the home
  network.

Until they pass, keep the Fly landing and relay fallbacks described in
sections 6 and 7.

## Optional desktop Drive backup

Before shipping the desktop app, verify the [Drive setup and synthetic checks](drive.md).
Keep OAuth client files out of packages. No server configuration is required.
