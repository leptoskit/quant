# whelmo macOS store CI: unsigned dry run and signed Developer ID release verification

`.github/workflows/macos-store.yml` has two focused outcomes. Publishing a
stable GitHub release (`release: types: [published]`) automatically runs the
signed verification job inside the protected `macos-store` environment for
Apple Developer team `3DM9TGDHP3` on Apple silicon. A manual `workflow_dispatch`
run on `refs/heads/main` is a credential-free unsigned dry run only.
The existing Apple shared iOS/macOS record is `6848247378`; it accepted the
app name `whelmo` exactly, and both drafts are manual release. This workflow
performs signed verification only and has no upload, submission or release
step; verify the record's current review or availability status in App Store
Connect before submission.

There is no public upload, release asset publication, Actions artifact upload,
call to a store API or submission step. The workflow has no
`actions/upload-artifact` step. The verified `Quant-macos-arm64.zip` and its
SHA256 checksum stay only in a temporary directory on the runner through final
verification and are then removed unconditionally by the `if: always()` cleanup
step; nothing is attached to a GitHub Release. The product release gates in
[`../deployment-plan.md`](../deployment-plan.md) section 8, including the
clean-Mac installed-build acceptance, remain separate and are not claimed
complete by a green workflow run.

## Triggers and guards

- **Automatic signed verification:** the trigger is
  `release: types: [published]`; tag pushes, pull requests and arbitrary events
  do not run signing. The release must not be a draft and must not be a
  pre-release (`draft == false`, `prerelease == false`).
- **Stable release only:** the release tag must be an explicit stable
  `vMAJOR.MINOR.PATCH` tag for team `3DM9TGDHP3` and the
  `dev.leptoskit.quant` product. The release event action, ref, ref type and
  ref name must match that tag. The tag must resolve to an immutable peeled
  40-character commit SHA equal to the exact release event commit; that commit
  must be on `main` (main ancestry) and `app.version` (`[app].version` in
  `leptoskit.toml`) at that commit must equal the tag version and the root
  `Cargo.toml` `workspace.package.version`.
- **Manual only, unsigned only:** `workflow_dispatch` has no signed mode and no
  release-tag input. It must run on `refs/heads/main`; the default manual run is
  the unsigned credential-free dry run. It has no GitHub environment, no
  secrets, no keychain, no Developer ID signing, no notarization and no Actions
  artifact or release upload. Its build step invokes
  `scripts/store/macos/build.sh --mode unsigned --repo ... --commit ...`, which
  builds the desktop app and `quant` CLI, verifies the unsigned bundle and runs
  `scripts/package-macos.sh dev` only to verify an ad-hoc development ZIP in a
  private temporary directory. No signed input exists, so no manual invocation
  can become signed.
- **Trusted inline guard:** the `preflight` job runs on `ubuntu-24.04`, checks
  out the event commit with full history and tags and runs inline Bash from the
  workflow, not candidate scripts. All event values are rejected if they
  contain newline or multiline `CR`/`LF` characters before validation or any
  `GITHUB_OUTPUT` write. The guard resolves the stable release tag to its exact
  commit, checks main ancestry, verifies the release event fields,
  `app.version`, `workspace.package.version` and the checked-in `build.json`
  counter, and writes the verified commit, signing flag, release tag and build
  number as single-line outputs. Both macOS build jobs check out that resolved
  commit, never a moving branch or tag name. Draft, prerelease, mismatched-ref,
  missing-tag, non-main, version-mismatched or build-mismatched releases fail
  before repository scripts or protected secrets run.
- **Protected signing:** only the `signed` job uses
  `environment: macos-store` and receives `OP_SERVICE_ACCOUNT_TOKEN`. Configure
  that environment with required reviewers, a deployment branch policy
  restricted to `main`, and the environment secret `OP_SERVICE_ACCOUNT_TOKEN`.
  The `unsigned` job has no environment or secret access.
- **Read-only workflow:** top-level and per-job permissions are
  `contents: read`; `actions/checkout` is pinned to a full commit SHA and uses
  `persist-credentials: false`. Runs are serialized with
  `concurrency.cancel-in-progress: false`. There is no `contents: write`, no
  release upload step, no Actions artifact upload and no store submission step.

