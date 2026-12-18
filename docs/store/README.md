# Store submission packet (drafts only)

This directory holds reviewable listing drafts for the whelmo phone collector:

- [Android / Solana dApp Store](solana-dapp-store.md)
- [Google Play](google-play.md)
- [iOS / Apple App Store](apple-app-store.md)

Release version/build synchronization, changesets, tags and replacement
increments are described in [the release runbook](../release.md).

These are drafts, not submissions. Nothing in this change signs, uploads,
publishes, or creates credentials. The phone apps are development builds at
the base revision, and the release gates in
[`docs/deployment-plan.md`](../../docs/deployment-plan.md) remain open. The
listing names and copy use whelmo; the baseline revision, historical evidence
and open gates below are preserved from the earlier Quant-named draft.

## Baseline

- Exact base: `8f7b1ebc5416d06860f8cee5170433f299c3c77b`
- Base commit date: `2026-12-14T13:16:01Z`
- Scope: documents under `docs/store/` and the public `/support` page in the
  landing app. No product behavior changes.

## Shared, evidence-backed product facts

Use these facts in every listing, review note, and store form. Do not extend
them beyond the cited evidence.

| Fact | Android | iOS | Evidence |
| --- | --- | --- | --- |
| The phone app is a companion collector for a whelmo vault on the owner's own computer. By default it pairs with write scopes and is write-only; it is not standalone and does not create a whelmo account or cloud vault. | Yes | Yes | `docs/phone.md:3-6`, `docs/phone.md:25-38`, `docs/phone.md:254-261`, `docs/architecture.md:31,61` |
| Default pairing asks only for write scopes: `location:write`, `apps:write`, `device:write`, `health:write`, `motion:write`, `sensor:write`. Write scopes do not grant read access. | Yes | Yes | `crates/quant_model/src/phone.rs:49-61`, `docs/architecture.md:45,57`, `docs/phone.md:302-307` |
| Required pairing prerequisites: a reachable whelmo daemon (a local listener or a configured relay), a `quant://link` from `quant link` or desktop **Connect a phone**, review then **Connect** on the phone, and owner approval of the matching code on the computer. Opening a link alone does not pair a phone. | Yes | Yes | `docs/phone.md:254-325`, `platforms/android/app/src/main/java/QuantLinkPlugin.kt:14-26`, `platforms/ios/App.swift:219-225`, `platforms/ios/AppUITests.swift:18-125` |
| Inbound links use the `quant` scheme and `link` host. The app does not scan QR codes and requests no camera permission; paste remains available. | Yes | Yes | `platforms/android/app/src/main/AndroidManifest.xml:25-36`, `platforms/android/app/src/main/java/QuantLinkPlugin.kt:14-38`, `platforms/ios/Info.plist:16-24`, `docs/phone.md:501-504` |
| The link carries the vault's certificate fingerprint. The phone accepts only addresses supplied by a pairing link and pins TLS to that fingerprint, directly or through a relay. | Yes | Yes | `docs/phone.md:323-325`, `docs/architecture.md:27,29` |
| Location fixes (`location.fix`) require location permission; Android has foreground/background location flows, and iOS has When In Use and Always flows. | Yes | Yes | `docs/phone.md:42-50`, `docs/phone.md:368-386`, `platforms/ios/Info.plist:32-36` |
| Android records app usage (`apps.focus`) and screen/lock events (`device.state`) when Usage Access is granted. iOS has no `apps.focus`; it records only lock/unlock events in `device.state` while whelmo runs. | Yes | Limited | `docs/phone.md:45,52-55`, `docs/phone.md:370-386`, `docs/architecture.md:156-200` |
| Battery and thermal/power readings (`device.battery`, `device.power`); iOS thermal state has four levels and no raw value. | Yes | Yes, reduced thermal detail | `docs/phone.md:46,52-55`, `docs/phone.md:391-405` |
| Health-store records (`health.*`: heart rate, resting heart rate, HRV, SpO2, steps, sleep, workouts, skin/wrist temperature, calories, distance, floors as exposed by the platform) require Health Connect / HealthKit permission. | Yes | Yes | `docs/phone.md:47`, `platforms/android/app/src/main/AndroidManifest.xml:11-13`, `platforms/ios/Info.plist:37-38`, `docs/phone.md:521-523` |
| Steps/motion and paired Bluetooth health sensors (`health.heart_rate`, `health.hrv`, `health.spo2`, `health.skin_temperature`, `sensor.ble.*`) require the relevant activity/motion or Bluetooth permission. | Yes | Yes | `docs/phone.md:48-50`, `platforms/ios/Info.plist:39-42`, `docs/architecture.md:61` |
| Readings queue offline in an encrypted SQLCipher spool. Its key stays in the Android Keystore or iOS Keychain for that device only. | Yes | Yes | `docs/phone.md:452-477`, `docs/architecture.md:61`, `platforms/android/app/src/main/AndroidManifest.xml:14-19`, `platforms/ios/App.swift:57-74` |
| Android opts out of backup and device-to-device transfer. iOS excludes app Application Support from iCloud/computer backup when it starts. | Yes | Yes | `platforms/android/app/src/main/res/xml/data_extraction_rules.xml:1-16`, `platforms/android/app/src/main/AndroidManifest.xml:19`, `platforms/ios/App.swift:57-74` |
| Uninstalling removes local app data on the phone. Delivered readings stay in the vault until the owner deletes them there. Revoking a phone grant stops the vault accepting the phone; it does not delete delivered readings. | Yes | Yes | `docs/phone.md:479-480`, `docs/architecture.md:41,45` |
| Optional **Vault** and **Ask** tabs require a separate companion identity, separate key, and explicit owner approval. Vault returns permitted summaries (`*:summary` or narrower), not raw records/text/media, and does not receive the owner passphrase. Ask sends questions to approved agents (`companion:write`) and shows replies actually submitted by them. Companion results stay in memory. | Yes | Yes | `docs/phone.md:8-23,327-361`, `crates/quant_model/src/phone.rs:11-20,72-91`, `crates/quant_app/src/phone/vault.rs:1-6`, `crates/quant_app/src/phone/ask.rs:1-6` |
| The phone app does not record calls or ambient microphone audio. | Yes | Yes | `docs/phone.md:59-60`, `docs/phone.md:62-96`, `docs/architecture.md:113-115` |
| At the base revision, no Solana SDK/dependency, wallet connection, transaction signing, token, NFT, dApp browser bridge, or on-chain data implementation is present. | Android listing | iOS listing | Repository-wide search at the base found no Solana/wallet/Web3 implementation; `Cargo.toml`, `Cargo.lock`, `platforms/android`, and `platforms/ios` contain no Solana integration. |

