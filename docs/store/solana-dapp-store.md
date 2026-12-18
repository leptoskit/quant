# Android / Solana dApp Store listing draft

**Status:** draft only. Submission and release are manual; this draft and the
store workflows do not upload or submit. At the base revision, the repository
contains **no Solana functionality**. This file records an accurate
listing draft in case the store confirms that a self-hosted, non-wallet phone
collector is eligible, but eligibility and the current Solana dApp Store
requirements are open blockers. The Android phone app is also a development
build at the base revision.

## Eligibility warning (resolve before any submission)

- There is no Solana SDK/dependency, wallet connection, transaction signing,
  token, NFT, dApp browser bridge, or on-chain data in this repository at the
  base. The Android package is the same `dev.leptoskit.quant` phone collector
  documented in `docs/phone.md` and `platforms/android`.
- Do not describe whelmo as a Solana wallet or dApp, and do not add wallet or
  blockchain claims to satisfy a listing. If the Solana dApp Store requires
  Solana-specific functionality for eligibility, this listing must not be
  submitted.
- The store's current publisher portal format, signing/packaging rules, review
  categories, and field character limits are not stored in this repository and
  were not fetched (no network was used for this patch). Verify them online
  before using this draft. The caps below are conservative drafting caps
  (30/80/4000), not claimed Solana limits.

## Store facts to keep on the publisher record

- Package/application id: `dev.leptoskit.quant`
- Android min SDK 26, target/compile SDK 36; packaged ABI scope is currently
  `arm64-v8a` only (`docs/deployment-plan.md:707-709`)
- Current app version: `1.0.0` (set from `leptoskit.toml` during build; the
  checked-in `build.json` counter supplies the phone Android versionCode, the
  separate Wear OS AAB uses its own reserved code, and the Play code history
  stays shared with the phone and Wear OS tracks; never retag an existing
  release)
- Support URL: proposed `https://whelmo.com/support`; privacy policy URL:
  proposed `https://whelmo.com/privacy`. The custom domain `whelmo.com` is
  purchased, but these links are proposed store fields, not claims that either
  page is already live; deploy and verify both HTTPS URLs and their content
  before submission (see `docs/deployment-plan.md` section 12).

## Listing draft

### App name (draft cap 30 characters)

```text
whelmo Phone Collector
```

### Short description (draft cap 80 characters)

```text
Local, private, specific: collect for your own whelmo vault.
```

### Full description (draft cap 4000 characters)

