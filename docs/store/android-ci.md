# Android store CI

This workflow is the signing and verification layer for the whelmo phone
artifacts. It does not modify the app's Gradle build or `leptoskit.toml`, and
it never calls a Google Play or Solana store API. It has two destinations:

- **Google Play:** build the signed phone AAB and verify package, version, SDK
  levels, ABI, archive contents and upload certificate with the pinned
  LeptosKit CLI, `scripts/VerifyAndroidBundle.java` and bundletool. The verified
  AAB, checksum and secret-free metadata are uploaded as a GitHub Actions
  artifact for an operator to submit manually. The workflow does not create a Play draft,
  submit for review, touch the store listing or icon, create a production
  release or perform any public rollout.
- **Solana dApp Store:** build the phone APK signed with a dedicated Solana
  dApp Store keystore (distinct from the Google Play upload key), verify it,
  and upload the APK, checksum and secret-free metadata as a GitHub Actions
  artifact. This workflow does **not** submit to the Solana Publisher Portal.
  The eligibility, policy and signing-chain questions in
  [`solana-dapp-store.md`](solana-dapp-store.md) remain open, including the
  fact that the base revision has no Solana functionality; do not cross-list
  until the owner resolves them.

The workflow is `.github/workflows/android-store.yml`. Its scripts live under
`scripts/store/android/`, and its offline tests are
`scripts/tests/test-android-store.sh`. All helpers use Bash, jq, Android SDK
and JDK tools.

## Trigger, Trusted inline guard and source guarantees

Signed store work runs only when GitHub publishes a release:

- The trigger is `release: types: [published]`, not tag pushes, pull requests,
  schedules or repository dispatch.
- The release must be non-draft and non-prerelease. Its tag must be a stable
  `vMAJOR.MINOR.PATCH` tag matching `[app].version` in `leptoskit.toml` and
  `Cargo.toml` `workspace.package.version`. The signed Android build uses the
  checked-in `build.json` counter as `versionCode` instead of an independent
  workflow input or repository variable.
- Before any repository script or candidate build executes, a trusted inline
  guard shell step in the workflow verifies that the published stable release tag
  resolves to `GITHUB_SHA` and that the commit is carried by the default branch
  (`main`). The trusted inline guard rejects mismatched refs, missing tags,
  non-main commits and draft or prerelease metadata. The published stable
  release tag resolves to main before candidate code runs. The subsequent
  credential-free `validate-release.sh` step also checks the checked-in
  `build.json` counter and workspace/application version match before any
  protected signing environment is used.
- Every checkout uses the immutable event commit `ref: ${{ github.sha }}` with
  `persist-credentials: false`. The workflow never checks out a release tag,
  branch name, workflow input or other arbitrary input ref. Only after the
  inline guard succeeds does it run `scripts/store/android/validate-release.sh`
  and the build jobs.
- The two signing jobs run on separate runners from the validated commit, with
  no Gradle or Cargo cache shared with another branch, and in separate
  protected environments.
- `workflow_dispatch` is **main-only and unsigned credential-free dry run
  only**. It must run from `refs/heads/main` and requires `dry_run: true` (the
  default). It has no protected environment, no secrets, no MonoSecret step,
  no signing credentials and no build or artifact upload; it validates the
  package, version, versionCode and Gradle signing/build contract for both
  targets and exits. A manual run from another ref or with `dry_run: false`
  fails before checkout.

The workflow has top-level and per-job `permissions: contents: read`. It never
writes GitHub contents, releases, pull requests or packages. A single
`concurrency: android-store` group with `cancel-in-progress: false` prevents
overlapping store builds. All `uses:` actions are pinned to full commit SHAs.

## Actual build and signing path

The supported phone release build in this repository is:

```sh
BUILD_VERSION_CODE=$(jq -r '.build' build.json)
leptoskit --app-target android build --release --build-number "$BUILD_VERSION_CODE"
```

