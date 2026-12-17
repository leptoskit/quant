# whelmo landing page

The public frontend of the whelmo application. It carries the promise
"Make sense of your life." and shows rather than tells: the home page is one
line, drawn as you scroll, through a film, four drawings and at most 170 words.
A plain-language privacy page and a support page (which also holds the
questions people ask) sit beside it. It shares the root Cargo workspace and
`leptoskit.toml`, but has its own routes, public assets, server package and
independent deployment. It has no database or vault credentials.

The design is "a field notebook for your life": warm paper, confident ink, and skribble's yellow used only as a highlighter. Layout and type live in [`assets/landing/app.css`](../assets/landing/app.css); the ink is drawn by `leptoskit_skribble`, built on [skribble](https://github.com/openbudgetfun/skribble)'s framework-free core, and is vector, so the page itself ships no images. It follows `prefers-color-scheme` (chalk on charcoal in the dark) and has a toggle.

### One line: capture everything, share what you choose, decide better

The violet line is your trail and the coral dot riding its tip is you. It runs unbroken from the headline to the footer, and it is the layout: there are no section cards, numbers or dividers. In order, `/` holds:

1. **Hero.** The headline with its highlighter, one line, the install action from [`install.rs`](../crates/landing_app/src/components/install.rs), and the film. The dot waits beside "your life." and the line drops down the film's frame.
2. **Your day leaves a trail.** Four moments, labelled once as illustrated examples, each a question you can ask beside a drawing the line itself becomes: a route through town with pins (places), a voice waveform with speech bubbles (calls), a screen of scribbled writing with "um" and "like" circled (screen text), and dusk with a sleep wave (sleep). Each drawing leaves a thin strand beside the main line, so four strands travel together by the end.
3. **Locked, on your devices.** The strands wind into the notebook, which closes, straps and locks as you scroll, with a link to `/privacy`.
4. **You choose what each one sees.** Each strand peels off to a drawn switch (a native checkbox with the switch role) before the agent, an ink square with two eyes that follow the dot. Only sleep starts on. An "on" strand runs through to the agent; an "off" one stops in a scribble.
5. **Better decisions, from your own life.** The approved strands braid into one suggestion, which follows the switches. [`payoff.rs`](../crates/landing_app/src/components/payoff.rs) holds the precedence: the first entry of `ADVICE` whose streams are all on wins, and the last needs none ("Nothing shared. Nothing seen.", with the agent shrugging), so all sixteen choices get one. The line then goes from jagged to smooth and rises.
6. **Start on your Mac.** The line folds into the whelmo mark's wave and the dot hops up to become its sun, beside the install actions, where whelmo stands, and what installing the service starts recording, with a link to the source guide.

The switches are plain form controls that the stylesheet follows with `:has(:checked)`, so they and the suggestion work by keyboard, before hydration and without script. Keep the visible words in `<main>` of `/` at 170 or fewer with the defaults showing (the browser check counts them), and body copy at 17px or more. Longer explanations belong in `docs/`, on `/privacy`, or in the questions on `/support`.

Write every demo as something whelmo can do today: an encrypted local vault, per-agent grants, sleep, location and health streams, call clips transcribed on the Mac, focused apps and screen text. Write the questions as things you can ask. Do not draw speaker labels on calls, imported location history, released phone apps, built-in speech coaching, or a signed download while `MACOS_RELEASE_AVAILABLE` is `false`.

### How the line is drawn

Each scene writes where the line passes as data in its own markup, so the route follows the real layout and the server render stays the single source. [`spine.rs`](../crates/landing_app/src/spine.rs) owns the format, shared by the server and the browser:

- `data-spine` lists waypoints as `x,y[@dx,dy][:mark]`: `x,y` in thousandths of the element's box, `dx,dy` in pixels, and an optional mark (`c` corner, `sN` strand N leaves, `m`/`e` into and out of the notebook, `pN` strand N peels off, `a` the strands arrive, `r` the line rises, `h` the dot hops). `data-spine-narrow` replaces it below 900px; an empty value means the line skips the element at that width. Phones get their own route down a rail in the left margin, so the line never crosses words or controls.
- `data-tail="N=points|…"` gives strand N's waypoints after it peels off (through its switch to the agent, then the braid).
- Each drawing also carries its own stretch of the line as a static layer marked `data-line`. Without script, under print, or before hydration, those stretches are what shows; once the script draws the whole line it hides them.