## Pinned tooling and Apple silicon

Both macOS build jobs run on `macos-26` after the trusted inline guard on
`ubuntu-24.04`. `scripts/store/macos/check-tools.sh` fails closed unless the
host is Apple silicon (`uname -m` is `arm64`), Xcode 26 or newer is installed
(`XCODE_MIN_MAJOR: '26'`; older Xcode such as 16.4 is rejected), the macOS SDK
path exists, the Rust target `aarch64-apple-darwin` is installed from the
repository's pinned `rust-toolchain.toml`, and the pinned CLIs match:

- **LeptosKit CLI:** `0.5.1`, matching the workspace SDK pin.
- **MonoSecret CLI:** `0.5.4`, signed job only. The unsigned job does not
  install or require MonoSecret when it is not installed.
- **1Password CLI:** `2.43.0`, installed by the signed job before
  `check-tools.sh --signed`. `scripts/store/macos/install-op.sh --bin-dir
  "$RUNNER_TEMP/quant-macos-op"` selects the verified architecture archive from
  `https://cache.agilebits.com/dist/1P/op2/pkg/v2.43.0/`:
  arm64 `op_darwin_arm64_v2.43.0.zip` (SHA-256
  `daa3d58fd20852a40607c1f0f7b4e1cc982c266e0894568d7ac3fdc8e70b9a3e`) or amd64
  `op_darwin_amd64_v2.43.0.zip` (SHA-256
  `6ca833956fc1a7f87e957f94285557205f97e0cd741bc0bd8e3cc9e60f24ea7e`). It
  verifies the checksum before any extraction, allows only the `op` and
  `op.sig` archive entries, installs both, and requires `op --version` to be
  exactly `2.43.0`. The workflow adds the install directory to `GITHUB_PATH`,
  `check-tools.sh --signed` enforces the pin, and the signed job verifies
  `command -v op` and `op --version` before secret injection. The unsigned job
  does not install or require `op` either, and an amd64 host is rejected
  before any build or signing.
- **Architecture:** only Apple silicon `arm64` is packaged. `verify.sh` checks
  both `App` and `quant` with `lipo -archs` and rejects any other architecture;
  the final artifact is named `Quant-macos-arm64.zip`.

## Build desktop and CLI before secrets

The signed job builds both artifacts in a dedicated, credential-free step
before the protected secret is exposed:

1. `scripts/store/macos/build.sh --mode prepare --repo ... --commit ...
   --release-tag ...` verifies the clean checked-out commit, `app.version`,
   `Cargo.toml` `workspace.package.version`, `build.json` checked-in counter
   and tag match, then runs the supported desktop build
   (`scripts/build-macos.sh desktop --release`, which invokes
   `leptoskit --app-target desktop build --release`) and the CLI/daemon build
   (`cargo build --locked --release -p quant_cli --bin quant`). The macOS
   generation hook reads `build.json` and writes its counter to the app
   `Info.plist` `CFBundleVersion`. It calls
   `scripts/store/macos/verify.sh --mode unsigned` on the built `Quant.app` and
   `quant`, refuses any signing or notarization credential variable, and leaves
   the prepared artifacts in `.leptoskit/macos/App.app` and
   `target/release/quant`.
2. Only the following workflow step sets
   `OP_SERVICE_ACCOUNT_TOKEN: ${{ secrets.OP_SERVICE_ACCOUNT_TOKEN }}` and runs
   `monosecret run ... -- bash scripts/store/macos/sign.sh ...`. `sign.sh`
   re-verifies the exact clean commit, stable tag and prepared artifacts, then
   copies them into a private temporary signing directory outside the checkout.