`platforms/android/app/build.gradle.kts` reads `versionName` from the generated
`.leptoskit/android/version.properties`, takes `versionCode` from
`leptoskit.versionCode` (the checked-in `build.json` counter passed as the
`--build-number` value), and defines the release
signing config from `LEPTOSKIT_ANDROID_KEYSTORE`,
`LEPTOSKIT_ANDROID_KEYSTORE_PASSWORD`, `LEPTOSKIT_ANDROID_KEY_ALIAS` and
`LEPTOSKIT_ANDROID_KEY_PASSWORD`. The pinned LeptosKit CLI 0.5.1 accepts
`LEPTOSKIT_ANDROID_KEYSTORE_BASE64` instead of a keystore path and writes the
decoded keystore to a private temporary file for that build, so no keystore is
placed in the checkout. Gradle writes the signed AAB to
`platforms/android/app/build/outputs/bundle/release/app-release.aab` and the
signed APK to
`platforms/android/app/build/outputs/apk/release/app-release.apk`.

The scripts refuse to continue if `platforms/android/app/build.gradle.kts` no
longer carries that signing contract, the package id
`dev.leptoskit.quant`, `minSdk = 26`, `targetSdk = 36` or `compileSdk = 36`.
The Solana job gives the same supported build only its isolated
`LEPTOSKIT_SOLANA_*` values, remapped to Gradle's `LEPTOSKIT_ANDROID_*`
inputs for that one child process; it does not reuse the Play upload key and
rejects Play signing variables. The Play job rejects Solana signing variables.
If the supported build or signing contract
needs a change outside this workflow's scope, stop and update the build/Gradle
code deliberately rather than adding a second build path here.

The toolchain is pinned:

- LeptosKit CLI `0.5.1` from `scripts/install-leptoskit-cli.sh`, which checks
  the published release archive SHA-256 and repository SDK pin.
- JDK 17 via `actions/setup-java`, Rust targets `aarch64-linux-android` and
  `wasm32-unknown-unknown` from `rust-toolchain.toml`.
- Android SDK platform 36, build-tools 36.0.0, NDK `27.1.12297006`, CMake
  `3.22.1` (the pinned LeptosKit 0.5.1 Android release setup).
- bundletool `1.18.3` for `scripts/VerifyAndroidBundle.java`.
- Monosecret `0.5.4` and 1Password CLI `2.41.1` (the installer script is
  fetched from Monosecret commit `3412d329b0fa1faa3fd2ef9f2866da2924404c21`
  and checked against its pinned SHA-256).

## MonoSecret scopes and protected environments

The only checked-in secret manifest is the isolated
[`scripts/store/android/monosecret.toml`](../../scripts/store/android/monosecret.toml).
It uses the 1Password provider `onepassword+token://quant` and reads the
signing values from the item **`android-store`** in the **`quant`** vault.
Profiles use `inherit = false` with `required = true` defaults, so no profile
inherits another profile's values or declarations. There are exactly two
isolated signing scopes; no Play API service-account profile exists:

| Profile | Job/step | Fields resolved from `quant/android-store` |
| --- | --- | --- |
| `play_build` | Play AAB signing build | `LEPTOSKIT_ANDROID_KEYSTORE_BASE64`, `LEPTOSKIT_ANDROID_KEYSTORE_PASSWORD`, `LEPTOSKIT_ANDROID_KEY_ALIAS`, `LEPTOSKIT_ANDROID_KEY_PASSWORD` |
| `solana_build` | Solana APK signing build | `LEPTOSKIT_SOLANA_KEYSTORE_BASE64`, `LEPTOSKIT_SOLANA_KEYSTORE_PASSWORD`, `LEPTOSKIT_SOLANA_KEY_ALIAS`, `LEPTOSKIT_SOLANA_KEY_PASSWORD` |

Each profile also declares `OP_SERVICE_ACCOUNT_TOKEN` as an optional
(`required = false`), env-only (`providers = ["env"]`) ephemeral
(`ephemeral = true`) secret. It is not a `quant/android-store` field and is
never fetched from 1Password.

The workflow calls `monosecret --file scripts/store/android/monosecret.toml
--reason ... run --profile <profile> --include ... -- <script>` with explicit
`--include` flags naming only the four intended signing fields for that job.
The 1Password service account token is present only in the environment of
those `monosecret run` steps, never in a script argument, artifact, metadata
file, log or checkout file. Because `OP_SERVICE_ACCOUNT_TOKEN` is ephemeral and
excluded from `--include`, MonoSecret scrubs it from the build subprocess
environment even though the token was present on the parent `monosecret`
process. `scripts/store/android/build-and-verify.sh` also fails closed at
entry if `OP_SERVICE_ACCOUNT_TOKEN` is present at all, before sourcing
`common.sh` or any other script. Monosecret resolves only the selected profile
and the explicitly included fields, and the build scripts also reject
credential variables belonging to the other signer.

