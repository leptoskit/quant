# Reviewing the interface

The real macOS UI can be built with disconnected, illustrative data. This is
for design review and screenshots. whelmo Preview opens a window with a visible
synthetic-data label. Its actions change in-memory state, including locking
and unlocking the preview. The app bundle identifier is
`dev.leptoskit.quant.preview`, and the host runs without a vault service or
Touch ID plugin.

Use the CLI matching the root SDK pin.

```sh
scripts/build-macos.sh desktop-preview
open .leptoskit/macos/App.app
```

For screenshots, run the executable directly so it receives the capture
settings.

```sh
QUANT_SNAPSHOT="$PWD/test-results/ui-review/desktop" \
QUANT_SNAPSHOT_APPEARANCE=light \
QUANT_SNAPSHOT_DELAY=1 \
QUANT_SNAPSHOT_STEPS='capture:overview;press:History;capture:history;press:Moments;capture:moments;press:Agents;capture:agents;press:Audit;capture:audit' \
.leptoskit/macos/App.app/Contents/MacOS/App
```

Captures are PNGs of the native interface. Use `QUANT_SNAPSHOT_APPEARANCE=dark`
to capture the dark palette. These settings affect this app process only.

The preview and desktop targets currently write to the same generated macOS
bundle path. Rebuild with `scripts/build-macos.sh desktop --release`
before packaging, then verify that `Contents/Info.plist` gives the bundle
identifier `dev.leptoskit.quant`.
Never publish an artifact built with `ui-preview` enabled. See the
[deployment plan](deployment-plan.md).

For the public website, use `leptoskit --app-target landing dev` and review
both color themes, phone and desktop widths, menu navigation, privacy routes,
the line drawn as you scroll (and with reduced motion), the agent switches and
the suggestion they choose, the film, and the FAQ on `/support`.
Screenshots, drawings and synthetic state are illustrations,
not evidence that a user's data has been recorded or analyzed.

## Call notes on Linux

Build the GTK preview with `scripts/build-linux.sh linux-preview` and open
`.leptoskit/linux/app/quant`. In **Calls**, open the Chrome call, select
the decision to highlight its source in **Transcript**, search for “Friday”,
then inspect **Context**. The Zoom example has no visible cues. Return to
**All calls → Capture settings** to inspect call-only buffering. The preview
uses illustrative speech and context. It does not play back real recordings.