The signed flow never rebuilds with credentials. The desktop build, CLI build,
tool checks and offline tests all run before the protected secret is present.
`build.sh` also fails closed if `OP_SERVICE_ACCOUNT_TOKEN` or any MonoSecret
signing/notarization field is present in the environment, and both `build.sh`
and `sign.sh` reject a `BUILD_NUMBER` that differs from `build.json` or a
prepared app whose `CFBundleVersion` differs from the checked-in counter before
touching the keychain. `scripts/package-macos.sh` likewise verifies the app
version against `workspace.package.version` and its `CFBundleVersion` against
`build.json`. Raw build, signing, package, notarization and verification command
output is suppressed instead of being echoed; the signed flow prints only the
notarization submission ID and final ZIP SHA-256 as safe evidence.

## MonoSecret isolated manifest and credentials

The only manifest is
[`scripts/store/macos/monosecret.toml`](../../scripts/store/macos/monosecret.toml).
It has no `extends`, literal values or defaults. The provider is
`onepassword+token://quant`; every value is a field of the **`macos-store`** item
in the **`quant`** vault. The profile is standalone (`inherit = false`,
`required = true`) and the `build` scope contains only the five signing and
notarization fields needed for this release:

- `DEVELOPER_ID_APPLICATION_P12_BASE64`
- `DEVELOPER_ID_APPLICATION_P12_PASSWORD`
- `DEVELOPER_ID_PROVISIONING_PROFILE_BASE64`
- `NOTARY_APPLE_ID`
- `NOTARY_APP_SPECIFIC_PASSWORD`

The Apple team is fixed in `scripts/store/macos/sign.sh` as `3DM9TGDHP3` and is
not a free-form repository input. `OP_SERVICE_ACCOUNT_TOKEN` is declared in the
`ci` profile as an **optional, env-only, ephemeral** value (`required = false`,
`providers = ["env"]`, `ephemeral = true`). It is deliberately **excluded from
the `build` scope**, so Monosecret never exports it to the signing child process
even though the token is supplied to the `monosecret run` step from the
protected environment. The signed step invokes
`monosecret run --file scripts/store/macos/monosecret.toml --profile ci --scope build --reason ... -- bash scripts/store/macos/sign.sh ...`.
`OP_SERVICE_ACCOUNT_TOKEN` is present only in that step's environment, never in
workflow/job `env`, command arguments, logs or any uploaded artifact. `sign.sh`
refuses to start if the token is present, captures only the five build-scope
fields, and unsets all of them before invoking any helper process; no credential
is passed to `codesign`, `package-macos.sh`, `notarytool`, `stapler`, `spctl`,
logs or any uploaded artifact. No raw credential value, notarization log
content, signing error output containing certificate identifiers, package
output or verification output is echoed; the signed flow prints only the
notarization submission ID and final ZIP SHA-256 as safe evidence. The offline
test suite needs no signing secrets and runs without MonoSecret or the
1Password CLI installed. When a MonoSecret 0.5.4 binary is installed, it also
runs the actual binary with a dummy env-only fixture through the same scoped
`run --profile ci --scope build --reason ... --` invocation: the child receives
the five build values and does not receive `OP_SERVICE_ACCOUNT_TOKEN`,
confirming scoped token scrubbing without network or real credentials; its
signing/tool mocks also assert that credential variables never leak into child
environments.

`scripts/store/macos/build.sh`, `scripts/store/macos/sign.sh` and
`scripts/store/macos/verify.sh` reject newline or multiline input values before
validation or output. `scripts/store/macos/verify.sh` reads `build.json` via
its checked repository argument and requires the app `CFBundleVersion` to match
the checked-in counter. `scripts/check-macos-bundles.sh` and
`platforms/macos/quant-macos-info` use the same counter instead of a hardcoded
build number.

No App Store Connect issuer ID, key ID, API private key or other
upload/submission credential is defined or read. Notarization uses
`notarytool` credentials stored only in the ephemeral keychain
(`xcrun notarytool store-credentials quant-notary --apple-id ... --team-id
3DM9TGDHP3 --password ... --keychain "$keychain"`), then
`--keychain-profile quant-notary --keychain "$keychain"` for submit and log.
Credentials never enter candidate-independent guard code, logs, artifacts or
upload paths.

### Owner/operator checklist