Configure two **protected GitHub environments** before enabling signing:

| Environment | Used by | Required protection |
| --- | --- | --- |
| `android-play-review` | Play AAB signing build job | Required reviewers (owner/release approver); deployment branches/tags limited to `main` and the stable release tag pattern `v*`; environment secret `OP_SERVICE_ACCOUNT_TOKEN` |
| `android-solana` | Solana APK signing build job | Required reviewers; deployment branches/tags limited to `main` and `v*`; environment secret `OP_SERVICE_ACCOUNT_TOKEN` |

Use a 1Password service account token that can read only the `quant` vault's
`android-store` item (or one dedicated token per environment for rotation).
Do not put vault values in repository secrets, variables, environment files
or workflow files. The environment secret's name is `OP_SERVICE_ACCOUNT_TOKEN`.
The `workflow_dispatch` dry-run job uses no environment and no secret.

## Credential and release checklist

Set these **non-secret repository variables** (or pass the corresponding
certificate inputs for a manual dry run):

| Variable | Must be |
| --- | --- |
| `ANDROID_UPLOAD_CERT_SHA256` | Expected SHA-256 fingerprint of the Play upload certificate (64 hex characters; colons/spaces are normalized). Required for a release signing run only. |
| `ANDROID_SOLANA_UPLOAD_CERT_SHA256` | Expected SHA-256 fingerprint of the dedicated Solana dApp Store signing certificate. It must differ from the Play fingerprint. Required for a release signing run only. |

The version code is not a repository variable or workflow input. The scripts
read the checked-in `build.json` `build` counter from the validated commit and
require it to be a positive integer `1..2,100,000,000`; preparation and manual
replacement increments update that file as described in the
[release runbook](../release.md). Keep the Play code history: codes are
consumed permanently across the shared `dev.leptoskit.quant` listing (phone and
Wear OS, test tracks and uploaded bundles), and a replacement build must use a
higher unused counter value. The Wear OS watch AAB is built separately with its
own `WATCH_VERSION_CODE` reserved in the release record; keep separate Wear OS
codes from the phone code and never retag an existing release.

Populate these fields in the `quant` vault's `android-store` item (field labels
must match the environment variable names Monosecret injects):

| Field label | What to store | Check before first run |
| --- | --- | --- |
| `LEPTOSKIT_ANDROID_KEYSTORE_BASE64` | Base64 of the Play upload keystore (single base64 string; `base64 -w0 upload.jks`). | Same package `dev.leptoskit.quant` and upload identity as Play App Signing; keystore lives outside the repository. |
| `LEPTOSKIT_ANDROID_KEYSTORE_PASSWORD` | Play upload keystore password. | Password matches the keystore; not a debug-key password. |
| `LEPTOSKIT_ANDROID_KEY_ALIAS` | Play upload key alias. | Not `androiddebugkey`; matches the keystore entry. |
| `LEPTOSKIT_ANDROID_KEY_PASSWORD` | Play upload key password. | Matches the alias's key entry. |
| `LEPTOSKIT_SOLANA_KEYSTORE_BASE64` | Base64 of a **separate** Solana dApp Store signing keystore (`base64 -w0 dappstore.jks`). | Keystore is distinct from the Play upload key; expected fingerprint is `ANDROID_SOLANA_UPLOAD_CERT_SHA256`; Solana store eligibility is confirmed before any portal submission. |
| `LEPTOSKIT_SOLANA_KEYSTORE_PASSWORD` | Solana signing keystore password. | Matches the keystore; rotate independently of the Play key. |
| `LEPTOSKIT_SOLANA_KEY_ALIAS` | Solana signing key alias. | Not `androiddebugkey`; matches the keystore. |
| `LEPTOSKIT_SOLANA_KEY_PASSWORD` | Solana signing key password. | Matches the alias's key entry. |

Also check:

- [ ] `docs/store/google-play.md` and `docs/store/solana-dapp-store.md`
  prerequisites are not silently treated as complete; the workflow fails
  closed on missing or malformed `build.json`, workspace/application version
  mismatch, missing or equal certificate fingerprints, missing credential
  fields, wrong package/version, wrong tag/main ancestry or an unexpected
  signing certificate before secrets.
- [ ] The release record contains the exact commit, `app.version`, checked-in
  `build.json` version code, Play code history, upload certificate
  fingerprints, artifact SHA-256 values and a reference to the GitHub Actions
  signing run. Keep signing material and vault credentials out of logs,
  metadata and artifacts.
