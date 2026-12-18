# Apple App Store listing draft

**Status:** draft only. Submission and release are manual; this draft and the
store workflows do not upload, submit, or publish. Apple iOS/macOS 1.0 build 1
was uploaded manually as the existing baseline recorded under version
`1.0.0` and `build.json` `{"build": 1}`; replacements must use a higher
counter as described in [the release runbook](../release.md), and an existing
release tag is never retagged. The listing
remains a manual draft and the review, acceptance and availability gates in
[`docs/deployment-plan.md`](../../docs/deployment-plan.md) remain open.

## Store facts to keep on the console record

- Bundle id: `dev.leptoskit.quant`
- Existing Apple shared iOS/macOS record: `6848247378`. The record accepted the
  app name `whelmo` exactly. Both drafts are manual release; this draft does
  not assert the record's current review or availability status, so verify
  App Store Connect before submission.
- Current plist version/build: `1.0.0` / `1` (generated build reads the
  checked-in `build.json` counter; Apple iOS/macOS already uploaded 1.0 build
  1, so replacements must manually increment the counter as described in
  [the release runbook](../release.md))
- Minimum iOS: 17.0 (`docs/phone.md:202-205`, `docs/deployment-plan.md:630-635`)
- Device family: iPhone companion collector; Apple Watch is a separate watchOS
  development package and must not be promised in this phone listing.
- Support URL: proposed `https://whelmo.com/support`; privacy policy URL:
  proposed `https://whelmo.com/privacy`. The custom domain `whelmo.com` is
  purchased, but these links are proposed store fields, not claims that either
  page is already live; deploy and verify both HTTPS URLs and their content
  before submission (see `docs/deployment-plan.md` section 12).

## Listing draft

### App name (max 30 characters)

```text
whelmo
```

### Subtitle (max 30 characters)

```text
Local, private, specific.
```

### Promotional text (max 170 characters)

```text
Make sense of your life. whelmo for iPhone sends the readings you allow to your own local, private whelmo vault. Pairing needs your vault link and your approval.
```

### Keywords (max 100 characters)

```text
whelmo,collector,privacy,health,vault,location,personal,local,data,selfhosted
```

### Description (max 4000 characters)

```text
Make sense of your life. whelmo for iPhone is a local, private, and specific collector for a whelmo vault running on your own computer. It sends the location, health, motion and power readings you allow to that vault, keeping an encrypted local spool while offline. It is a companion app, not a standalone service, and does not create a whelmo account or cloud vault.

PAIRING PREREQUISITES
- A whelmo vault and daemon running on your computer and reachable from the iPhone over your local network or through a configured relay.
- A quant://link from quant link on the computer or Connect a phone in desktop whelmo.
- Open the link or paste it into whelmo, review the vault destination, tap Connect, then approve the matching pairing code and write scopes on your computer. Opening a link alone does not pair a phone or replace a vault; you choose Connect and approve the code.
- whelmo does not scan QR codes and requests no camera permission.

WHAT THE IPHONE COLLECTOR RECORDS (ONLY WITH PERMISSION)
- Location fixes while in use, or background updates when you grant Always Allow (location.fix).
- Lock and unlock events in device.state while whelmo is running. iOS does not let apps see which other apps were in front, so there is no apps.focus capture.
- Battery level, charging, low-power mode and thermal state (device.battery, device.power).
- Apple Health records you allow, such as heart rate, HRV, SpO2, steps, sleep, workouts and wrist temperature.
- Step counts and motion activity where granted (health.steps, motion.*).
- Readings from paired Bluetooth health sensors (heart rate, HRV, SpO2, skin temperature and sensor.ble.*) where Bluetooth is granted.

By default the iPhone pairs as a write-only collector using write scopes; those scopes do not grant read access to vault data. Permissions are requested separately when you choose a source. Turning off Collect on this phone stops capture and discards incoming readings.

OPTIONAL VAULT AND ASK TABS
You can request a separate companion identity with its own key and owner-approved grant:
- Vault (summary scopes): browse permitted streams and view bounded counts, averages, durations and units over 24 hours or 7 days. Vault shows permitted summaries, not raw records, text or media, and does not receive your passphrase.
- Ask (companion:write): send a question to an approved agent and read the agent's submitted reply and citations once that agent answers. whelmo does not invent a reply.
Either capability can work alone, changes need owner approval on your computer, and collection works without either. Companion results stay in memory only.

PRIVACY AND STORAGE
- Undelivered readings sit in an encrypted SQLCipher spool. The key stays in this iPhone's keychain for this device only, and the app excludes Application Support from iCloud and computer backups when it starts.
- Requests are signed with the phone's own Ed25519 key and sent over TLS pinned to the vault certificate fingerprint from the pairing link. The app accepts addresses supplied by a pairing link.
- Delivered data lives in your own vault on your computer. A configured relay carries encrypted traffic end to end; it does not receive your vault key. The app requires no account and includes no advertising or analytics.
- Uninstalling deletes local app data on the phone. Readings already in the vault remain there until you delete them there. Revoking the phone's grant on your computer stops the vault accepting the phone; it does not delete readings already delivered.

CURRENT LIMITS
This is an early development build. Collection stops when whelmo is swiped away or the iPhone restarts, until you open it again. iOS app usage is limited to lock and unlock events while whelmo runs. The app does not record calls or ambient microphone audio. whelmo's vault, CLI and desktop apps are separate software you run yourself.

whelmo is open source under the Unlicense. Source, phone guide and support are at github.com/leptoskit/whelmo.
```