1. Create the protected GitHub environment `macos-store` with required
   reviewers and deployment branches restricted to `main`; add the
   `OP_SERVICE_ACCOUNT_TOKEN` environment secret scoped to read only the `quant`
   vault's `macos-store` item.
2. Populate `quant` → `macos-store` with the five fields above: the Developer
   ID Application certificate and private key `.p12` (base64), its password, the
   Developer ID provisioning profile for `dev.leptoskit.quant` (base64), the
   Apple ID for notarization, and its app-specific password. The certificate,
   profile and identity must belong to team `3DM9TGDHP3`; `sign.sh` requires
   exactly one `Developer ID Application: ... (3DM9TGDHP3)` identity with its
   private key in the `.p12`.
3. The signed `macos-26` job installs pinned 1Password CLI `2.43.0` (`op` and
   `op.sig`) with `scripts/store/macos/install-op.sh` before
   `check-tools.sh --signed` and removes `$RUNNER_TEMP/quant-macos-op` during
   cleanup. `curl`, `unzip` and a SHA-256 tool (`shasum` or `sha256sum`) must be
   available on the runner; the installer fails closed on architecture,
   checksum, archive entry or version mismatch before secret injection. The
   verified ZIP is retained only on the runner through verification and is
   deleted unconditionally by the final cleanup; no Actions artifact is
   uploaded.
4. Optionally check availability with a value-free
   `monosecret check --file scripts/store/macos/monosecret.toml --profile ci --scope build --reason ... --json`.
   Never paste credential values into commands, issues, logs or artifacts.

## What the signed flow verifies and cleans up

`scripts/store/macos/sign.sh` creates a private ephemeral keychain
(`security create-keychain`, `security import`, `security set-key-partition-list`),
selects the single Developer ID Application identity for team `3DM9TGDHP3`
from it, and never writes a keychain, `.p12`, password, profile, raw signing
error output or verification output into the repository or any uploaded
artifact. It stages a copy of `Quant.app`, installs the prepared
`quant` CLI at `Contents/MacOS/quant`, embeds the provisioning profile as
`Contents/embedded.provisionprofile` and renders `App.entitlements` from
`platforms/macos/App.entitlements` with team `3DM9TGDHP3`. It signs:

- `Contents/MacOS/quant` with identifier `dev.leptoskit.quant.daemon`, hardened
  runtime (`--options runtime`), a secure `--timestamp` and
  `platforms/macos/Daemon.entitlements` (Audio Input);
- `Quant.app` with hardened runtime, `--timestamp` and the rendered
  `App.entitlements`, keeping the default designated requirements.

`scripts/package-macos.sh release 3DM9TGDHP3 ...` runs before notarization on
`Quant-notary.zip` and again after stapling to produce the final ZIP. The
helpers use Bash with `plutil`, `lipo`, `ditto`, `security`, `codesign`,
`xcrun`, `spctl` and `shasum` only; there is no other language runtime under
`scripts/store/macos/`. The release verification checks the menu-bar bundle
(`dev.leptoskit.quant`,
`CFBundleExecutable=App`, `LSUIElement=true`, version, `App`/`app.wasm`/`quant`
layout), embedded CLI metadata (`dev.leptoskit.quant.daemon`, matching versions,
non-blank microphone and speech purpose strings), matching single architecture,
both code signatures (Developer ID Application certificate chain and team,
hardened runtime, secure timestamp), reviewed entitlements and app profile
identifiers, and a disposable expansion of the ZIP. `verify.sh` additionally
requires the unsigned inputs to carry `CFBundleName`/`CFBundleDisplayName` whelmo
and only the `arm64` architecture.

Notarization, stapling and Gatekeeper assessment follow section 8:

- `xcrun notarytool submit` uses `--keychain-profile quant-notary --wait`;
- `xcrun notarytool log` retrieves the log for the submission ID;
- the flow continues only when the submission status is `Accepted`; a rejected,
  invalid or unknown status fails without stapling or packaging;
- `xcrun stapler staple` and `xcrun stapler validate` attach and validate the
  notarization ticket on the accepted app;