- [ ] No keystore, keystore password, vault token, local `.env`,
  `keystore.properties`, `*.jks`, `*.keystore`, `*.p12` or temporary signing
  file is committed or included in an artifact. Artifact staging accepts only
  the expected signed `.aab`/`.apk`, its `SHA256SUMS` and `metadata.json`;
  `scripts/store/android/check-archive.sh` also rejects duplicate ZIP entries,
  path traversal and signing-material filenames using the JDK jar tool.
- [ ] Protected environment reviewers are set and the deployment branch/tag
  rules allow only `main` and stable `v*` release tags. A manual dry run does
  not use either environment or any signing credential.

## Verification safeguards

`scripts/store/android/verify-artifacts.sh` checks:

- Archive: readable ZIP/JAR, non-empty, no duplicate entries, no path
  traversal, no signing-material filenames.
- AAB: runs `scripts/VerifyAndroidBundle.java` with bundletool 1.18.3, which
  validates the bundle manifest and signatures, requires one verified signer
  with the expected SHA-256 fingerprint, package `dev.leptoskit.quant`,
  matching version name/versionCode, min SDK 26, target SDK 36, non-debuggable,
  `arm64-v8a` only, the expected guest container and no duplicate archive/
  guest entries; the script also binds the reported hash to the file bytes.
- APK: runs `apksigner verify --verbose --print-certs` and `aapt2 dump
  badging`, requires APK Signature Scheme v2/v3, exactly one signer matching
  the expected fingerprint, the expected package/version/versionCode, min SDK
  26, target SDK 36, non-debuggable and only `arm64-v8a`.
- Both: the pinned build command actually ran, the repository is clean, the
  staged artifact is outside the checkout and byte-identical to the verified
  build output, and packaging refuses extra files, symlinks or secret
  environment variables.

`scripts/store/android/build-and-verify.sh --dry-run` validates the package,
workspace/application version, checked-in `build.json` versionCode, clean
commit, Gradle signing/build contract and empty external output directory while
requiring that no signing credential variable is present. It invokes no build,
no signing tool and no artifact staging.

## Manual dry run and release

To rehearse the preflight, run the workflow by hand from `main` with the
default `dry_run: true` and the certificate fingerprints configured. No
credentials, environments or secrets are needed or exposed; it validates both
targets' contract and uploads no artifacts. `dry_run: false` and non-main refs
are rejected.

To release, merge and verify the candidate on `main`, create/publish a stable
GitHub release tag `v<app.version>` (not a draft or prerelease) from a commit
whose `build.json` carries the next unused version code and whose certificate
fingerprints are configured, and approve the protected environments. Never
retag an existing release to replace a published build. See the
[release runbook](../release.md) for changeset preparation, tags, manual
replacement increments, separate Wear OS codes and Play code history. The
trusted inline guard verifies the published tag resolves to the validated main
commit before repository code runs. After the
run, download the verified GitHub Actions artifact and submit it through the
appropriate store console manually only after the release gates and console
declarations are complete. If a build or verification fails, fix the inputs or
signing setup and use a fresh higher version code where applicable; do not
reuse a consumed code or roll back by tagging an older commit. Keep the failed
run's public evidence and rotate any exposed credential.

## Offline tests

Run the offline test suite without credentials, network, downloads, builds or
real store actions:

```sh
bash scripts/tests/test-android-store.sh
```

The tests use temporary fixture repositories, synthetic archives created with
JDK tools and mocked Java/apksigner/aapt2/leptoskit tools. They check workflow
policies and action pins, the trusted inline guard ordering and checkout
restrictions, explicit per-job `--include` lists, the isolated two-profile
MonoSecret manifest and its optional env-only ephemeral
`OP_SERVICE_ACCOUNT_TOKEN` declaration, main-only credential-free unsigned dry
runs, release/tag/main gating, package/version/signer failures, artifact
duplicate/signing-material checks, build/sign staging isolation, packaging
metadata, and that staged artifacts and logs contain no signing secrets. When
the `monosecret` CLI is available, an offline dummy fixture using only the
`env` provider (no 1Password, network or real secrets) runs the real CLI to
prove that the excluded ephemeral `OP_SERVICE_ACCOUNT_TOKEN` is scrubbed from
the child environment while only the intended signing fields remain.
