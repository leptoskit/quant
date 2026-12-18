# Start recording today

The shortest path from a checkout to whelmo recording your computer, keeping
your calls, and letting you clip the last minutes back. Each section stands on
its own. Run the commands from the repository root, one line at a time (they
work the same in zsh, bash and Nushell).

What you get on every computer:

- **Rewind**: a private rolling recording of the last 24 hours of your
  microphone and everything the computer plays. Nothing is transcribed while
  it records.
- **Calls**: when Zoom, Meet, Teams, FaceTime, Slack, Discord and others hold
  the microphone, the call's stretch of Rewind is kept as a clip and
  transcribed on the machine.
- **Clip it back**: open the window and tap 1, 5 or 15 minutes, or 1 hour, on
  the **Now** tab, or run `quant rewind save 10m`. Clips land under **Clips**
  with a transcript.

Recording laws differ. In many places everyone on a call must agree to being
recorded, so tell people.

## macOS

You need Xcode, [Rust](https://rustup.rs), and macOS 14.2 or later for call
detection.

```sh
git pull
cargo install --path crates/quant_cli
quant init                       # choose a passphrase; the key goes in your keychain
quant service install            # starts the daemon now and at login
quant status                     # each source and what it is doing
```

macOS asks once for **Microphone** (Rewind and calls) and **Screen Recording**
(screenshots and window titles); allow both for `quant` in System Settings,
Privacy & Security.

`quant service install` starts recording straight away and again at every
login, with the default sources on: Rewind's 24-hour microphone and
system-audio buffer, call recording, screenshots, the apps in front, and input
counts. To try whelmo without recording anything, run
`quant daemon --no-capture` in the foreground instead of installing the
service.

Then the window. It needs the Leptoskit CLI from the release that `Cargo.toml` pins:

```sh
version=$(sed -n 's/^leptoskit = { version = "=\([0-9][0-9.]*\)".*/\1/p' Cargo.toml)
cargo install --locked leptoskit_cli --version "=$version"
scripts/build-macos.sh desktop
open .leptoskit/macos/App.app
```

## Linux

Tested on Ubuntu 24.04 with PulseAudio and PipeWire (through
`pipewire-pulse`). Screenshots and the live listener are macOS only for now.

```sh
sudo apt install ffmpeg pulseaudio-utils xdotool libgtk-4-dev
cargo install --path crates/quant_cli
quant init                       # the key goes in GNOME Keyring, KWallet or KeePassXC
quant service install            # a systemd user service, now and at login
quant status
```

If `quant init` says no keyring answered, unlock or start your keyring and run
`quant remember-key`.

The window (GTK 4), with the Leptoskit CLI from the pinned release as above:

```sh
scripts/build-linux.sh linux
.leptoskit/linux/app/quant
```

`scripts/build-linux.sh linux-preview` builds the same window with
illustrative data and no vault, to look at the design.

Transcripts on Linux come from [whisper.cpp](https://github.com/ggml-org/whisper.cpp):
build or install its `whisper-cli`, download a model such as
`ggml-base.en.bin`, then `quant capture set --whisper-model PATH`.

## Windows

Windows 10 or 11. Screenshots and the live listener are macOS only for now.
Run these in PowerShell:

```powershell
winget install Gyan.FFmpeg StrawberryPerl.StrawberryPerl NASM.NASM
. scripts\windows-build-tools.ps1      # Perl and NASM for the crypto build, once per shell
cargo install --path crates/quant_cli   # installs quant.exe and quantd.exe
quant init                       # the key goes in Windows Credential Manager
quant service install            # starts quantd now and at sign-in
quant status
```

In Settings, Privacy & security, Microphone, turn on **Microphone access** and
**Let desktop apps access your microphone**. Windows records which app holds
the microphone there, and that is how whelmo notices a call. Rewind records the
microphone and whatever the default speakers play.

The daemon listens on a private loopback port only your account can find; it
runs without a console and logs to `logs\quantd.log` in the vault
(`%LOCALAPPDATA%\Quant`). `quant service uninstall` stops it and removes it
from sign-in.

The window needs the Visual Studio C++ build tools and the Leptoskit CLI from
the pinned release as above:

```powershell
scripts\build-windows.ps1 windows
.leptoskit\windows\app\quant.exe
```

`scripts\build-windows.ps1 windows-preview` builds it with illustrative data.
Transcripts come from whisper.cpp's `whisper-cli.exe` on your `PATH`, then
`quant capture set --whisper-model PATH`, as on Linux.

## Android phone

The phone app sends where you are, which apps you use, battery and motion to
the vault on your computer. Phones never let another app record a call, so
take calls you want kept on the computer ([why](phone.md#calls-on-a-phone)).

With the phone on USB with USB debugging allowed, and the Android SDK and NDK
from Android Studio:

```sh
scripts/android-device.sh doctor     # checks tools and the phone, prints fixes
scripts/android-device.sh            # builds, installs and opens the app
```

To skip the build, download the `quant-android-debug` artifact from the latest
`application-targets` run on `main` and run
`scripts/android-device.sh install path/to/app-debug.apk`.

Pair it with the computer on the same network:

```sh
quant service install --tcp 0.0.0.0:7717
```

(On Windows, allow `quantd.exe` on private networks when the firewall asks.)

Open the window's **Devices** tab, choose **Connect a phone**, and scan the code
with the phone's camera (or paste the link into the app). The phone shows a
pairing code; approve it in the window's **Agents** tab after checking the code
matches. Over USB instead of Wi-Fi: `scripts/android-device.sh usb`, then
`quant link --host 127.0.0.1 | scripts/android-device.sh link`.

## When something is off

- `quant status` names the stopped source and why, such as a missing tool or a
  permission.
- `quant rewind status` shows how many hours are buffered.
- `quant history` (or the **History** tab) lists everything captured; delete
  anything there.
- Pause with the window's **Now** tab or `quant capture pause --minutes 30`.