```text
Make sense of your life. whelmo for Android is a local, private, and specific phone collector for a whelmo vault on your own computer. It records the readings you allow, queues them in an encrypted local spool while offline, and delivers them to your vault over TLS pinned to the pairing link's certificate fingerprint. It is a companion app, not a standalone service, and creates no whelmo account or cloud vault.

SOLANA FUNCTIONALITY
At this revision, whelmo is not a Solana wallet, dApp or transaction tool. The Android package contains no Solana SDK, wallet connection, transaction signing, token, NFT, staking, swap or on-chain data, and asks for no wallet credentials or seed phrases.

PAIRING PREREQUISITES
- A whelmo vault and daemon running on your computer and reachable from the phone directly or through a configured relay.
- A quant://link from quant link on the computer or Connect a phone in desktop whelmo.
- Open the link or paste it into whelmo, review the Connect card, tap Connect, then approve the matching code and write scopes on your computer. Opening a link alone does not pair a phone.
- The app does not scan QR codes or request camera permission; open the link with the phone's camera or another reader.

WHAT THE COLLECTOR RECORDS (ONLY WITH YOUR PERMISSION)
- Location fixes (location.fix).
- App usage and screen/lock state on Android (apps.focus, device.state), requiring Usage Access.
- Battery level, charging, low-power and thermal state (device.battery, device.power).
- Health Connect records you allow, such as heart rate, resting heart rate, HRV, SpO2, steps, sleep, workouts, skin temperature, calories, distance and floors.
- Steps and motion activity where granted (health.steps, motion.*).
- Readings from paired Bluetooth health sensors (heart rate, HRV, SpO2, skin temperature and generic sensor.ble.*) where Bluetooth is granted.

By default the phone pairs as a write-only collector using write scopes that do not grant read access. Each permission is requested separately when you enable that source. Turning off Collect stops capture and discards incoming readings.

OPTIONAL VAULT AND ASK TABS
You can request a separate companion identity with its own key and an owner-approved grant:
- Vault (summary scopes): browse permitted streams and view bounded counts, averages, durations and units over 24 hours or 7 days. Vault shows permitted summaries, not raw records, text or media, and does not receive your passphrase.
- Ask (companion:write): send a question to an approved agent in your vault and read the agent's submitted reply and citations once that agent answers. whelmo does not invent a reply.
Either capability can work alone, changes need owner approval, and collection and delivery do not depend on either. Companion results are kept in memory only.

PRIVACY AND STORAGE
- Undelivered readings sit in an encrypted SQLCipher spool. Its key is kept in the Android Keystore on this phone, and the app opts out of Android backup and device-to-device transfer.
- Requests are signed with the phone's own Ed25519 key and sent over TLS pinned to the certificate fingerprint in the pairing link. The app accepts addresses supplied by a pairing link.
- Delivered data lives in your vault on your own computer. A configured relay carries encrypted traffic end to end without receiving your vault key. The app requires no account and includes no advertising or analytics.
- Uninstalling deletes local app data on the phone. Readings already delivered remain in your vault until you delete them there. Revoking the phone's grant on the computer stops the vault accepting the phone; it does not delete readings already delivered.

CURRENT LIMITS
This is an early development build. Collection stops when you swipe the app away or restart the phone until you open it again. The app does not record calls or ambient microphone audio.

whelmo is open source under the Unlicense. Source, phone guide and support are at github.com/leptoskit/whelmo.
```

## Privacy and review prerequisites (not completed by this patch)

| Requirement | Status / action | Evidence |
| --- | --- | --- |
| Store eligibility for a non-Solana app | Open. Obtain a policy decision before packaging; do not invent Solana functionality to qualify. | Repository-wide search at base; no Solana integration in `Cargo.toml`, `Cargo.lock`, `platforms/android`, or `crates/quant_phone` |
| Current Solana dApp Store policy, format, field limits and review rules | Open. Verify in the publisher portal/policy pages online; none are stored in the repo and no network was used here. | `docs/deployment-plan.md:643-647` requires verifying current store requirements |
| Android signed package and technical release gates | Open. Same package `dev.leptoskit.quant`, target API 36/min SDK 26, ARM64-only; signed upload artifact, version code, foreground-service observation on Android 14+, 16 KB page check and device measurements all remain open. If the store requires a different artifact format or signing chain, verify that separately. | `platforms/android/app/build.gradle.kts:30-69`, `docs/deployment-plan.md:54,617-628,651-725` |
| Android privacy and permission declarations | Open. Health Connect, background location, Usage Access, Bluetooth and notifications must match the store's current sensitive-permission and health/data forms; recheck current policy online. | `platforms/android/app/src/main/AndroidManifest.xml:9-36`, `docs/phone.md:40-58,363-389` |
| Reviewer access to a useful state | Open. A reviewer needs a reachable whelmo vault and owner approval; prepare safe synthetic-vault instructions and do not commit pairing links or credentials. | `docs/phone.md:254-325`, `docs/deployment-plan.md:876-891` |
| Public privacy and support URLs | Open. Proposed store links are `https://whelmo.com/support` and `https://whelmo.com/privacy` on the purchased `whelmo.com` domain. Deploy the landing site, verify both HTTPS URLs return the intended pages, and record the verified links before submission; this draft does not claim they are already live. | `docs/deployment-plan.md` section 12, `crates/landing_app/src/routes/privacy.rs`, `crates/landing_app/src/routes/support.rs` |
| Physical-device and exact-revision evidence | Open. Repeat the emulator checks and physical-device permission/background/battery/thermal tests on the exact candidate; the recorded pilot is on an earlier revision. | `docs/deployment-plan.md:859-891`, `docs/phone.md:494-514` |
