# Google Play listing draft

**Status:** draft only. Do not upload or submit. The Android phone app is a
development build at the base revision and the release gates in
[`docs/deployment-plan.md`](../../docs/deployment-plan.md) are open.

## Store facts to keep on the console record

- Package/application id: `dev.leptoskit.quant`
- Current version metadata: app version `0.1.0` (see `leptoskit.toml` and the
  generated build version properties)
- Android min SDK 26, target/compile SDK 36
- Packaged ABI scope: `arm64-v8a` only (`docs/deployment-plan.md:707-709`)
- Host class: phone collector; the Wear OS watch is a separate AAB on a
  dedicated Play track under the same listing (`docs/deployment-plan.md:651-663`)
- Category suggestion for owner confirmation: Lifestyle (not Medical; recheck
  current Play categories before submission)
- Contact/support: public GitHub issue tracker and deployed `/support` URL;
  privacy policy: deployed `/privacy` URL. The final HTTPS origin is not set
  in the repository (`deploy/landing/fly.toml` still has a template app name).

## Listing draft

### App name (max 30 characters)

```text
Quant: Private Phone Collector
```

### Short description (max 80 characters)

```text
Private phone collector for your own encrypted Quant vault.
```

### Full description (max 4000 characters)

```text
Quant for Android is a private phone collector for a Quant vault that you run on your own computer. It records the readings you allow, queues them in an encrypted local spool while offline, and delivers them to your vault over TLS pinned to the pairing link's certificate fingerprint. It is a companion app, not a standalone service, and does not create a Quant account or cloud vault.

PAIRING PREREQUISITES
- A Quant vault and daemon running on your computer and reachable from the phone over your local network, or through a configured relay.
- A quant://link from quant link on the computer or Connect a phone in desktop Quant.
- Open the link on the phone or paste it into Quant. Review the Connect card, tap Connect, then approve the matching pairing code on your computer with the write scopes you choose. Opening a link alone does not pair a phone; you choose Connect and approve the code.
- The app does not scan QR codes and requests no camera permission. Use the phone's camera or another QR reader to open the link.

WHAT THE COLLECTOR RECORDS (ONLY WITH YOUR PERMISSION)
- Location fixes (location.fix).
- App usage and screen/lock state on Android (apps.focus, device.state), requiring Usage Access.
- Battery level, charging, low-power and thermal state (device.battery, device.power).
- Health Connect records you allow, such as heart rate, resting heart rate, HRV, SpO2, steps, sleep, workouts, skin temperature, calories, distance and floors.
- Steps and motion activity where granted (health.steps, motion.*).
- Readings from paired Bluetooth health sensors (heart rate, HRV, SpO2, skin temperature and generic sensor.ble.*) where Bluetooth is granted.
- Watch companion readings only if you pair a Wear OS Quant development build.

By default the phone pairs as a write-only collector using write scopes; those scopes do not grant read access to vault data. Each permission is requested separately when you ask for that source. Turning off Collect on this phone stops capture and discards incoming readings.

OPTIONAL VAULT AND ASK TABS
You can request a separate companion identity with its own key and an owner-approved grant:
- Vault (summary scopes): browse permitted streams and view bounded counts, averages, durations and units over 24 hours or 7 days. Vault shows permitted summaries, not raw records, text or media, and does not receive your passphrase.
- Ask (companion:write): send a question to an approved agent in your vault and read the agent's submitted reply and citations once that agent answers. Quant does not invent a reply.
Either capability can work alone, changes need owner approval on your computer, and collection and delivery work without either. Companion results are kept in memory only.

PRIVACY AND STORAGE
- Undelivered readings sit in an encrypted SQLCipher spool. Its key is kept in the Android Keystore on this phone, and the app opts out of Android backup and device-to-device transfer.
- Requests are signed with the phone's own Ed25519 key and sent over TLS pinned to the certificate fingerprint in the pairing link. The app accepts addresses supplied by a pairing link.
- Delivered data lives in your vault on your own computer. A configured relay carries encrypted traffic end to end; it does not receive your vault key. The app requires no account and includes no advertising or analytics.
- Uninstalling deletes local app data on the phone. Readings already delivered remain in your vault until you delete them there. Revoking the phone's grant on the computer stops the vault accepting the phone; it does not delete readings already delivered.

CURRENT LIMITS
This is an early development build. Collection stops when you swipe the app away or restart the phone until you open it again. The app does not record calls or ambient microphone audio.

Quant is open source under the Unlicense. Source, phone guide and support are at github.com/leptoskit/quant.
```