## Review notes for App Review (draft)

- **App access and pairing:** The iPhone app cannot collect, show Vault stats,
  or use Ask until it pairs with a reachable owner-run whelmo vault and the
  owner approves its pairing code. Its UI is intentionally gated: a fresh
  install has no Collect, Vault, Ask, or permission controls; opening a
  `quant://link` only presents a review card and does not connect on its own.
  Provide App Review with a safe synthetic-vault test procedure (not embedded
  credentials) and explain the prerequisite in the review notes. Evidence:
  `platforms/ios/AppUITests.swift:18-125`, `docs/phone.md:254-325`,
  `platforms/ios/App.swift:219-225`.
- **Health data:** The app reads Apple Health only for the owner's private
  vault, and only with the user's HealthKit permission. It is not a medical
  device, does not diagnose, and does not use health data for advertising.
  Verify the generated Xcode project carries the HealthKit capability and
  purpose strings before submission; the source plist has the Health share
  description (`platforms/ios/Info.plist:37-38`) but no HealthKit entitlement
  file is checked in.
- **Location and Bluetooth background use:** `UIBackgroundModes` declares
  `location` and `bluetooth-central`. Explain in review notes that optional
  Always location keeps the collector updating for the owner's own vault and
  that Bluetooth is used for paired health sensors. Evidence:
  `platforms/ios/Info.plist:32-45`, `docs/phone.md:376-386,516-537`.
- **No accounts/ads/analytics:** At the base revision, the mobile hosts contain
  no account system, advertising or analytics SDK. Evidence: repository search
  at the base; `docs/phone.md:3-6,59-60`.

## Privacy and review prerequisites (not completed by this patch)

| Requirement | Status / action | Evidence |
| --- | --- | --- |
| Signed archive and App Store Connect record | Open. Build a signed device archive with the operator's Apple team/profile outside the checkout for the existing shared iOS/macOS record `6848247378`; current Xcode device build is unsigned, and submission and release remain manual. | `docs/phone.md:159-221,538-541`, `docs/deployment-plan.md:630-641` |
| iOS 17.0 minimum on artifacts | Open. Run `scripts/build-ios.sh device` and `simulator` against the pinned SDK, check the linked app and every native-archive object declares iOS 17.0 or earlier, then exercise the oldest supported iOS version on a signed artifact. | `docs/deployment-plan.md:630-635` |
| Physical-device validation | Open. No physical iPhone, system permission prompt, background/locked run, battery or thermal measurement has been completed; the simulator UI test is not a substitute. | `docs/phone.md:30-38,516-537`, `docs/deployment-plan.md:617-628,873-875` |
| App Privacy answers | Open. Owner completes current App Store Connect privacy answers for location, health/fitness, motion, device/power and any diagnostics; confirm whether data sent only to the user's own server counts as collection under current Apple definitions. Recheck current Apple policy online. | `docs/phone.md:40-58,452-481`, `docs/phone.md:538-541` |
| Export compliance for encryption | Open. The app uses SQLCipher, TLS, and Ed25519; the repo says an export compliance answer for encryption is required, and the checked-in Info.plist has no `ITSAppUsesNonExemptEncryption` answer. Owner/legal must answer accurately. | `docs/phone.md:538-541`, `docs/architecture.md:14-21,27-31` |
| Privacy manifest (`PrivacyInfo.xcprivacy`) | Open. No `PrivacyInfo.xcprivacy` is present in `platforms/ios` at the base; verify current required-reason API/SDK privacy-manifest requirements and add the necessary manifest as a separate release change before submission. | Repository search at base; `platforms/ios/Info.plist:1-46` |
| HealthKit capability/entitlement and purpose strings | Open. Usage strings for Health, Location, Motion, and Bluetooth exist in the source plist; confirm the generated project includes required capabilities/entitlements for HealthKit and background modes on signed archives. | `platforms/ios/Info.plist:32-45`, `docs/phone.md:391-450` |
| Support and privacy policy URLs | Open. Proposed store links are `https://whelmo.com/support` and `https://whelmo.com/privacy` on the purchased `whelmo.com` domain. Deploy the landing site, verify both HTTPS URLs return the intended pages, and record the verified links before submission; this draft does not claim they are already live. | `docs/deployment-plan.md` section 12, `crates/landing_app/src/routes/privacy.rs`, `crates/landing_app/src/routes/support.rs` |
| App Review notes and safe demo path | Open. Reviewers need instructions for running a disposable whelmo vault and approving a phone, or another owner-approved safe test path; do not commit pairing links, keys or owner data. | `docs/phone.md:254-325`, `docs/deployment-plan.md:876-891` |
