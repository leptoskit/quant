<h1><img src="assets/brand/lockup.svg" alt="whelmo" height="72"></h1>

**Make sense of your life.** Local, private, specific.

whelmo records what you do — what is on your screens, what you hear and say, which apps you use, and what your body is doing (heart rate, sleep, steps, posture, location, and any sensor you strap on later) — into an encrypted vault on your own machine. AI agents reach that vault through an MCP server, but only with a grant you approved, scoped like GitHub's fine-grained permissions, rate limited, redacted, and written to a tamper-evident audit log.

> **Status: early.** The vault, access control, daemon, CLI, MCP server, and macOS capture work and are tested end to end. The Android collector (built with [leptoskit](https://github.com/leptoskit/leptoskit)) builds and runs as a [development app](docs/phone.md); it has not been measured on devices or released. Single user by design.
>
> **Name and continuity.** whelmo is the product name; binaries, `Quant.app`, archives, crate and package names, bundle identifiers, data paths, environment variables, profiles, service labels, `quant://` links and the existing `Quant Audio` backup folder keep their existing `quant` names so current vaults, grants, pairings, scripts and upgrades continue without migration. See [rename and continuity](docs/deployment-plan.md#rename-and-continuity). Source: [`leptoskit/whelmo`](https://github.com/leptoskit/whelmo).

**New here?** [Start recording today](docs/start-here.md) covers macOS, Linux, Windows and an Android phone in one page.

## Why

Questions like "how did I sleep after late coffee?", "when do I focus best?", or "what did we agree on in Tuesday's call?" are answerable from data you already produce. The data is also the most sensitive you have. whelmo treats both facts as requirements:

- **Everything is captured, quietly.** Capture runs in a background daemon at low priority, skips frames that did not change, pauses when you are idle or the screen is locked, and keeps the password managers it knows and the private browsing windows it detects out of screenshots.
- **Nothing is readable by default.** A new agent sees one tool that tells it how to ask you for access.
- **Access is specific.** `health:summary` lets an agent see your average heart rate per hour, never a raw sample, a screenshot, or a window title. `screen:read` gives on-screen text with secrets redacted, but no images. `audio:raw` is a deliberate choice.
- **Extraction is bounded.** Each grant has a lookback window, an expiry, and limits on requests per minute, records per hour, and bytes per day.
- **Granting needs you.** Approving an agent, purging data, or reading the audit log needs your passphrase. An agent with a shell on your machine cannot approve itself.

## How it fits together

```text
 macOS capture ──┐                        ┌── quant CLI (signed)
 Android app ────┤ signed ingest          ├── quant mcp ── Claude Code, other agents
 watch / vest ───┘        │               │      (signed, scoped, rate limited)
                          ▼               │
                ┌───────────────────────────────┐
                │ quantd                         │
                │  grants · limits · redaction   │
                │  audit chain                   │
                │  ┌──────────────────────────┐  │
                │  │ vault (SQLCipher + FTS5) │  │
                │  │ sealed media (XChaCha20) │  │
                │  └──────────────────────────┘  │
                └───────────────────────────────┘
                 private Unix socket (0600)
```

| Crate           | What it does                                                                                   |
| --------------- | ---------------------------------------------------------------------------------------------- |
| `quant_core`    | Records, sensor series, stream ids and families, the `Sink` capture sources write to.          |
| `quant_access`  | Scopes, grants, rate limits, Ed25519 request signing, redaction, the hash-chained audit log.  |
| `quant_crypto`  | The vault key, its passphrase (Argon2id) and keychain copies, media sealing.                  |
| `quant_store`   | The encrypted vault: SQLCipher records and series, full-text search, sealed media, retention. |
| `quant_api`     | The daemon's wire types.                                                                       |
| `quant_derive`  | Derived memory: posture spans from body-worn accelerometers, daily summaries.                 |
| `quant_capture_macos` | Desktop capture. macOS: screen text (Vision OCR), focused apps and windows, input counts, microphone speech, the Rewind rolling audio buffer. Linux and Windows: Rewind, calls and focused apps. |
| `quant_daemon`  | `quantd`: serves the API on a private socket and enforces every grant.                        |
| `quant_client`  | A signing client for the CLI, the MCP server, and devices.                                    |
| `quant_collector` | A device-side encrypted spool that queues captures offline and drains them to the vault, with adapters for the Leptoskit location, app usage, battery and thermal plugins. |
| `quant_import` | Imports existing history from Screenpipe and ActivityWatch through the signed ingest path.  |
| `quant_mcp`     | The MCP server agents talk to; its tool list follows the agent's grant.                        |
| `quant_cli`     | The `quant` command.                                                                           |

See [docs/architecture.md](docs/architecture.md) for the data model, the security model, and the roadmap.

## Quick start (macOS)

```sh
cargo install --path crates/quant_cli

quant init                 # choose a passphrase; the key also goes in your keychain
quant service install      # run the daemon at login

# Register whelmo as a stdio server in Claude Code's local scope for this project.
claude mcp add --transport stdio --scope local quant -- \
  quant mcp --profile claude --scope '*:summary'
```

Start `claude` in this project and ask it to call `quant_access_status`. While
the pairing is pending, that tool prints the code to approve. Approve only the
scopes you mean to share:

```sh
quant approve K7QD-M2XA --scope health:summary --scope apps:summary --lookback-hours 720
```

Claude Code lists the server's tools when it connects. Until you approve, whelmo
advertises only `quant_access_status`; the grant then decides the rest:
`summary` scopes add the aggregate reads, `read` adds records and search, and
`raw` adds screenshots and audio. whelmo does not push tool-list updates, so
after approving run `/mcp` in Claude Code and choose **Reconnect** (or restart
it). `quant_access_status` then shows the granted scopes; `claude mcp get quant`
shows the registration and `claude mcp list` reports its connection status.
Claude Code's own tool permissions still apply: a whelmo grant decides what the
server offers, not what Claude Code may run without asking.

Anything a granted tool returns is sent to the model provider you chose for
Claude Code, as part of that conversation's context. Grant only the scopes you
are willing to share with that provider; `raw` is a deliberate choice, not a
default.

The daemon captures this Mac as soon as it starts. macOS asks once for **Screen Recording** (screenshots and window titles); grant it to `quant` in System Settings → Privacy & Security. Microphone capture is off until you turn it on:

```sh
quant status                       # what each source is doing, and why one is stopped
quant capture set --audio on       # also asks for Microphone access
quant capture set --exclude-app com.apple.Notes --ocr accurate
quant capture pause --minutes 30   # or `quant capture resume`
```

Calls are noticed from which app holds the microphone (Zoom, FaceTime, Teams, Slack, WhatsApp, Meet in a browser and others, on macOS 14.2 or later). By default each call's stretch of the Rewind buffer, both sides mixed, is kept as a clip titled "Call on Zoom" and transcribed on the Mac, so an agent you approve can read the transcript. Any MCP agent with `audio:read` gets `quant_transcripts`, which lists calls (app, start, end and transcript, or why there is none), saved moments and speech in full, oldest first; add `comms:read` so it can name the app of a call it could not hear. Transcripts reach only agents you approved, for the range and purpose they ask with, and what an agent reads goes to the model provider it runs on. Recording laws differ: in many places, such as California and Germany, everyone on the call must agree first, so tell people you are recording. Turn call recording off in the window's **Capture** tab, or with `quant capture set` and the `calls` settings in `quant capture show`. The Capture tab also sets the listener, screenshot hours and the apps that are never captured. Phones do not let whelmo record calls: Android keeps a call's audio from other apps and iOS has no recording API, so take a call on the Mac to keep it ([calls on a phone](docs/phone.md#calls-on-a-phone)).

Everything captured shows up in the window's **History** tab (or `quant history`), where you can delete one item or a whole stretch of time: `quant forget <id>`, or `quant purge --stream '*' --from -1h --overlapping` for "the last hour, everywhere". See [the desktop app](docs/desktop.md#history).

Screenshots leave out known password managers and detected private or incognito browser windows, and their window titles are not recorded; which app was in front, and for how long, still is. Review the exclusions with `quant capture show` before relying on them. Changing what is captured, or pausing it, needs your passphrase, so an agent cannot quietly turn capture off. Use `quant daemon --no-capture` to serve the vault without recording.

The menu-bar app in [desktop app](docs/desktop.md) shows the same status, pauses and resumes, saves the last minutes of audio, and approves agents, without a terminal.

## Quick start (Linux)

Linux records the Rewind buffer (your microphone and everything the computer
plays), notices calls, keeps each call as a clip, and on X11 records which
window has focus. Screenshots, input counts and the live listener are macOS
only for now. Capture uses tools your desktop already has:

```sh
sudo apt install ffmpeg pulseaudio-utils xdotool    # Fedora: ffmpeg pulseaudio-utils xdotool
cargo install --path crates/quant_cli

quant init               # the vault key goes in GNOME Keyring, KWallet or KeePassXC
quant service install    # a systemd user service, started now and at login
quant status             # each source says what it is doing, or which tool it lacks
```

`parec` and `pactl` talk to PipeWire through `pipewire-pulse` as well as to
PulseAudio. If `quant init` cannot reach a keyring (a session with no Secret
Service), start one and run `quant remember-key`. Calls are noticed from the
apps recording through the sound server (Zoom, Teams, Slack, Discord, Signal,
Telegram, Skype, WhatsApp and Webex, plus Meet or Zoom in Chrome, Chromium,
Firefox, Brave, Edge, Vivaldi or Opera). Clips are transcribed on the machine
by [whisper.cpp](https://github.com/ggml-org/whisper.cpp): install its
`whisper-cli`, download a model, and point whelmo at it with
`quant capture set --whisper-model ~/models/ggml-base.en.bin`.

Everything below about Rewind, saving moments, history and agents works the
same on Linux.

## Quick start (Windows)

Windows records the same Rewind buffer through WASAPI (the default microphone
and whatever the default speakers play), notices calls from the app holding
the microphone, keeps each call as a clip, and records which window has focus.
In PowerShell:

```powershell
winget install Gyan.FFmpeg StrawberryPerl.StrawberryPerl NASM.NASM
. scripts\windows-build-tools.ps1      # Perl and NASM for the crypto build, once per shell
cargo install --path crates/quant_cli   # quant.exe and the console-less quantd.exe

quant init               # the vault key goes in Windows Credential Manager
quant service install    # quantd starts now and at sign-in (no admin rights)
quant status
```

Turn on **Let desktop apps access your microphone** in Settings, Privacy &
security, Microphone: Windows records there which app is using the microphone,
and whelmo reads that to notice calls. The daemon serves the vault on a
loopback TLS port whose address and certificate fingerprint live in the vault
folder (`%LOCALAPPDATA%\Quant`), so only your account can reach it.
Transcripts use `whisper-cli.exe` from whisper.cpp, as on Linux.

## Rewind: the last day of audio

The daemon keeps a rolling buffer of everything your microphone hears and everything your Mac plays — a private, encrypted substitute for apps like Backtrack, so "save the last 10 minutes" is always possible after the fact. The buffer holds 24 hours by default (about 260 MB per track per day at 24 kbps AAC) and is deleted by the same sweep as everything else.

The difference from Backtrack is the cost. Backtrack kept a transcription model running and burned most of a core; Rewind does no continuous ML at all. While buffering it only downmixes, resamples to 16 kHz, runs the same cheap energy voice-activity detector the speech path uses, and writes 60-second AAC chunks with Apple's encoder on a utility-priority thread. Measured by feeding synthetic speech through the exact encode-and-chunk path (`cargo run -p quant_capture_macos --release --example rewind_bench`), that is **about 4 CPU-seconds per hour of audio — roughly 0.1% of one core** on an M4 Mac mini, against Backtrack's 70%. Nothing is transcribed until you save a moment; the clip is then transcribed once, on device (whisper.cpp if built with the `whisper` feature, otherwise Apple's speech recognizer).

It keeps recording while the screen is locked or you are idle — that is the point — and stops only when you pause capture. When the `audio` speech source is also on, both share one microphone stream.

```sh
quant rewind save 10m                 # the last ten minutes
quant rewind save 90s --title "call with Ada"
quant rewind save --from -1h --to -30m
quant rewind list                     # saved clips (audio:read)
quant rewind play rec_019a…           # through the speakers (audio:raw)
quant rewind export rec_019a… out.m4a
quant rewind status                   # hours buffered, disk used
```

Saving needs `audio:write` for your profile (`quant pair --scope audio:write`), because the audio never leaves the vault in the answer: the daemon joins the overlapping buffer chunks into one `.m4a`, stores it as an `audio.clip` whose media never expires, and returns only the clip's id and span. An agent with `audio:write` gets the same power through the MCP tool `quant_save_audio` ("save the last 10 minutes"). A clip's transcript lands in the record in the background, so it also turns up in `quant search`.

Pair a phone over the local network (TLS, certificate pinned by the link):

```sh
quant service install --tcp 0.0.0.0:7717
quant link                        # prints a link to paste into the whelmo app
```

The app shows a pairing code. Approve it with the write scopes for what the
phone records, for example
`quant approve <code> --scope location:write --scope apps:write --scope device:write`.
[whelmo on a phone](docs/phone.md) covers building the Android app, running it
on a phone attached over USB with `scripts/android-device.sh`, and pairing over
the cable.
The phone collector stores background location as `location.fix`, app usage as
`apps.focus` and `device.state`, and battery and thermal readings as
`device.battery` and `device.power`; see
[the architecture notes](docs/architecture.md#phone-location-app-usage-and-power).
An agent you approve with `--deny location` never sees where the phone has been.

Query from the terminal with your own, separately approved profile:

```sh
quant pair --scope '*:read'
quant approve <code>
quant overview --from yesterday
quant time apps.focus --by app --from today
quant series health.heart_rate --from -12h --bucket 1800
quant search "quarterly budget" --from -7d
quant audit                # who read what, and whether the log was tampered with
```

## Importing history

whelmo's own capture starts the moment the daemon does, but you may already have years of history in other tools. `quant import` pulls it in through the same signed ingest path as everything else — the importer pairs like a device, needs write scopes for the families it touches, and never opens the vault directly:

```sh
quant import screenpipe                          # ~/.screenpipe/db.sqlite, read-only
quant import screenpipe --since 2025-01-01 --dry-run
quant import screenpipe --follow --every 5m      # keep pulling as new frames arrive
quant import activitywatch                       # aw-server at http://localhost:5600
quant import activitywatch --file aw-export.json # an export, offline
```

Screenpipe frames become `apps.focus` spans (a gap of more than twice the median frame interval, capped at 60 s, ends a span) and `screen.frame` records carrying the OCR text, deduplicated when consecutive frames read the same; its audio transcriptions become `audio.transcript`. ActivityWatch window events become `apps.focus`, afk events become `device.state` idle and active spans, and web events become focus spans carrying the page URL. Re-running an import never duplicates anything: every record's id is derived from the source event, a per-source watermark keeps `--follow` cheap, and `--dry-run` counts what would arrive without writing it. Imported records are marked `source = "screenpipe"` or `source = "activitywatch"`, and the same password-manager and private-window exclusions apply as to live capture.

## Custom hardware

Anything that can print numbers can feed whelmo. Register the stream, give the device its own write-only grant, and pipe samples in:

```sh
quant stream add sensor.vest.accel --channel x:m/s2 --channel y:m/s2 --channel z:m/s2 \
  --description "Chest vest accelerometer"
quant derive posture --stream sensor.vest.accel --placement torso   # read posture from it

quant --profile vest pair --kind device --scope sensor.vest:write
quant approve <code>
cat /dev/cu.usbmodem1101 | quant --profile vest ingest --stream sensor.vest.accel   # CSV: t,x,y,z
```

`quant ingest` reads CSV (`timestamp,value,…`, with an optional header naming the channels) or JSON lines, batches samples, and retries when the grant's rate limit is reached. Timestamps may be RFC 3339 or Unix seconds or milliseconds; an empty timestamp means now. With `--records`, each JSON line becomes an event record instead.

## Who you are

whelmo also holds **claims** about you — preferences, values, routines, facts, relationships, goals, and commitments — each with evidence pointing at the records it came from, ranked by authority (your corrections, then what you wrote, then what whelmo observed, then what an agent proposed).

```sh
quant tell "Prefers espresso after lunch" --topic coffee.timing   # states a claim
quant profile                      # your own words first, then the rest by confidence
quant claims list --status held    # what agents proposed, waiting for you
quant claims approve clm_019a…     # accept a proposal (it stays marked "inferred")
quant claims correct clm_019a… "Espresso, but never after 16:00"
```

Agents reach claims through the `memory.profile` scope: `memory.profile:summary` gives them your own words only, `:read` everything active with evidence, `:write` lets them propose (held until you approve, at most 20 per hour). Each claim carries sensitivity classes, and a grant can exclude classes outright:

```sh
quant approve K7QD-M2XA --scope memory.profile:read --scope health:summary --deny location
```

The MCP server offers `quant_profile`, `quant_propose`, `quant_context` (a budgeted packet of claims, recent memory, and matching records sized to one task), and `quant_transcripts` (call, moment and speech transcripts in full) only to grants that can use them.

## Agents have to say who they are

An agent is not an anonymous reader. When one pairs, it sends what it is — product, vendor, model, version, host, and optionally who operates it — and you see that beside the pairing request, in `quant clients`, and in the app. Every read then has to carry a **purpose**, signed with the request so it cannot be stripped in flight, and an agent that reads without one is refused and the refusal audited.

Agents work question by question. Each question is stored with the purpose and model that produced it, the reads that served it are charged to it, and the answer it gave is stored with citations to the records it rests on:

```sh
quant questions                    # what agents asked, what they answered
quant questions --agent K7QD-M2XA  # just one agent's
quant questions show ques_019a…    # the question, the answer, and every read behind it
```

The app's **Questions** tab shows the same ledger: who asked, why, which model, the answer, and what was served for it. Answers are only ever served to you and to the agent that wrote them; questions left unanswered for a day are abandoned, and a grant caps how many an agent may open per hour.

## Learning on the device

whelmo can also learn, using models that run on your own machine only:

```sh
quant learn set --embed-endpoint http://127.0.0.1:11434 --embed-model nomic-embed-text --embed-dims 768 \
                --extract-endpoint http://127.0.0.1:8080 --extract-model llama3.2
quant search "when do I focus best" --mode hybrid   # or `keyword` / `similar`
quant learn show                                   # or `quant learn off`
```

The embedding endpoint (an OpenAI-compatible server such as Ollama or a llama.cpp server) powers similarity search over your screens, transcripts, and memory — hybrid by default once embeddings exist, fusing keyword and meaning rankings. The extraction endpoint reads the day's summary each evening and proposes claims about you, each grounded word-for-word in the records it read; anything touching credentials, access, grants, or money movement waits for your approval as a held claim, and every claim stays traceable to the evidence behind it. Weekly reviews (`memory.weekly`) sum up sleep, heart rate, steps, focus, and the plain correlations between them, with the numbers behind each finding.

Endpoints must be literal loopback addresses (`127.0.0.1` or `[::1]`), so vault text can never leave the machine through a changed DNS name or a proxy — and everything is off until you configure it.

## Scopes

A scope is `<target>:<permission>`. Targets are `*`, a family (`health`), or a stream and its children (`sensor.vest`). Read permissions nest: `raw` includes `read`, which includes `summary`.

| Permission | Allows                                                                                       |
| ---------- | -------------------------------------------------------------------------------------------- |
| `summary`  | Aggregates: counts, durations by app or posture or sleep stage, min/mean/max per time bucket. |
| `read`     | Individual records and raw samples, with text sanitised and secrets redacted.                |
| `raw`      | Also screenshots and audio.                                                                  |
| `write`    | Sending data in (for capturing devices). Never implies reading.                              |

`audit:read` lets a client read its own audit entries. `companion:write` lets a phone or desktop companion submit a question to one approved agent and read its reply; no read or write scope implies it.

| Family     | Streams                                                                                    |
| ---------- | ------------------------------------------------------------------------------------------ |
| `screen`   | `screen.frame`: on-screen text, app, window title, screenshot                               |
| `audio`    | `audio.transcript`: speech and its transcript; `audio.buffer`: the Rewind rolling buffer; `audio.clip`: a saved moment. Audio media is kept 24 hours by default, saved clips until you delete them |
| `apps`     | `apps.focus`: which app and window had focus (on the desktop or the phone), and for how long |
| `input`    | `input.activity`: key, click, and scroll counts per minute (never content)                  |
| `health`   | `health.heart_rate`, `health.hrv`, `health.spo2`, `health.steps`, `health.sleep`, `health.workout` |
| `motion`   | `motion.accelerometer`, `motion.gyroscope`, `motion.orientation`, `motion.posture`, `motion.gait` |
| `location` | `location.fix`, `location.visit`                                                            |
| `device`   | `device.battery`, `device.state`, `device.power`: battery level, screen and lock transitions, charging, low-power and thermal state |
| `comms`    | `comms.call`: a call noticed on a device, linked to its kept `audio.clip`; `comms.notification` |
| `sensor`   | Anything from custom hardware: `sensor.<vendor>.<channel>`                                   |
| `memory`   | `memory.note`, `memory.episode`, `memory.daily`, `memory.weekly`, `memory.profile`: what you or an agent wrote or derived, and claims about who you are |

## One application, multiple targets

whelmo has one root [`leptoskit.toml`](leptoskit.toml), one Cargo workspace and
one lockfile. Each destination selects packages from that workspace; the
public website and relay deploy independently without becoming separate apps.

| Target | Code | Responsibility |
| --- | --- | --- |
| `desktop` | `platforms/macos`, `crates/quant_service`, `crates/quant_app` | Native menu-bar service, with a window created on demand. |
| `landing` | `crates/landing_*`, `crates/quant_landing_server` | Public site, its own routes and assets; no vault access. |
| `relay` | `crates/quant_relay_server`, `crates/relay_db` | Blind encrypted-connection relay with its own metadata database. |
| `linux`, `linux-preview` | `platforms/linux`, `crates/quant_service`, `crates/quant_app` | The same window as a GTK 4 app; capture runs in `quantd`. A development build, not a release. |
| `windows`, `windows-preview` | `platforms/windows`, `crates/quant_service`, `crates/quant_app` | The same window as a Win32 app; capture runs in `quantd.exe`. A development build, built in CI only; not yet run by hand on Windows. |
| `android` | `platforms/android`, `crates/quant_phone`, `crates/quant_app` | Phone collector for location, app usage, battery and heat. A development build, not a release. |
| `ios` | `platforms/ios`, `crates/quant_phone`, `crates/quant_app` | The same collector on an iPhone; app usage is lock and unlock only. A development build, not yet run on a device. |
| `wearos`, `watchos` | `platforms/wearos`, `platforms/watchos`, `crates/quant_phone`, `crates/quant_app` | Watch collectors (Wear OS 3+ and Apple Watch). Development builds, not releases. |
| `harmonyos`, `harmonyos-watch` | `platforms/harmonyos`, `crates/quant_phone`, `crates/quant_app` | Experimental HarmonyOS phone, tablet, and watch collectors. Development builds, not releases. |
| `web` | `crates/quant_app`, `crates/quant_web_server` | Local owner sign-in and daemon vault status in the browser. Development builds for loopback use. |

From the repository root:

```sh
leptoskit targets
scripts/build-macos.sh desktop --release
leptoskit --app-target landing dev
leptoskit --app-target relay build --release
leptoskit --app-target web build --release
scripts/android-device.sh          # build the phone app and run it on a USB phone
scripts/ios-device.sh              # the same in the iOS simulator, or on an iPhone
```

Use the CLI from the SDK release pinned in `Cargo.toml`. Public assets live in
`assets/landing`; product assets live in `assets/app`. Builds go to
`dist/<target>` and generated native state stays under `.leptoskit/<platform>`.
The original core crates remain unchanged in role: capture, encrypted storage,
permissions, derivation, CLI and MCP. `cargo test` selects those core packages;
target-specific checks run separately in CI within the same workspace.

With `quant daemon` running, use `cargo run --locked -p quant_web_server -- --assets dist/web`
and open [the local owner console](http://127.0.0.1:7718). For a custom vault,
pass the same `--vault` to both processes. The browser build and the public
landing site run on separate listeners. See the local gateway instructions
and browser checks. [Deployment plan](docs/deployment-plan.md#local-product-web-gateway)

See [project layout](docs/project-layout.md), [desktop](docs/desktop.md),
[phone](docs/phone.md), [landing](docs/landing.md), and [relay](docs/relay.md). Follow the
[deployment plan](docs/deployment-plan.md) when preparing or deploying a release.
Update all SDK pins and
the single lockfile with `python3 scripts/update-leptoskit.py --no-check`.

## Inspiration

- [kizuki](https://github.com/Illuminfti/kizuki) for its capture-to-memory ledger, agent grants, and redaction.
- [screenpipe](https://screenpi.pe) for continuous screen and audio capture exposed to agents.
- Backtrack for keeping the last day of audio around in case it matters.

## License

[Unlicense](license).