## Review notes for the Play Console (draft)

- **App access:** The app requires a reachable owner-run Quant vault and
  owner approval of a pairing code. It has no account login. Provide a safe
  reviewer procedure or synthetic test vault in the review notes; do not put
  pairing links, vault keys, passphrases, or owner data in the repository or
  console notes. See `docs/phone.md:254-325`.
- **Permissions:** Location and background location are optional and requested
  only when the user enables that source. Usage Access opens the system
  settings screen. Health Connect grants are optional and requested only for
  health data. Bluetooth and motion permissions are optional. Notifications
  are used for the foreground collection service. Evidence:
  `docs/phone.md:363-389,391-450`, `platforms/android/app/src/main/AndroidManifest.xml:9-36`.
- **Health data:** This is a personal self-hosted collector, not a medical
  device or diagnostic service. Declare Health Connect access and complete
  Play's health-apps requirements in the console. Evidence:
  `platforms/android/app/src/main/AndroidManifest.xml:11-13`, `docs/phone.md:47`.
- **Encryption in transit:** The app talks to the owner's vault using pinned
  TLS; a configured relay carries encrypted traffic without receiving the vault
  key. Evidence: `docs/architecture.md:27-31`, `docs/hosting.md:18-23`,
  `docs/phone.md:323-325`.
- **No accounts/ads/analytics:** At the base revision, no account system,
  advertising or analytics SDK is implemented in the mobile hosts. Evidence:
  repository search at the base; `docs/phone.md:3-6`, `docs/architecture.md:113-115`.

## Privacy and review prerequisites (not completed by this patch)

| Requirement | Status / action | Evidence |
| --- | --- | --- |
| Signed upload bundle and Play App Signing | Open. Build a signed release AAB with the operator's upload key outside the checkout; keep the existing application id and signing identity. | `platforms/android/app/build.gradle.kts:30-69`, `docs/deployment-plan.md:664-678` |
| Version codes | Open. Reserve a positive code up to 2,100,000,000, higher than prior phone releases and unused across the shared listing (including Wear OS and test tracks). | `docs/deployment-plan.md:651-663` |
| Bundle verification and API policy | Open. Run the pinned Leptoskit CLI, bundletool 1.18.3 verifier, and `tests/android-release.sh`; target API 36 and min SDK 26; packages are ARM64-only. | `docs/deployment-plan.md:664-716`, `platforms/android/app/build.gradle.kts:30-45` |
| Foreground service on Android 14+ | Open. Confirm the app stays running with its collecting notification after the SDK foreground-service fix; see the release prerequisite. | `docs/deployment-plan.md:54` |
| Device measurements and permission lifecycle | Open. Repeat emulator checks and physical-device permission/background/battery/thermal/network-loss/low-storage tests on the exact candidate; the recorded emulator pilot is on an earlier revision. | `docs/deployment-plan.md:617-628,859-891`, `docs/phone.md:494-514` |
| 16 KB page compatibility | Open. Check generated APKs and ELF libraries before Play testing. | `docs/deployment-plan.md:718-725` |
| Play Data Safety and health/background-location/Usage Access declarations | Open. Owner completes current console forms; map collected location, health/fitness, app activity, device/power and motion data, encryption in transit, local app-data deletion by uninstall, and separate owner deletion of delivered vault data. Revocation stops the vault accepting the phone but does not delete delivered readings. Recheck current Play policy online. | `docs/phone.md:40-58,452-481`, `platforms/android/app/src/main/AndroidManifest.xml:9-19`, `docs/deployment-plan.md:643-647` |
| Privacy policy and support URLs | Open. Deploy landing with `/privacy` and `/support`, then supply real public HTTPS URLs; no production origin is checked in. | `deploy/landing/fly.toml:1-7`, `docs/landing.md`, `crates/landing_app/src/routes/privacy.rs`, `crates/landing_app/src/routes/support.rs` |
| Wear OS listing split | Open. The watch is a separate AAB/track and separate listing scope; do not advertise watch hardware support as part of this phone AAB until its own gates pass. | `docs/deployment-plan.md:651-663,619` |
| Solana dApp Store cross-listing | Open. The same Android package has no Solana features at this revision; see [the Solana draft](solana-dapp-store.md). Do not cross-list without store eligibility confirmation. | Repository-wide absence of Solana code |