[`hydrate/journey.rs`](../crates/landing_app/src/hydrate/journey.rs) is the engine. It reads every waypoint in document order, builds one smooth line through them (tangents kept level at turns, so a curve never bulges past its waypoints and off a rail), and draws it into one page-tall SVG as short pieces revealed with `stroke-dashoffset`. Each scroll position maps to a distance along the line through precomputed keys, so the tip neither races through loops nor stalls on straight runs, and the dot rides it 55 to 65% down the window. The dot is a small SVG of its own, moved by `transform`, so moving it repaints a few pixels rather than the whole drawing. It re-measures on resize (a `ResizeObserver` on the page), when fonts load, on a theme change and when a switch flips.

Motion rules: native scrolling only (one passive scroll listener and one `requestAnimationFrame` loop that sleeps when the dot rests), and only `transform`, `opacity` and `stroke-dashoffset` animate. There is no animation or smooth-scroll library. Under `prefers-reduced-motion` the script draws the whole line at once and `html[data-spine="still"]` holds every drawing finished; nothing waits on scroll, so deep links, find-in-page and print see every word. The line is `aria-hidden`, the switches carry `role="switch"`, and the suggestion's changes are spoken through a polite live region (quiet on load).

### The film

The film's files live on a media host, never in this repository. [`film.rs`](../crates/landing_app/src/components/film.rs) names them in one place: `FILM_BASE` (a `https://media.invalid/whelmo/` placeholder until the published host replaces it), `FILM_WEBM`, `FILM_MP4` and `FILM_POSTER`. It is 1920x1080, about 46 seconds long, with sound.

- The server markup is complete without script: a fixed 16:9 frame (no layout shift), a drawn stand-in, the poster over it, the SDK's `Video` surface over both, and "Play with sound", a plain link to the MP4 that every browser plays with its own controls.
- The SDK's `Video(player)` element renders `<video playsinline>` but carries no sources, poster or controls in server HTML, so the lightweight hydrator (`hydrate.rs`) adds the `<source>`s, poster and native controls (once metadata arrives), plays the film muted and looping while at least 60% of it is in view, and pauses it below 25%. It never plays by itself under `prefers-reduced-motion` or Save-Data, and then preloads nothing. "Play with sound" restarts it from the beginning, unmuted.
- If the film fails to load, the figure gets `data-film="failed"`: the player and its button are put away and the drawn stand-in (and poster, if it loaded) fills the frame.
- The captions file (`whelmo-film-v1.en.vtt`) is deliberately not attached. A cross-origin `<track>` needs `crossorigin` on the video, and a media host that then omits the CORS header would break playback itself. The film's accessible description summarises it instead. Attach the track only once the host serves `Access-Control-Allow-Origin` for both the video and the captions, and add `crossorigin="anonymous"` in the hydrator at the same time.
- When the real host is known, change `FILM_BASE`, rebuild, and check the page in staging with the media served; the tests answer the media URLs themselves.

## Layout

| Path                         | What it is                                                                                                   |
| ---------------------------- | ------------------------------------------------------------------------------------------------------------ |
| `crates/landing_app/src/routes/`    | The file router: `index.rs` (`/`), `privacy.rs` (`/privacy`), `support.rs` (`/support`), `+not-found.rs`, and `_layout.rs` (nav, footer) |
| `crates/landing_app/src/routes.rs`  | Generated by `leptoskit routes`; committed                                                                    |
| `crates/landing_app/src/components/`| One PascalCase `#[component]` per piece of the page, written with builder calls (`View()`, `Text(…)`); `drawing.rs` stacks one skribble sketch per colour |
| `crates/landing_app/src/store.rs`   | The page's state in one Leptoskit store: theme, menu and FAQ answers (the home page's switches hold their own) |
| `crates/landing_app/src/spine.rs`   | The waypoint format the scenes write and the browser reads                                                    |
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
170-word budget in `<main>`, target sizes and text contrast, the switches and
the suggestion they choose by keyboard and without script, the film
(muted autoplay and pause on scroll, reduced motion, Save-Data, "Play with
sound", a failed load, and the no-script link), the FAQ on `/support`, direct
privacy requests and 404s, the mobile menu, and no horizontal overflow at
1440, 1024, 768, 390 and 320px in both themes. In Chromium and WebKit it
checks the line: scrolling draws it and scrolling back rewinds it, the dot
stays in view at 24 positions at 1440 and 390px, a switch changes the
suggestion, what reaches the agent and shakes its strand, a resize
re-measures, and under reduced motion the drawing is complete and still.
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