## Verified status and claims not to make

At the base revision, both phone targets are development builds. Do not claim
that either app is published, production-ready, signed for release, or
measured on physical devices.

- Android evidence is an Android 15 emulator pilot run on an earlier
  unpublished revision (`3a76f8f64aa23591ebdacbcd18c3b1529d64cf16`) with
  debug APK SHA-256
  `896f3822ec050d84f421e934913ef21ccdbdf96c99043e1ff84403cfe74e3982` and a
  disposable test daemon. It covered preserved write-only pairing, Vault
  summaries, Ask through a test agent, and prior QR/`quant://link` acceptance.
  It is not evidence for this exact candidate, and physical-device battery,
  thermal and OS permission measurements remain open. Evidence:
  `docs/deployment-plan.md:859-891`.
- iOS has an unsigned device build check, a simulator UI test covering fresh
  unpaired state, warm/cold `quant://link` review cards, and Collect/Vault/Ask
  opt-in screens, but no physical iPhone, system permission prompt,
  background, locked, battery or thermal run. Evidence:
  `docs/phone.md:30-38,223-252,516-541`, `platforms/ios/AppUITests.swift:18-125`.
- Android and iOS are explicitly unreleased in the release order table and
  require the section 10 gates. Evidence:
  `docs/deployment-plan.md:20-22,589-647`.
- The existing Apple shared iOS/macOS record is `6848247378`; it accepted the
  app name `whelmo` exactly, and both drafts are manual release. Verify App
  Store Connect before submission; this packet does not assert the record's
  current review or availability status.

Do not claim: standalone operation, cloud sync, an account, call or ambient
audio recording on the phone, camera-based QR scanning in the app, guaranteed
background operation after swipe-away/reboot, iOS app-usage capture, measured
battery/thermal performance, completed store review, or any Solana/wallet/
token/NFT/transaction feature.