- `spctl --assess --type execute --verbose=2` must accept the stapled app;
- only then does `scripts/package-macos.sh release` repackage the accepted,
  stapled app as `Quant-macos-arm64.zip` with SHA256
  `Quant-macos-arm64.zip.sha256`, and `scripts/store/macos/verify.sh --mode
  release` expands that final ZIP in private temporary storage and verifies
  its checksum, single top-level `Quant.app`, no symlinks or credential-looking
  files, arm64 bundle metadata, embedded profile, `stapler validate`, Gatekeeper
  `spctl` acceptance and nested `codesign --verify --deep --strict`.

Traps on `EXIT INT TERM` restore the existing keychain search list and default
keychain, delete the ephemeral keychain, remove the private temporary signing
stage and remove any partial output directory on failure. Cleanup failures fail
the run and cleanup is verified. On success `sign.sh` keeps the verified
`quant-macos-artifact` directory containing only `Quant-macos-arm64.zip` and
`Quant-macos-arm64.zip.sha256` on the runner through the final `verify.sh`
check. The workflow's final `if: always()` step then removes
`$RUNNER_TEMP/quant-macos-signing.*`, `$RUNNER_TEMP/quant-macos-op`,
`$RUNNER_TEMP/quant-macos-artifact`, `$RUNNER_TEMP/quant-macos-build.*` and
`.leptoskit/macos` unconditionally, including on failure or cancellation. No
keychain, signing certificate, provisioning profile credential, notarization
log, build output, ZIP or evidence is uploaded as an Actions artifact,
attached to a GitHub Release or left on the runner; the workflow has no
`actions/upload-artifact` step. The signed flow prints only the notarization
submission ID and final ZIP SHA-256 as safe evidence; raw signing, package,
notarization and verification command output is never echoed. Record the
checked-out commit, pinned toolchain and SDK, architecture `arm64`,
notarization submission ID, reviewed log result and final ZIP SHA-256 in the
private release record.

## Manual runs and offline checks

Default manual unsigned dry run on `main` (the only manual mode; it never
receives credentials, an environment, a keychain or signing material and uploads
no artifact):

```sh
gh workflow run macos-store.yml --ref main
```

Both manual and signed builds use the checked-in `build.json` counter; there
is no independent workflow build-number input or hardcoded Mac build. Follow
[the release runbook](../release.md) for changesets, preparation, tags, manual
replacement increments and the Apple 1.0 build 1 exception. Never retag an
existing release. Signed verification runs automatically when a stable GitHub
release is published.
There is no manual signed dispatch path and no public upload.

The offline test suite uses Bash fixtures and mock tools; it needs no signing
secrets and runs without MonoSecret or the 1Password CLI installed. It performs
no real builds, downloads, network calls, notarization or real signing. It
checks workflow policies, absence of Actions artifact upload and other uploads,
the trusted inline guard, main-only unsigned dry run, protected environment
gating, build-before-secrets ordering, the isolated MonoSecret manifest and
optional env-only ephemeral token scope, the pinned 1Password installer
(checksum before any extraction, only `op`/`op.sig`, version), unsigned and
prepared builds, Developer ID signing/notarization/stapling/Gatekeeper
ordering, accepted-only repackaging as `Quant-macos-arm64.zip`, SHA256 as safe
evidence with only the submission ID and SHA-256 printed, raw output
suppression, credential non-leakage, unconditional cleanup of the verified ZIP
on the runner and other signing material, `--unsigned` tool checks without
MonoSecret or `op`, cleanup on failure and, only when MonoSecret 0.5.4 is
installed, the actual scoped run probe with token scrubbing:

```sh
bash scripts/tests/test-macos-store.sh
actionlint .github/workflows/macos-store.yml
git diff --check
```

Limits: these offline checks prove the workflow, scripts and manifest contract
without performing a real Developer ID signature, notarization submission,
network request, build or Gatekeeper assessment. A real signed release still
requires the protected `macos-store` environment, real Apple credentials and
network access to Apple's notary service; the installed-build acceptance,
clean-Mac testing and macOS 14 minimum-support proof in
[`../deployment-plan.md`](../deployment-plan.md) section 8 remain owner gates
before public website distribution.
