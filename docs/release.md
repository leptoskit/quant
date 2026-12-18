# Release version and build synchronization

whelmo has one application version and one checked-in build counter:

- `Cargo.toml` `[workspace.package].version` is the sole Cargo workspace
  version. Every workspace crate inherits it (`version.workspace = true` or
  `version = { workspace = true }` in `crates/quant_app/Cargo.toml`). Do not
  replace inherited crate versions with literals.
- `Cargo.lock` carries the matching version for every workspace package.
- `leptoskit.toml` `[app].version` matches the workspace version.
- `build.json` contains the positive integer `{"build": N}` used as the shared
  store build number for iOS/macOS `CFBundleVersion` and the phone Android
  `versionCode`. It never resets when the semantic version changes.

`monochange.toml` declares the private Cargo package `quant_app` as the sole
`primary` release owner. Its `versioned_files` stamp the root `Cargo.toml`
`workspace.package.version`, `leptoskit.toml` `app.version`, and every
inherited workspace entry in `Cargo.lock`; its `values.build` counter reads and
increments `build.json` by one on every prepared release with `reset = "never"`.

The Wear OS watch AAB is built outside the phone Android workflow and uses
separate reserved codes in the release record, never the phone's `build.json`
code.

## Changeset

Record release intent in `.changeset/<name>.md` targeting `quant_app`:

```md
---
quant_app: patch
---

# Summarize the user-visible fix

Explain what changed and why.
```

Use `patch`, `minor`, or `major` (or a configured type such as `fix`/`feat`).
Keep one release intent per file and do not edit the version or build files by
hand for a normal release.

## Prepare

Preview, then prepare the release locally with monochange 0.26.0:

```sh
monochange preview --diff
monochange prepare
```

For a patch changeset from `1.0.0` build `1`, preparation plans `1.0.1`, sets
`build.json` to `{"build": 2}`, consumes the changeset, and writes the
release record under `.monochange/releases/`. Review the diff to confirm only
`Cargo.toml`, `Cargo.lock`, `leptoskit.toml`, `build.json`, the consumed
changeset, and `.monochange/releases/` changed; no workspace crate manifest
should be rewritten. Commit the release preparation on `main`. Preparation does
not build, sign, publish, upload or tag anything.

## Tag

Tag the committed release preparation on `main` with a stable
`vMAJOR.MINOR.PATCH` tag (`v1.0.1` for the example above), then publish the
GitHub release. Store workflows verify the release tag, `leptoskit.toml`
`app.version` and `Cargo.toml` `workspace.package.version` agree, and read
`build.json`; mismatches fail before protected secrets are used. A manual
`workflow_dispatch` is still an unsigned, credential-free dry run. Publishing
the tag or release does not upload or submit to a store.

Never retag an existing release: published tags and GitHub releases are
immutable. Do not move, delete or re-create a tag to replace an artifact. If a
published release must be replaced, commit the next build counter (and a new
version/changeset when the old version stays published) on `main` and publish a
new tag/release from that commit.

## Manual replacement increments

Both Apple and Play reject reusing a consumed version/build pair or code. If a
build must be replaced before its semantic version is tagged, edit only
`build.json` and increment `build` to the next unused positive integer, then
commit it before tagging or rebuilding. Never reuse or decrement a value, and
do not prepare a release without a changeset just to bump the counter. The
same counter is shared by iOS/macOS and phone Android, so a manual increment
also advances the next prepared release's build number. Never retag an existing
release; after a tag is published, commit the higher counter and publish a new
tag without moving or recreating the existing one.

## Apple 1.0 exception

The uploaded Apple iOS and macOS 1.0 build 1 predates this checked-in counter
baseline. The repository records it as version `1.0.0` with `build.json`
`{"build": 1}`; that pair is already consumed and must not be uploaded again.
For any replacement of 1.0, manually increment `build.json` to `2` (or higher)
first. The first normal prepared release after this baseline increments the
counter automatically (for example, `1.0.1` gets build `2`).

## Play code history

Android phone `versionCode` is the checked-in `build.json` `build`, and the
phone store workflow, generation and verification read that value rather than
a workflow input or repository variable. The Wear OS watch AAB is built
separately using a separate `WATCH_VERSION_CODE` reserved in the release
record; keep separate Wear OS codes and the phone code in the release record
and Play code history, and never upload both targets with the same code. Play
codes are consumed permanently across the shared `dev.leptoskit.quant` listing,
including the phone and Wear OS tracks, test tracks and uploaded-but-unreleased
bundles. Before any Play or Wear OS upload (and before manually incrementing
`build.json` for a phone replacement), check the Play Console history and
record the consumed codes in the private release record. The next code must be
positive, at most 2,100,000,000, higher than every previous code for that form
factor, and unused across the entire listing. No Play code is recorded as
uploaded at the 1.0 baseline; if any test or manual upload has already consumed
a code, raise `build.json` above it manually before building and never retag an
existing release to replace a consumed build.
