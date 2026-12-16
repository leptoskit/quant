# whelmo desktop app

A menu-bar remote control for `quant daemon`. The daemon does all the capturing; this app shows what it is doing, saves the last few minutes of the rolling audio buffer, pauses and resumes capture, and opens a small window to approve agents and read the audit log. It is built with [leptoskit](https://github.com/leptoskit/leptoskit), and the same app has an Android target, [the phone collector](phone.md).

It is meant to cost nothing while it sits in the menu bar: no Dock icon, no window until you open one, and a status check every 60 seconds (every 10 while the menu or window is open), with the thread asleep in between.

## What it does

The menu-bar menu:

- A status line, such as "Recording · 4 sources", "Paused until 15:30", or "Waiting for approval · K7QD-M2XA".
- A warning for each macOS permission a source is waiting for, which opens the right pane of System Settings.
- **Save the last 5, 15, 30, or 60 minutes** of the rolling audio buffer. When nothing was recorded in that window, it says so.
- **Pause for 30 minutes**, **1 hour**, or **until resumed**; or **Resume**.
- **Open whelmo…** and **Quit whelmo**.

The window has nine sections: **Now** (the daemon's version, each capture source, and the "Open whelmo at login" switch), **Capture** (what this Mac records, and what it never does), **History** (everything captured, a day at a time, and deleting any of it), **Calls** (notes and transcripts), **Clips** (play and rename saved moments), **Agents** (approve a pending pairing with the scopes and lookback you choose, deny it, or revoke a grant), **Questions** (what agents asked and answered), **Devices** (set up Touch ID and manage the owner devices that can unlock), and **Audit** (the last 50 entries and whether the hash chain verifies).

### Capture

The Capture tab says what this Mac records, in plain words, with a switch for each part. It needs an owner session, like every change to capture, and each switch saves straight to the daemon; the tab redraws from what the daemon stored, so it never shows a setting whelmo is not using.

- **Pause** for 15 minutes, an hour, or until you resume, from the top of the tab.
- **Listening.** **Rewind** keeps the last 24 hours of sound (choose the microphone, what the Mac plays, or both). The **Listener** transcribes speech near the Mac as it happens. A note beside them says that people nearby are recorded too.
- **Calls.** **Notice calls** watches which app holds the microphone (Zoom, FaceTime and calls relayed from an iPhone, Teams, Slack, WhatsApp, Discord, Webex, Telegram, Signal and others, plus Meet or Zoom in a browser when **Calls in a browser** is on). It reads only Core Audio's list of processes that are recording, never audio, and needs macOS 14.2 or later. Each call becomes a `comms.call` record. With **Keep call audio and a transcript** on (the default), the call's stretch of the Rewind buffer, from 5 seconds before it was noticed to 2 seconds after it ended, is saved as an `audio.clip` titled "Call on Zoom" and transcribed on the Mac. The microphone and what the Mac played are mixed into one file, so both sides are heard. Calls under 20 seconds are ignored. If Rewind is off or paused, the call is still listed, marked **Not recorded** with the reason. A note beside the switches covers consent: in many places everyone on a call must agree before it is recorded.
- **Screenshots.** On or off, how often (every 5, 10 or 30 seconds, or every minute, when the screen changed), and when: any time, or set hours with an optional weekdays-only switch. Outside those hours the screen source reports "paused: outside screenshot hours".
- **Never captured.** Skip private browsing windows; the apps that are never captured (password managers from the start), each with **Capture again**; apps used in the last week, to exclude with one tap; and a field to exclude any app by bundle id.

The same settings are JSON under `quant capture show` (`calls`, and `screen.schedule` with `from_hour`, `to_hour` and `days`, 1 for Monday).

### Call notes

Use your usual calling app, microphone and camera. whelmo does not join the room
or send a recording notice. Get everyone’s permission before recording.

1. In **Capture**, select **Rewind only during calls** for call-only buffering
   (`rewind.calls_only`, off by default) and leave **Listener** off. Listener
   and screenshots run independently. Rewind opens the selected inputs on a
   positive microphone poll and closes them on the first miss or error. The
   usual two-second polling interval and device startup can miss opening words
   or include a little sound after hangup. There is no lead-in. Even short
   calls can leave temporary chunks until Rewind expiry. The 20-second minimum
   applies to the saved call.
2. Enable **Notice calls**, **Keep call audio and a transcript** and
   **Rewind**. Choose both inputs to hear both sides. Enable **Calls in a
   browser** for Meet, Zoom or Teams in a tab. Any matching app using the
   microphone can trigger detection, including browser dictation.
3. Check **Calls** during the meeting. Refresh after hangup and open a
   recording. Speech recognition runs locally using Apple Speech or a configured
   Whisper model. On Linux and Windows install FFmpeg and whisper.cpp and run
   `quant capture set --whisper-model /path/to/ggml-model.bin`.
4. **Notes** selects excerpts using English phrases, question marks and
   details such as deadlines and numbers. Review the selections against the
   original speech. Select a passage to open **Transcript** at that line, or
   search the full text. Passage numbers are references, not timestamps.
   Mixed audio has no speaker labels.
5. **Context** recognizes some Meet, Zoom and Teams window titles from
   existing app activity. Where screen text is available (currently macOS),
   it can also show elapsed times for visible English camera controls, raised
   hands and thumbs-up notifications. These observations can be wrong or
   incomplete. whelmo never opens a camera, analyzes faces or infers emotions.
   Missing cues say nothing about camera state.

The owner-only **Calls** list uses the last seven days of History. For older
calls, open **History → Calls → Notes**. Notes and context are computed when
opened. No separate summary is stored. Locking clears the page. Deleting the
call in History removes its linked recording and transcript. Independently
captured screens and app activity follow their own retention and deletion
controls. Use a span deletion to remove everything from that time.

### History

History shows what whelmo captured on every device, newest first: speech and its transcript, calls (with their transcript, a **Recorded** or **Not recorded** badge, and **Play** when the audio was kept), saved moments, screenshots (a run of screenshots of one app folds into one row), which apps were in front, where the phone was, and readings. It needs an owner session, because it is unredacted, and locking the window drops it from memory.

- **Find.** Step through the days with the arrows (up to 60 days back), tap an hour in the strip to narrow to it, filter by kind, or search what was said, typed or on screen.
- **Delete one item.** Each row has **Delete**; the first tap asks, the second deletes. Deleting speech, a call, or a moment also deletes the Rewind audio under it, and any summary that quoted it. Deleting a call deletes the audio and transcript kept from it.
- **Delete a span.** **Forget the last 15 minutes**, **hour**, or **24 hours**, or select an hour and **Delete this hour**. A span delete takes everything that overlaps it on every device, including the Rewind buffer, input counts, and series readings, so nothing captured then survives at its edges.

The same is available from a terminal: `quant history --from -2h` lists items with their ids, `quant forget <id>…` deletes them, and `quant purge --stream '*' --from <start> --to <end> --overlapping` deletes a span. Deletes are audited (`forget` and `purge`), and SQLite's `secure_delete` overwrites the deleted rows.

## Security

- The app is its own client: profile `desktop`, kind `device`, asking once for `audio:write audio:read audio:raw`. It pairs the first time it reaches the daemon and shows the pairing code. Approve it with `quant approve <code>`, or unlock the window and approve "whelmo desktop" under Agents.
- Approving, denying, revoking, pausing, resuming, and the audit log need an owner session. The window asks for the passphrase in a secure field and sends it to the daemon once; the app keeps only the 15-minute session token, in memory, and never writes the passphrase anywhere. Quitting ends the session.
- **Touch ID** can open the session instead of the passphrase, once it is set up. The app generates a non-exportable P-256 key in the Secure Enclave (alias `quant-owner`, `.biometryCurrentSet`), enrols only its public half as an owner device labelled "<computer name> Touch ID", and keeps the returned device id in an app-private file — never the key, which stays in the Secure Enclave. Unlocking fetches a single-use challenge from the daemon and signs it after a fingerprint check. Touch ID proves the person is holding this Mac with the fingerprint enrolled, not which person it is: it never replaces the passphrase for anything that changes the passphrase or exports the vault key (the daemon keeps device sessions from enrolling more devices), and it does not help if the vault key itself is lost. A Touch ID unlock the daemon refuses (for example because the 60-second challenge lapsed while the prompt was open) leaves the key alone; only a key macOS invalidates, after the enrolled fingerprints change, is deleted and set up again. The Secure Enclave only creates keys for a properly signed app: an ad-hoc signed development build reports it as unavailable, so set Touch ID up from a build signed with your Apple developer identity.
- The status line uses `GET /v1/capture/status`, which any approved client may call: which sources run, whether capture is paused, and which permission a stopped source needs. Nothing captured is in it.
- Listing saved moments is an audited read, so the app does it when the window opens and after a save, not on every status check.

## How it is put together

| Path                   | What it is                                                                                                                                                  |
| ---------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `quant_service`        | Native Rust: the worker thread with the signed `quant_client` and the owner session, the menu-bar item (`leptoskit_plugin_tray`), and the window's service. |
| `quant_app`            | The window, a leptoskit Wasm guest written with builder calls. It only talks to `quant_service`.                                                            |
| `quant_model`          | What the window and the service say to each other.                                                                                                          |
| `platforms/macos/`     | The shared AppKit host and the build hook that generates each target's Info.plist before signing.                                                          |
| `assets/tray/icon.png` | The menu-bar icon: the whelmo mark as a black-on-transparent template image, 36 × 36 pixels (18 points at 2×), drawn from `assets/brand/mono.svg`.         |

The desktop host launches as an AppKit accessory and starts the resident core in `quant_service`, which owns the status item and the daemon worker thread. The window's guest is created the first time the window opens and reaches the core through a leptoskit app service (`rust-service-factory`), so an app that stays in the menu bar never loads it.

## Build and run

You need a Mac with Xcode, the toolchain in the repository's `rust-toolchain.toml` (it includes the Wasm target), and the leptoskit CLI from the same published release the app pins:

```sh
version=$(sed -n 's/^leptoskit = { version = "=\([0-9][0-9.]*\)".*/\1/p' Cargo.toml)
cargo install --locked leptoskit_cli --version "=$version"
scripts/build-macos.sh desktop                                  # or add --release
open .leptoskit/macos/App.app
```

Keep Leptoskit on the newest published release in the pinned compatibility
line. From the repository root, run `python3 scripts/update-leptoskit.py`
before using new SDK features. It adopts the newest release every crate of the
SDK and the CLI published together, updates the deployment CLIs and the single
lockfile with it, then checks workspace packages (excluding the generated macOS
host, which needs `scripts/build-macos.sh desktop` with the matching CLI).
Commit those changes together after the app tests pass. Install the desktop CLI
at the updated version with the command above. Moving to a new compatibility
line is deliberate: `python3 scripts/update-leptoskit.py --version 0.6.0`.

To build against a local checkout instead, point `LEPTOSKIT_SDK` at it and run the script, which writes a Cargo `[patch]` to `.cargo/config.toml` (ignored by git); `--off` removes it:

```sh
LEPTOSKIT_SDK=~/src/leptoskit scripts/local-sdk.sh
scripts/local-sdk.sh --off
```

Cargo matches a patch by version, so the checkout has to carry the version the workspace pins; the script refuses a different release rather than build a mix.

The app finds the daemon the way the CLI does: `QUANT_ADDR`, or the socket of `QUANT_HOME` (default `~/Library/Application Support/Quant`), with its identity in `QUANT_CONFIG` (default `~/Library/Application Support/Quant/clients`). Run the executable directly to point it at a scratch vault:

```sh
QUANT_HOME=/tmp/q/vault QUANT_CONFIG=/tmp/q/clients .leptoskit/macos/App.app/Contents/MacOS/App
```

### Capture permissions

`quant daemon` opens the microphone, captures the screen and uses on-device
speech recognition. The standalone `quant` executable embeds its own
`Info.plist` in `__TEXT,__info_plist`. It uses the LaunchAgent identifier
`dev.leptoskit.quant.daemon`, the Cargo package version for both version keys,
and separate purpose strings for Microphone and Speech Recognition. macOS
handles the Screen Recording prompt separately.

To request Apple Speech permission for saved Rewind clips and uploaded ambient
audio, run the following in a terminal in your Mac login session. Use the same
installed `quant` executable as the LaunchAgent. If it is outside your `PATH`,
use its full path in place of `quant`.

```sh
quant capture authorize-speech
```

macOS prompts if it has no decision yet. The command reports the permission
result for that invocation and exits without opening the vault or recording
audio. If access was denied, check **System Settings → Privacy & Security →
Speech Recognition** for the entry macOS used. If access is restricted, ask the
Mac's administrator. Background transcription checks the current permission
and reports failures in the transcript status. A saved clip is transcribed once
when saved, so verify with a newly saved clip after granting permission. A
configured Whisper model in a Whisper-enabled build uses its own local path
without Apple Speech permission.

The desktop packaging job signs the staged CLI ad hoc so its signature binds
the plist. To inspect an expanded development or release ZIP, use the Xcode
tools on its signed CLI:

```sh
quant=./Quant.app/Contents/MacOS/quant
stage=$(mktemp -d)
codesign --verify --strict --verbose=2 -R='identifier "dev.leptoskit.quant.daemon"' "$quant"
xcrun segedit "$quant" -extract __TEXT __info_plist "$stage/Info.plist"
plutil -lint "$stage/Info.plist"
plutil -p "$stage/Info.plist"
"$quant" --version
"$quant" capture authorize-speech --help
rm -r "$stage"
```

The artifact checks verify metadata, signature and command discovery. macOS may
attribute a terminal invocation and a LaunchAgent differently. Validate the
prompt's attribution, the installed daemon's access and permission persistence
across signed updates in a clean macOS user session. See
[installed-build acceptance](deployment-plan.md#installed-build-acceptance).

## Install and upgrade

Expand the signed release ZIP, then move `Quant.app` into `/Applications`.
The CLI and daemon share the executable at
`/Applications/Quant.app/Contents/MacOS/quant`. Installing the bundle only
copies files. Vault setup, daemon startup, login enrollment, and capture
permissions are separate actions you take after installation.

Select your existing vault with `QUANT_HOME` or use the default described
above. For a new vault, deliberately run `quant init` using the installed CLI.
Use the following command in a terminal to open a vault interactively,
including vaults without a keychain-stored key:

```sh
/Applications/Quant.app/Contents/MacOS/quant daemon --no-capture
```

Enter the vault passphrase if prompted. When you want capture, start the
daemon without `--no-capture` and respond to the macOS permission prompts.
If the vault key is available to the installed executable from the keychain
and you want capture to start at login, explicitly run the installed
`quant service install` for that vault. It starts the daemon and enables
capture immediately. The menu-bar app's own login setting is independent.

For an upgrade, stop the daemon cleanly and quit the menu-bar app before
backing up the vault and client configuration. If the daemon runs as a
LaunchAgent, stop the loaded job with
`launchctl bootout "gui/$(id -u)/dev.leptoskit.quant.daemon"`. This preserves
its plist and arguments. Keep the previous signed bundle outside
`/Applications`, then move the new bundle into the same path. Resume the
daemon as before. For an existing login job pointing to that path, load its
saved definition again with
`launchctl bootstrap "gui/$(id -u)" "$HOME/Library/LaunchAgents/dev.leptoskit.quant.daemon.plist"`.
If migrating from a development path, re-enroll any desired login entries
explicitly from the stable path and recheck keychain and capture access.
The bundle upgrade leaves `QUANT_HOME`, `QUANT_CONFIG`, and keychain items in
place. The whelmo rename does not change the `Quant.app` bundle path, default
`Quant` data directories, `QUANT_*` variables, keychain items, login labels, or
`quant://` links. Use the same settings to open the existing vault.

For rollback, stop both processes and put the prior signed bundle back at
the same path. If the newer daemon migrated the vault to an incompatible
format, follow the [vault restore procedure](deployment-plan.md#rollback-decisions)
before starting the prior daemon. To uninstall, turn off **Open whelmo at
login** if enabled, quit the app, and use the installed
`quant service uninstall` if you enrolled the daemon. Stop any manually
started daemon, then move only `/Applications/Quant.app` to the Trash.
Keep the vault, client configuration, and keychain items for reinstall or
recovery.

### Open at login

The Status section has an "Open whelmo at login" checkbox, off by default and never prompted for. Toggling it registers a per-user login entry through `leptoskit_plugin_autostart`: a LaunchAgent at `~/Library/LaunchAgents/dev.leptoskit.quant.plist` pointing at this app's own executable, written only when the owner turns it on. The capture daemon installed by `quant service install` uses its own LaunchAgent label (`dev.leptoskit.quant.daemon`, at `~/Library/LaunchAgents/dev.leptoskit.quant.daemon.plist`), so toggling this switch does not interfere with the daemon's entry. The switch reflects the entry actually present, and the app does nothing at first launch. A local build points at its `.leptoskit` path; a signed copy in `/Applications` registers its real location.

### Snapshots

Setting `QUANT_SNAPSHOT=<directory>` makes the app draw its own menu-bar menu and window into PNGs there, without needing Screen Recording permission. `QUANT_SNAPSHOT_STEPS` scripts what it does first (see `Snapshots` in `platforms/macos/App.swift`). It is a development aid and does nothing unless set.

For screenshots with disconnected sample data, follow the [UI preview guide](ui-preview.md).

## Tests

```sh
cargo test -p quant_app -p quant_model -p quant_service     # wording, time windows, scope choice, the menu, and the window's sections
```
