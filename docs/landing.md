# whelmo landing page

The public frontend of the whelmo application. It carries the promise
"Make sense of your life." and shows rather than tells: the home page is one
line, drawn as you scroll, through a film, one landscape of a day, a notebook,
an agent and at most 170 words.
A plain-language privacy page and a support page (which also holds the
questions people ask) sit beside it. It shares the root Cargo workspace and
`leptoskit.toml`, but has its own routes, public assets, server package and
independent deployment. It has no database or vault credentials.

The design is "a field notebook for your life": warm paper, confident ink, and skribble's yellow used only as a highlighter. Layout and type live in [`assets/landing/app.css`](../assets/landing/app.css); the ink is drawn by `leptoskit_skribble`, built on [skribble](https://github.com/openbudgetfun/skribble)'s framework-free core, and is vector, so the page itself ships no images. It follows `prefers-color-scheme` (chalk on charcoal in the dark) and has a toggle.

### One line: capture everything, share what you choose, decide better

The violet line is your trail and the coral dot riding its tip is you. It runs unbroken from the headline to the footer, and it is the layout: there are no section cards, numbers or dividers. In order, `/` holds:

1. **Hero.** The headline with its highlighter, one line, the install action from [`install.rs`](../crates/landing_app/src/components/install.rs), and the film. The dot waits beside "your life." and the line drops down the film's frame.
2. **Your day leaves a trail.** One wide landscape, the window's width up to 1280px, labelled once as illustrated examples, with no cards or rows. The line walks a street of real buildings (home, a coffee shop, an office, a park) with footsteps, a coffee cup and a heartbeat blip, and ends at a ringing phone it threads through; becomes a call's waveform between two speech bubbles, and a dashed arrow carries the call down into the replay; draws a big speech bubble round a scribbled sentence whose lettered "um", "like", "um" are circled in coral, struck out, and the sentence tightens ("Could I say it better?"); the bubble's tail runs straight into a laptop, where the line writes quickly past a message ping; the screen goes dark under a crescent and stars as the line leaves it, and the page falls into night, under a moon that is already up in the evening sky. Night darkens the page itself around the dot (`#night-wash`, a full-width layer whose opacity follows the line, with its own colour in each theme), the stars and moon come out, the line becomes a sleep wave, and morning lifts it with a sunrise. Each scene starts the next: the phone, the arrow, the bubble's tail and the dark screen are each drawn as the hand-off, so no screen of the day stands empty. Scenery waits unseen until it comes into view, then rises and inks in as it reaches the bottom eighth of the window or as the dot passes it, whichever is first, so no screen holds only ghosts and the words beside a drawing never wait for it. Each scene leaves a thin strand beside the line, so four travel together by the end. The question for each scene sits in its open sky; the screen is a quick wordless moment.
3. **Locked, on your devices.** The strands wind into the big open violet notebook, and while it is still in the middle of the window the cover turns, the strap draws across and the coral lock clicks shut with a small bounce, all scrubbed by scroll. A link goes to `/privacy`.
4. **You choose what each one sees.** The cast the page shares with the film ([`cast.rs`](../crates/landing_app/src/components/cast.rs)), three times over ([`agents.rs`](../crates/landing_app/src/components/agents.rs)): the closed notebook hands a strand to each stream's row (its name and drawing on it, then a big drawn switch like a valve); beyond the switches the strands fan out as hand-bent wires to three agents, black folded-corner sheets with big white eyes and small legs, each told apart by a drawn prop and a one-word job under it: the coach (a coral cap and a whistle), the planner (a calendar page) and the writer (a yellow pencil). Each agent has its own four grants (`GRANTS`): the coach starts with places and sleep, the planner with calls, and the writer with nothing, so it sits in a dark patch with a shrug. A wire runs from a stream to an agent exactly while that agent is granted it, so who reads what shows for all three at once, before anything is touched. One agent is picked (the coach at first): its job is highlighted, its wires are bold (with a rim of paper, so a bold wire reads as passing over a thin one where they cross), and the four switches show and set its grants, each named for its stream and its agent ("Calls, for the coach"). Tapping another agent picks it: the switches turn to its grants, the bubble moves to it and says its advice, and tomorrow changes to what it may read. Flipping a switch on sends that stream's drawing along its strand and wire into the picked agent, which watches it come, gulps and lights up; flipping it off pulls the wire back and the agent frowns. The notebook, the switches, the three agents and the suggestion fit one window on desktop and on a phone; on desktop the notebook is drawn smaller and the agents larger, about 120px wide, so the agents carry the scene.
5. **Better decisions, from your own life.** [`payoff.rs`](../crates/landing_app/src/components/payoff.rs) holds `ADVICE`: one suggestion for each of the sixteen choices of streams, the most streams first, so every flip changes it; the stylesheet shows the one whose streams are exactly those shared, and with none the agent says "Nothing shared. Nothing seen." The line leaves the board and draws tomorrow (labelled "tomorrow, illustrated"), a second day in the same hand as the first, the full width of the window up to 1280px: from home past the office, through the afternoon's call and the evening's laptop, into a torn-out piece of night sky (the first night's blue, a lighter indigo on charcoal) and the next sunrise, right under the board so the switches, the agents, the suggestion and the whole of tomorrow share one view at 1440x900; on a phone tomorrow is a three-row snake under the suggestion, its night a torn piece of sky closing the bottom row, and it fits one screen with the heading after it. Tomorrow is finished from the start, never pencil: what goes as today went is drawn in plain ink (the house, the office, the late long call under a plain bubble, the laptop open late, the restless night), and the line inks it over in violet as the dot walks it. Each stream changes its own stretch, in colour under a stroke of the highlighter, and the changes combine: Places adds a walk round a park, with coral footsteps; Calls moves the late, long call to a short one earlier, under a violet bubble; Screen shuts the laptop under a yellow clock at eleven where the screen's writing ran late; Sleep turns the restless night (a jagged wave with coral jolts and a cloud over the moon) into a long, calm one with the Zs, more stars and two bright ones. With nothing shared tomorrow is drawn as the day before went, all in plain ink; with Places off, the plain stretch where the walk would go holds a bus at its stop, the commute as it was, in the same plain ink. Both ways of each stretch are in the markup (`data-was="N"`, `data-will="N"`), and the stylesheet shows the way the switches pick, following the picked agent's grants, so the picture is right before hydration and without script and always agrees with the suggestion beside it; every suggestion names only what its picture shows (see `ADVICE`). With motion, a flip (or a pick that changes a stream) sends a big yellow spark (`#share-N-spark`) out of the agent speaking, flies it to the line and runs it along the drawn line through tomorrow to the middle of the stretch that changes; it bursts there, the plain way goes, the new way comes in (the line redraws it from its start where the dot has already been), the new props spring up and the highlighter sweeps under them. Taking a stream back undoes its change at once: the props drop, the highlighter pulls back and the plain way returns. The heading closes the section after the picture.
6. **Start on your Mac.** The install actions, where whelmo stands, and what installing the service starts recording, with a link to the source guide. The line comes down the right-hand edge, turns in through the room a wordmark could take after the mark, folds into the whelmo mark's wave, and the dot hops up to become its sun. Only the mark is drawn; the room to its right is kept for a wordmark.

The agents are radios and the grants checkboxes, plain form controls that the stylesheet follows with `:has(:checked)` and sibling selectors: each agent's radio, its four grants, its four wires and the agent itself are siblings in one `display: contents` group, so `[data-p]:checked ~ [data-s="N"]:checked` is the picked agent's grant whichever agent it is. The other agents' switches are `display: none`, so the four in view are always the picked one's. All of it works by keyboard (arrow keys pick, Tab goes on to that agent's switches), before hydration and without script. Keep the visible words in `<main>` of `/` at 170 or fewer with the defaults showing (the browser check counts them), and body copy at 17px or more. Keep the home document at 110,000 bytes or fewer over the wire with gzip, as the server sends it (the browser check fetches `/` and weighs it); the drawings' path data is most of it (see [how the line is drawn](#how-the-line-is-drawn)). Longer explanations belong in `docs/`, on `/privacy`, or in the questions on `/support`.

Write every demo as something whelmo can do today: an encrypted local vault, per-agent grants, sleep, location and health streams, call clips transcribed on the Mac, focused apps and screen text. Write the questions as things you can ask. Do not draw speaker labels on calls, imported location history, released phone apps, built-in speech coaching, or a signed download while `MACOS_RELEASE_AVAILABLE` is `false`.

### How the line is drawn

Each scene writes where the line passes as data in its own markup, so the route follows the real layout and the server render stays the single source. [`spine.rs`](../crates/landing_app/src/spine.rs) owns the format, shared by the server and the browser:

- `data-spine` lists waypoints as `x,y[@dx,dy][:mark]`: `x,y` in thousandths of the element's box, `dx,dy` in pixels, and an optional mark (`c` corner, `sN` strand N leaves, `n`/`w` night falls and lifts, `m`/`e` into and out of the notebook, `k` the strands are at the agent by here, `pN` strand N peels off, `g` the switch on a strand's tail, `a` the strands arrive, `h` the dot hops), then an optional condition: `?N` keeps the point only while stream N is shared, `!N` only while it is not. Tomorrow writes each stretch both ways with these, so the line takes the way the switches pick. `data-spine-narrow` replaces it below 900px; an empty value means the line skips the element at that width. Phones get their own route down a rail in the left margin, so the line never crosses words or controls; there the strands run close beside the rail and leave the notebook as a staircase (Places lowest and nearest the rail, Sleep highest), so none loops into the margin or crosses another.
- `data-tail="N=points|…"` gives strand N's waypoints after it peels off (through its switch to where the wires fan out); `data-tail-narrow` replaces it below 900px. The engine continues each strand along the picked agent's wire (`#wire-K-N`), bending where the stylesheet bends it, so a stream's drawing travels into the agent speaking.
- The home page's markup is written compact before it is sent ([`compact.rs`](../crates/landing_app/src/compact.rs)): path data is relative, with only the separators SVG needs, and each canvas keeps its points to the step it is drawn at (half a unit on the wide canvases, a quarter on the phone ones, a tenth on small icons; each about a third of a CSS pixel or finer at the largest size it is shown), so the rough strokes keep every wobble. The generated style scopes get short names (`lk0`, `lk1`, …) in the markup and the stylesheet alike, and lengths lose their float noise (`20.080000162124634%` becomes `20.08%`, never a different `f32`). `/privacy` and `/support` are left as rendered: the support page's markers are edited in the browser as absolute path data.
- Each drawing also carries its own stretch of the line as a static layer marked `data-line`. Without script, under print, or before hydration, those stretches are what shows; once the script draws the whole line it hides them. Smooth runs are drawn as one rough curve each and only corners as straight segments, which keeps the server HTML small.

[`hydrate/journey.rs`](../crates/landing_app/src/hydrate/journey.rs) is the engine. It reads every waypoint in document order, builds one smooth line through them (tangents kept level at turns, so a curve never bulges past its waypoints and off a rail), and draws it as short pieces revealed with `stroke-dashoffset`. The pieces go into one small SVG per 1100px stretch of the page, each sized to what it holds, so drawing the tip repaints one stretch rather than a page-tall layer; decorative drawings take no pointer events, so hovering never hit-tests the ink. The strands' ways from the notebook to the agent are timed to finish just before the `k` mark, so they are drawn by the time the switches are in view. The engine also scrubs the notebook's cover, strap and lock, sets the night wash's opacity, moves each switched-on stream's drawing along its strand, and points the agent's pupils at the dot or at whatever is coming in (only while its eyes are in the window: a write off screen still made Chromium sort every layer of the page again, so they turn on the first frame back in view); its mood (`data-mood` on the picked `#agent-K`) is set for a moment after each flip. Each scroll position maps to a distance along the line through precomputed keys, so the tip neither races through loops nor stalls on straight runs, and the dot rides it 55 to 65% down the window. The dot eases toward its place by elapsed time, not frame count, and on any frame where easing would leave it outside the window it moves on along the line to the first point inside, so it is on screen in every painted frame however slow the machine. The dot is two circles on a clear, page-sized sheet (`#spine-ride`) that sits on a layer of its own and never moves; the engine moves the dot by its circles' centres. Measured in Chromium, moving any layer or transform each frame (the dot's own layer, `translate`, `left`/`top`, a transform on an SVG group) made the browser rebuild every layer of the page every frame, while moving the circles redraws a few pixels of the sheet and nothing else, roughly halving the per-frame layer work. So besides `stroke-dashoffset`, `transform` and `opacity`, the dot's `cx`, `cy` and `r` change per frame; nothing changes that lays out the page. The line boil (a stepped CSS animation on the agent, the notebook and the final mark) is paused while the engine runs (`data-run` on the root), so scroll frames never pay for it; the rules that boil and pause find their drawings by id or attribute (`data-part`, `data-mark`), never by tag, since a tag there made every `div` restyle each time `data-run` changed, and the window's size is read when measuring, never per frame. It re-measures on resize (a `ResizeObserver` on the page and the window's `resize`), when fonts load, on a theme change and when a switch flips (the strand that changed redraws at once, so nothing waits on scroll). In tomorrow the scene's own ink layers stay visible once the script runs, so tomorrow is finished wherever the dot is, and the line inks over them in violet as the dot walks. On a flip, or a pick that changes what is shared, the engine flies that stream's spark from the agent speaking to the line and runs it on to the middle of its stretch, bursts it there, and redraws the stretch from its start (or at once when a stream is taken back); pieces of the line in tomorrow's night get the `spine-dark` class and glow a lighter violet there.

Motion rules: native scrolling only (one passive scroll listener and one `requestAnimationFrame` loop that sleeps when the dot rests and no flip is playing), no sticky scenes, and only `transform`, `opacity` and `stroke-dashoffset` animate. The held drawings (the agent, the small notebook, the mark) boil a hair a few times a second with a stepped transform. There is no animation or smooth-scroll library. Under `prefers-reduced-motion` the script draws the whole line at once and `html[data-spine="still"]` holds every drawing finished (night down, the notebook shut and locked, the fillers caught); nothing waits on scroll, so deep links, find-in-page and print see every word. The line is `aria-hidden`, the agents are radios named by their jobs, the switches carry `role="switch"` and a name with the stream and the agent, and the suggestion's changes are spoken through a polite live region (quiet on load).

### The film

The film's files live on a media host, never in this repository. [`film.rs`](../crates/landing_app/src/components/film.rs) names them in one place: `FILM_BASE` (`https://f002.backblazeb2.com/file/slopper-media/whelmo/`, a public bucket that answers range requests and caches each file for a year, so a new cut gets new file names) and the cut, `whelmo-film-v1.2`, from which `FILM_CUT`, `FILM_WEBM`, `FILM_MP4` and `FILM_POSTER` are all built. A new cut is a one-line change there, plus `CUT` in the browser checks. The current cut crosses a hand-drawn globe for the ten years and ends on the logo. It is 1920x1080, 51.5 seconds long, with sound.

- The server markup is complete without script: a fixed 16:9 frame (no layout shift), a drawn stand-in, the poster over it, the SDK's `Video` surface over both, and "Play with sound", a plain link to the MP4 that every browser plays with its own controls.
- The SDK's `Video(player)` element renders `<video playsinline>` but carries no sources, poster or controls in server HTML, so the lightweight hydrator (`hydrate.rs`) adds the `<source>`s, poster and native controls (once metadata arrives), plays the film muted and looping while at least 60% of it is in view, and pauses it below 25%. It never plays by itself under `prefers-reduced-motion` or Save-Data, and then preloads nothing. "Play with sound" restarts it from the beginning, unmuted.
- If the film fails to load, the figure gets `data-film="failed"`: the player and its button are put away and the drawn stand-in (and poster, if it loaded) fills the frame.
- The captions file (`whelmo-film-v1.2.en.vtt`) is deliberately not attached. A cross-origin `<track>` needs `crossorigin` on the video, and a media host that then omits the CORS header would break playback itself. The film's accessible description summarises it instead. Attach the track only once the host serves `Access-Control-Allow-Origin` for both the video and the captions, and add `crossorigin="anonymous"` in the hydrator at the same time.
- To move the film, change `FILM_BASE`, rebuild, and check the page with the media served; the tests answer the media URLs themselves, so CI never depends on the host.

## Layout

| Path                         | What it is                                                                                                   |
| ---------------------------- | ------------------------------------------------------------------------------------------------------------ |
| `crates/landing_app/src/routes/`    | The file router: `index.rs` (`/`), `privacy.rs` (`/privacy`), `support.rs` (`/support`), `+not-found.rs`, and `_layout.rs` (nav, footer) |
| `crates/landing_app/src/routes.rs`  | Generated by `leptoskit routes`; committed                                                                    |
| `crates/landing_app/src/components/`| One PascalCase `#[component]` per piece of the page, written with builder calls (`View()`, `Text(…)`); `drawing.rs` stacks one skribble sketch per colour |
| `crates/landing_app/src/store.rs`   | The page's state in one Leptoskit store: theme, menu and FAQ answers (the home page's switches hold their own) |
| `crates/landing_app/src/spine.rs`   | The waypoint format the scenes write and the browser reads                                                    |
| `crates/landing_app/src/compact.rs` | Writes the home page's markup and scoped styles compact before it is sent                                     |
| `crates/landing_app/src/hydrate.rs` | The browser's small hydrator: theme, menu, FAQ and the film; `hydrate/journey.rs` draws the line              |
| `crates/landing_app/src/theme.rs`   | The palette the hand-drawn ink is painted with                                                                |
| `assets/landing/app.css`             | Type, layout, and motion, addressed by element id                                                             |
| `crates/quant_landing_server/src/main.rs`                | The SSR server: pre-renders each URL for its own route, with a 404 for unknown paths, and merges the backend |

`leptoskit --app-target landing lint` enforces that every capitalised view function is a `#[component]` and that every tree is written as builder calls (see `[lint]` in `leptoskit.toml`).

## Build and run

You need the toolchain in `rust-toolchain.toml` (it includes the Wasm target) and the leptoskit CLI from the same published release the app pins (see `Cargo.toml`):

```sh
version=$(sed -n 's/^leptoskit = { version = "=\([0-9][0-9.]*\)".*/\1/p' Cargo.toml)
cargo install --locked leptoskit_cli --version "=$version"
leptoskit --app-target landing dev                  # serve with live reload on http://127.0.0.1:3000
leptoskit --app-target landing build --release      # build the server and the client into dist/
leptoskit --app-target landing serve                # serve the release build
```

Checks:

```sh
cargo fmt --all --check
cargo clippy -p landing -p landing_app -p landing_backend --all-targets -- -D warnings
cargo test -p landing -p landing_app -p landing_backend
leptoskit format --toolchain nightly-2026-10-21 --check
leptoskit --app-target landing lint
leptoskit targets      # from anywhere in the repository
```

Keep the app on the same Leptoskit release throughout the project: `python3 scripts/update-leptoskit.py` at the repository root pins the root manifest, deployment build CLIs and the single lockfile together.
Use `--no-check` to resolve the lockfile and leave compilation and tests to CI.

## Deploy

`leptoskit generate deploy --target fly` wrote the `Dockerfile`, `.dockerignore`, and `fly.toml` here. The server answers `/readyz` and shuts down gracefully, so the same image runs anywhere a container does; run the generator with another `--target` (`compose`, `kubernetes`, or `systemd`) for those files.

```sh
fly launch --config deploy/landing/fly.toml --copy-config --no-deploy   # once, to create the app from fly.toml
fly deploy --config deploy/landing/fly.toml
```

The `Dockerfile` installs the CLI from crates.io at the same version the app pins, and `scripts/update-leptoskit.py` keeps that pin current. The site has no database and holds no secrets.

### Caching and rollouts

`/`, `/privacy` and `/support` are pre-rendered at startup and revalidate on each navigation.
Identity and gzip use strong `ETag`s derived from their respective bytes. Unknown
page URLs return `404` even on conditional requests. `/pkg` has fixed JS and Wasm
URLs, so the server sends `Cache-Control: no-store` and ignores validators from
older releases. A replacement with the same file timestamp still sends the
current bundle bytes. See the [landing deployment steps](deployment-plan.md#6-deploy-and-verify-the-landing-site)
for rollout and rollback checks.

### Browser regression checks

Against a running production build (for example on port 4202):

```sh
npm ci
npx playwright install --with-deps chromium webkit --only-shell
QUANT_SITE_URL=http://127.0.0.1:4202 npm run test:browser
```

The check covers hydration, theme persistence, type, navigation, the
170-word budget in `<main>`, the 110,000-byte gzip budget for the home
document, target sizes and text contrast, the three
agents' own grants (the opening state gives each different streams, all
drawn at once; a flip changes only the picked agent's grant and wire;
picking another agent shows its grants on the switches and changes the
advice and tomorrow; each agent remembers its grants; the writer sits in the
dark until given something) by keyboard and without script, the film
(muted autoplay and pause on scroll, reduced motion, Save-Data, "Play with
sound", a failed load, and the no-script link), the FAQ on `/support`, direct
privacy requests and 404s, the mobile menu, and no horizontal overflow at
1440, 1024, 768, 390 and 320px in both themes. In Chromium and WebKit it
checks the line: scrolling draws it and scrolling back rewinds it, the dot
stays in view at 24 positions at 1440 and 390px; with the board scrolled
into view and no more scrolling, every switch, the three agents and the
suggestion are in the window, the shared strands already reach the board,
each flip sends a drawing along its strand (or pulls its wire back), changes
the picked agent's face and changes the suggestion, and picking another agent
sends a spark and changes the suggestion and tomorrow; tomorrow shows exactly the
changes for the shared streams (none, each alone, all four and the defaults,
with and without script), with the switches in view at 1440x900 every
unchanged part of tomorrow is fully inked and in the window, a flip sends the spark, changes tomorrow and
changes the line's length, the dot stays in view through tomorrow, and the
switches, the agents, the suggestion and tomorrow's changes fit one view at
1440x900 (at 390x844, tomorrow and the heading fit one screen); at 1440x900 and 390x844 in light,
every half screen from top to bottom holds ink below the header (at least 12% of
40px cells, with the line hidden, after transitions finish); with every frame slowed by a
160ms busy loop in WebKit, the dot is in view on the first painted frame
after each scroll; a resize re-measures; and under
reduced motion the drawing is complete and still, and a flip or a pick
changes the wires and tomorrow on the next frame with no animation.
The film's URLs are answered
by Playwright routing with a short WebM and a poster encoded in the browser
at test time, so no media is committed. Full-page screenshots for every width
and theme are written to `test-results/` (ignored).
`PLAYWRIGHT_CHROMIUM_EXECUTABLE` can select an existing Chromium executable.

The portable UI uses a store scoped to each SSR render, so visitors never share
interactive state on a server thread. The browser marks completed hydration with
`data-hydrated` for these checks. Generated route compatibility conversions and
the server-function macro's required async signature have narrowly scoped Clippy
exceptions; application code still passes warnings-as-errors.

The `application-targets` GitHub Actions workflow checks the desktop, relay and landing packages in the single Cargo workspace.
For this site it also installs the pinned SDK CLI, builds the production
server/client, and runs these browser checks with screenshot and server-log
artifacts.