## Shared privacy and review prerequisites

These are checklists for the owner/operator; none is completed by this draft
patch. Evidence is the repository record at the base.

| Prerequisite | Current state / owner action | Evidence |
| --- | --- | --- |
| Exact candidate revision and artifact evidence | Record the candidate SHA, pinned SDK, tool versions, and rerun the mobile checks on that exact SHA. The pilot revision above is earlier than this base. | `docs/deployment-plan.md:43,589-647,861-875` |
| Public privacy policy and support URLs | The custom domain `whelmo.com` is purchased. Proposed store links are `https://whelmo.com/privacy` and `https://whelmo.com/support`; they are drafts only and not claimed live. Deploy the landing site, verify both HTTPS URLs and their content, and record the verified links in each console before submission. | `docs/deployment-plan.md` section 12, `crates/landing_app/src/routes/privacy.rs`, `crates/landing_app/src/routes/support.rs` |
| Reviewer access to a useful state | The app needs a reachable vault and owner approval. Prepare store review notes and a safe reviewer path (for example, a disposable synthetic vault or reproducible local test setup) without committing pairing links, passphrases, keys, or owner data. | `docs/phone.md:254-325`, `docs/deployment-plan.md:876-891` |
| Store console metadata and declarations | Complete current Data Safety / App Privacy / content rating / age rating / category / ads / health and location declarations in the consoles. Recheck current store policy online before submission; this offline patch did not fetch policy pages. | `docs/deployment-plan.md:643-647`, `docs/phone.md:538-541` |
| Credentials and signing | Upload keys, Play App Signing, Apple certificates/profiles and store credentials stay in the operator's secret store; none are in the repository or this packet. | `platforms/android/app/build.gradle.kts:55-69`, `docs/deployment-plan.md:79-83,669-678` |
| Physical-device measurements | Permission prompts/denial/revocation, background/locked behavior, battery, thermal, low storage/battery and network loss still need real-device runs on Android and iOS. | `docs/deployment-plan.md:54,617-628,873-875`, `docs/phone.md:510-511,535-537` |
| Android release package | Signed AAB with reserved version code, target API 36/min SDK 26, ARM64-only scope documented, bundle verification, Play App Signing, foreground-service observation on Android 14+, and 16 KB page check. | `platforms/android/app/build.gradle.kts:30-45`, `docs/deployment-plan.md:651-725` |
| iOS release archive | Signed archive, iOS 17.0 minimum verified on artifacts and oldest supported iOS, privacy answers, export compliance answer for encryption, and the missing-in-repo privacy manifest/HealthKit capability needs verification before submission. | `docs/deployment-plan.md:630-641`, `docs/phone.md:538-541`, `platforms/ios/Info.plist:1-46` (`PrivacyInfo.xcprivacy` is absent at base) |
| Solana dApp Store eligibility | Confirm current Solana dApp Store policy and whether a non-Solana, non-wallet companion utility is eligible. If policy requires Solana functionality, do not submit this listing. | Listing draft and repository-wide absence of Solana code; no store policy is stored in the repo and no network was used. |

## Listing length checks

The Play and Apple limits below are the standard limits for those fields;
the Solana dApp Store cap is a conservative drafting cap (30/80/4000), not a
verified current Solana portal limit. Character counts treat text as Unicode
characters and include line breaks in multi-paragraph descriptions. Re-run
the check before uploading after any copy edit.

| Store | Field | Count | Limit/Cap |
| --- | --- | ---: | ---: |
| Google Play | App name | 30 | 30 |
| Google Play | Short description | 60 | 80 |
| Google Play | Full description | 3975 | 4000 |
| Apple App Store | App name | 6 | 30 |
| Apple App Store | Subtitle | 25 | 30 |
| Apple App Store | Promotional text | 161 | 170 |
| Apple App Store | Description | 3983 | 4000 |
| Apple App Store | Keywords | 77 | 100 |
| Solana dApp Store | App name | 22 | 30 (draft cap) |
| Solana dApp Store | Short description | 60 | 80 (draft cap) |
| Solana dApp Store | Full description | 3994 | 4000 (draft cap) |
