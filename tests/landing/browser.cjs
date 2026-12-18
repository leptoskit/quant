// Exercise the built, hydrated app against an already running local server.
// Run: WHELMO_SITE_URL=http://127.0.0.1:4202 npm run test:browser
// (QUANT_SITE_URL and QUANT_LANDING_URL remain accepted for existing CI.)
//
// The film lives on another host and never in this repository. These checks
// answer its URLs with Playwright routing: a short WebM and a WebP poster are
// drawn and encoded in the browser at test time, so no media is committed.
//
// The home page is one line drawn by scrolling. Its checks (the line advances
// and rewinds, the dot stays in view, each switch flip changes what reaches
// the agent, its face and its suggestion with no scrolling, reduced motion is
// complete and still, a resize re-measures) run in Chromium and WebKit.
const assert = require('node:assert/strict');
const fs = require('node:fs/promises');
const path = require('node:path');
const { chromium, webkit } = require('playwright');

const MEDIA = 'https://f002.backblazeb2.com/file/slopper-media/whelmo/';
// The film's cut, as `FILM_CUT` names it in film.rs.
const CUT = 'whelmo-film-v1.2';
const WIDTHS = [1440, 1024, 768, 390, 320];
const WORD_BUDGET = 170;
const STREAMS = ['Places', 'Calls', 'Screen', 'Sleep'];

async function checkType(page) {
  await page.evaluate(() => document.fonts.ready);
  assert(await page.evaluate(() => [...document.fonts].some(face =>
    face.family.includes('Skribble Sketch') && face.status === 'loaded'
  )), 'the sketch font loaded');
  const headings = page.locator('h1, h2, h3, :is(h1, h2, h3) span');
  assert(await headings.evaluateAll(nodes => nodes.every(node =>
    !node.textContent.trim() || getComputedStyle(node).fontFamily.includes('Skribble Sketch')
  )), 'headings use the notebook hand');
  // The agent's suggestion is a speech bubble in the drawing, so it speaks
  // in the hand; every other paragraph is body copy.
  assert(await page.locator('p:not(#say), p:not(#say) span').evaluateAll(nodes =>
    nodes.every(node => getComputedStyle(node).fontFamily.includes('sans-serif'))
  ), 'body copy stays in sans');
  const small = await page.locator('main p, main p > span').evaluateAll(nodes =>
    nodes.filter(node => node.textContent.trim() && parseFloat(getComputedStyle(node).fontSize) < 17)
      .map(node => `${node.textContent.slice(0, 30)}: ${getComputedStyle(node).fontSize}`)
  );
  assert.deepEqual(small, [], 'body copy stays at 17px or more');
}

async function checkNav(page, menu = false) {
  const links = page.locator(menu ? '#nav-menu a' : '#nav-links a');
  assert.deepEqual(await links.allTextContents(),
    menu ? ['Your day', 'Agents', 'Privacy', 'Start', 'GitHub'] : ['Your day', 'Agents', 'Privacy', 'Start']);
  const offsets = await links.evaluateAll(links => links.map(link => {
    const center = rect => rect.top + rect.height / 2;
    const text = document.createRange();
    text.selectNodeContents(link.querySelector('span'));
    const target = link.closest('#nav-bar')?.querySelector('#theme-toggle') ?? link;
    return center(text.getBoundingClientRect()) - center(target.getBoundingClientRect());
  }));
  assert(offsets.every(offset => Math.abs(offset) <= 2), `link text offsets: ${offsets}`);
  // Every in-page link lands on a section that exists.
  const anchors = await links.evaluateAll(links => links.map(link => link.getAttribute('href'))
    .filter(href => href.startsWith('/#')).map(href => href.slice(2)));
  for (const id of anchors) assert.equal(await page.locator(`#${id}`).count(), 1, `#${id} exists`);
}

async function checkTheme(page, mode, name) {
  const button = page.getByRole('button', { name, exact: true });
  assert.equal(await button.textContent(), '');
  assert.equal(await button.locator('svg:visible').count(), 1);
  assert(await button.locator(`#theme-${mode}`).isVisible());
}

async function checkHero(page) {
  const { line, marker, title } = await page.evaluate(() => {
    const rect = selector => document.querySelector(selector).getBoundingClientRect().toJSON();
    return { line: rect('#hero-line-2'), marker: rect('#hero-title svg path'), title: rect('#hero-title') };
  });
  assert(line.left >= marker.left && line.right <= marker.right && marker.bottom >= line.bottom - 2, 'highlight spans the phrase');
  assert(marker.right <= title.right + 2 && title.height < marker.height * 2.2, 'two-line hero fits');
  assert(await page.evaluate(() => document.querySelector('#nav-tools').getBoundingClientRect().right <= innerWidth),
    'navigation fits the viewport');
}

// The film's box is exactly 16:9 and, on a phone, on screen without scrolling.
async function checkFilmBox(page) {
  // The layout box: the frame is drawn a half degree off square.
  const frame = await page.locator('#film-frame').evaluate(el => ({
    width: el.offsetWidth, height: el.offsetHeight, bottom: Math.round(el.getBoundingClientRect().bottom + scrollY),
  }));
  assert(Math.abs(frame.width / frame.height - 16 / 9) < 0.01, `film is 16:9: ${frame.width}x${frame.height}`);
  return frame;
}

// Words a sighted visitor can read in <main>: text that is rendered, not
// folded away, and not a one-pixel screen-reader note.
async function visibleWords(page) {
  return page.evaluate(() => {
    const main = document.querySelector('main');
    const walker = document.createTreeWalker(main, NodeFilter.SHOW_TEXT);
    let count = 0;
    for (let node = walker.nextNode(); node; node = walker.nextNode()) {
      const parent = node.parentElement;
      if (!parent.checkVisibility({ visibilityProperty: true, opacityProperty: true })) continue;
      const rect = parent.getBoundingClientRect();
      if (rect.width <= 1 || rect.height <= 1) continue;
      count += node.textContent.split(/\s+/).filter(word => /[\p{L}\p{N}]/u.test(word)).length;
    }
    return count;
  });
}

// Every interactive target on the home page is at least 44px both ways.
async function checkTargets(page) {
  const small = await page.locator(
    'main a, main input, main button, main label'
  ).evaluateAll(nodes => nodes.filter(node => node.checkVisibility())
    .map(node => {
      const target = node.matches('label') ? node.closest('[id$="-chip"]') ?? node : node;
      const rect = target.getBoundingClientRect();
      return { id: node.id || node.textContent.trim().slice(0, 20), w: rect.width, h: rect.height, label: node.matches('label') };
    })
    // A label is a second way to the control it names, which is itself a full target.
    .filter(target => !target.label && (target.w < 44 || target.h < 44)));
  assert.deepEqual(small, [], 'targets are at least 44px');
}

// Text colour against the page's paper, for the text the new page adds.
async function checkContrast(page) {
  const low = await page.evaluate(() => {
    const rgb = value => value.match(/[\d.]+/g).slice(0, 3).map(Number);
    const luminance = ([r, g, b]) => [r, g, b].map(c => {
      c /= 255;
      return c <= 0.03928 ? c / 12.92 : ((c + 0.055) / 1.055) ** 2.4;
    }).reduce((sum, c, i) => sum + c * [0.2126, 0.7152, 0.0722][i], 0);
    const paper = rgb(getComputedStyle(document.body).backgroundColor);
    // Night falls behind its scene as a wash of its own: words in the night
    // scene are read against the night while the wash is up.
    const wash = document.querySelector('#night-wash');
    const night = Number(getComputedStyle(wash).opacity) > 0.5
      ? getComputedStyle(wash.parentElement).getPropertyValue('--night').trim().match(/\w\w/g).map(hex => parseInt(hex, 16))
      : null;
    const selectors = ['#hero-lede span', '#day-note', '#moment-0-ask', '#moment-0-answer', '#moment-3-answer',
      '#day-night [data-note]', '#vault-words p span', '#vault-privacy', '#share-0-label', '#say-0', '#say-11',
      '#payoff-note', '#payoff-title',
      '#start-status span', '#start-consent > span', '#start-guide', '#film-play > span:last-child'];
    return selectors.flatMap(selector => {
      const el = document.querySelector(selector);
      const scene = night && el.closest('#day-night-wrap');
      let background = scene ? night : paper;
      for (let node = el; node && node !== scene; node = node.parentElement) {
        const color = getComputedStyle(node).backgroundColor;
        if (!color.includes('rgba(0, 0, 0, 0)') && color !== 'transparent') { background = rgb(color); break; }
      }
      const [a, b] = [luminance(rgb(getComputedStyle(el).color)), luminance(background)];
      const ratio = (Math.max(a, b) + 0.05) / (Math.min(a, b) + 0.05);
      return ratio < 4.5 ? [`${selector}: ${ratio.toFixed(2)}`] : [];
    });
  });
  assert.deepEqual(low, [], 'text contrast is at least 4.5:1');
}

// "You choose what each one sees": four switches, calls and sleep on. An
// "on" strand runs through to the agent, an "off" one stops in a scribble,
// and the one suggestion follows what is shared. `live` is false without
// script, where the suggestion is CSS alone and nothing writes the live
// region.
const DEFAULTS = [false, true, false, true];

// Tomorrow shows each stream's change exactly while it is shared, and today's
// way otherwise: with motion a change may still be landing, so wait for it.
const tomorrowFollows = page => page.waitForFunction(() => [0, 1, 2, 3].every(stream => {
  const on = document.querySelector(`#share-${stream}`).checked;
  const seen = way => Number(getComputedStyle(document.querySelector(`#tomorrow [data-${way}="${stream}"]`)).opacity);
  return on ? seen('will') === 1 && seen('was') === 0 : seen('will') === 0 && seen('was') === 1;
}), null, { timeout: 5000 });

// Sets the switches to `want` by clicking them, as a visitor would.
async function share(page, want) {
  for (const [stream, on] of want.entries()) {
    if (await page.locator(`#share-${stream}`).isChecked() !== Boolean(on)) {
      await page.locator(`#share-${stream}-switch input`).click({ noWaitAfter: true });
    }
  }
}

// For nothing shared, each stream alone, and all four, tomorrow shows exactly
// the changes for the streams shared, then the defaults come back.
async function checkTomorrow(page, label) {
  for (const want of [[0, 0, 0, 0], [1, 0, 0, 0], [0, 1, 0, 0], [0, 0, 1, 0], [0, 0, 0, 1], [1, 1, 1, 1]]) {
    await share(page, want);
    await tomorrowFollows(page).catch(error => {
      throw new Error(`${label}: tomorrow shows the changes for ${want.join('')}: ${error.message}`);
    });
  }
  await share(page, DEFAULTS);
  await tomorrowFollows(page);
}

const shrugs = page => page.locator('#agent-lids').evaluate(el => Number(getComputedStyle(el).opacity));

async function checkSwitches(page, { live = true } = {}) {
  const switches = page.getByRole('switch');
  assert.deepEqual(await switches.evaluateAll(nodes => nodes.map(node => node.labels[0].textContent)), STREAMS);
  const states = () => page.locator('#share-rows > li').evaluateAll(rows => rows.map(row => {
    const shown = selector => row.querySelector(selector).checkVisibility();
    return {
      on: row.querySelector('input').checked,
      reaches: shown('[id$="-wire"]'),
      stops: shown('[id$="-knot"]'),
      said: [...row.querySelectorAll('[id$="-yes"], [id$="-no"]')].filter(el => el.checkVisibility()).map(el => el.textContent),
    };
  }));
  const row = (on, name) => ({
    on, reaches: on, stops: !on, said: [on ? `${name}: the agent can read it.` : `${name}: the agent sees nothing.`],
  });
  assert.deepEqual(await states(), STREAMS.map((name, index) => row(DEFAULTS[index], name)));
  // The suggestion shows exactly one piece of advice. The live region stays
  // quiet on load and says each change politely.
  const advice = async (expected, { said = true } = {}) => {
    await page.waitForFunction(text => {
      const shown = [...document.querySelectorAll('#say > span:not(#say-live)')].filter(el => el.checkVisibility());
      return shown.length === 1 && shown[0].textContent === text;
    }, expected);
    if (live && said) await page.waitForFunction(text => document.querySelector('#say-live').textContent === text, expected);
  };
  // What reaches the agent: a strand's last part shows only while it is on.
  const reaches = async (stream, on) => {
    if (!live) return;
    await page.waitForFunction(([stream, on]) => {
      const tail = document.querySelector(`#spine-${stream}-c`);
      if (!tail) return false;
      const opacity = Number(getComputedStyle(tail).opacity);
      return on ? opacity > 0.5 : opacity === 0;
    }, [stream, on]);
  };
  await advice('Late calls cost you 40 min of sleep.', { said: false });
  await tomorrowFollows(page);
  await reaches(3, true);
  await reaches(1, true);
  await reaches(0, false);
  assert.equal(await shrugs(page), 0, 'the agent has something to go on');

  const calls = page.getByRole('switch', { name: 'Calls' });
  await calls.focus();
  await page.keyboard.press('Space');
  assert(!(await calls.isChecked()));
  assert(await page.locator('#share-1-switch').evaluate(el => getComputedStyle(el).outlineStyle === 'dashed'),
    'the switch shows keyboard focus');
  assert.deepEqual((await states())[1], row(false, 'Calls'));
  await advice('Lights out by 11 suits you.');
  await tomorrowFollows(page);
  await reaches(1, false);
  // The name toggles its switch too.
  await page.locator('#share-3-label').click();
  assert(!(await page.getByRole('switch', { name: 'Sleep' }).isChecked()));
  await advice('Nothing shared. Nothing seen.');
  await tomorrowFollows(page);
  await reaches(3, false);
  await page.waitForFunction(() => Number(getComputedStyle(document.querySelector('#agent-lids')).opacity) === 1);
  assert.deepEqual(await states(), STREAMS.map(name => row(false, name)));
  await calls.press('Space');
  await advice('Your calls run long after four.');
  await tomorrowFollows(page);
  // Put the defaults back.
  await page.locator('#share-3-label').click();
  await advice('Late calls cost you 40 min of sleep.');
  assert.deepEqual(await states(), STREAMS.map((name, index) => row(DEFAULTS[index], name)));
}

// With the switches in view and no more scrolling, each flip shows: the
// drawing travels along its strand into the agent (or the strand snaps back
// to a scribble), the agent's face changes, and so does the suggestion; the
// switch, the agent and the suggestion are all in the window.
async function checkFlips(page, label) {
  await page.locator('#share-rows').evaluate(el => el.scrollIntoView({ block: 'center', behavior: 'instant' }));
  await settle(page);
  const scroll = await page.evaluate(() => scrollY);
  // The strands already reach the agent: each shared one is drawn to its end.
  const drawnTo = stream => page.evaluate(stream => {
    const tail = document.querySelector(`#spine-${stream}-c`);
    return parseFloat(tail.getAttribute('stroke-dashoffset')) <= 1.5 ? 1 : 0;
  }, stream);
  for (const stream of [1, 3]) assert.equal(await drawnTo(stream), 1, `${label}: strand ${stream} reaches the agent in view`);
  const look = async () => ({
    ...await page.evaluate(() => ({
      mood: document.querySelector('#agent').getAttribute('data-mood') || '',
      said: [...document.querySelectorAll('#say > span')].find(el => el.checkVisibility())?.textContent,
    })),
    line: await lineLength(page),
  });
  const inView = stream => page.evaluate(stream => ['#share-' + stream + '-switch', '#agent', '#say-bubble'].flatMap(selector => {
    const rect = document.querySelector(selector).getBoundingClientRect();
    return rect.top >= 0 && rect.bottom <= innerHeight && rect.left >= 0 && rect.right <= innerWidth ? [] : [selector];
  }), stream);
  for (const [stream, name] of STREAMS.entries()) {
    assert.deepEqual(await inView(stream), [], `${label}: ${name}'s switch, the agent and the suggestion are in view`);
    for (const on of [!DEFAULTS[stream], DEFAULTS[stream]]) {
      const before = await look();
      await page.locator(`#share-${stream}-switch input`).click({ noWaitAfter: true });
      // What reaches the agent changes at once: the drawing sets off along the
      // strand, or the strand pulls back.
      await page.waitForFunction(([stream, on]) => {
        const token = Number(getComputedStyle(document.querySelector(`#share-${stream}-token`)).opacity);
        const tail = Number(getComputedStyle(document.querySelector(`#spine-${stream}-c`)).opacity);
        return on ? token > 0.2 : tail === 0 || document.querySelector(`#spine-${stream}-b`).hasAttribute('data-going');
      }, [stream, on], { polling: 'raf', timeout: 1500 });
      await page.waitForFunction(([stream, on]) => {
        const mood = document.querySelector('#agent').getAttribute('data-mood');
        return on ? mood === 'happy' : mood === 'frown' ||
          (Number(getComputedStyle(document.querySelector('#agent-lids')).opacity) === 1);
      }, [stream, on], { polling: 'raf', timeout: 2500 });
      // The change travels on into tomorrow: switched on, a spark leaves the
      // agent for the stretch it changes; either way that stretch changes,
      // and the line takes its new way.
      if (on) {
        await page.waitForFunction(stream => Number(getComputedStyle(document.querySelector(`#share-${stream}-spark`)).opacity) > 0.5,
          stream, { polling: 'raf', timeout: 2500 });
      }
      await page.waitForFunction(([stream, on]) => {
        const seen = way => Number(getComputedStyle(document.querySelector(`#tomorrow [data-${way}="${stream}"]`)).opacity);
        return on ? seen('will') === 1 && seen('was') === 0 : seen('will') === 0 && seen('was') === 1;
      }, [stream, on], { timeout: 4000 });
      assert.notEqual(await lineLength(page), before.line, `${label}: flipping ${name} changes tomorrow's line`);
      const after = await look();
      assert.notEqual(after.said, before.said, `${label}: flipping ${name} changes the suggestion`);
      assert.equal(await page.evaluate(() => scrollY), scroll, `${label}: flipping ${name} needs no scrolling`);
      await page.waitForTimeout(150);
    }
  }
  await page.waitForFunction(() => !document.querySelector('#agent').getAttribute('data-mood'), null, { timeout: 4000 });
}

// The whole line's length, as drawn for the switches as they are.
const lineLength = page => page.evaluate(() => Math.round([...document.querySelectorAll('#spine .spine-line')]
  .reduce((sum, path) => sum + parseFloat(path.getAttribute('stroke-dasharray')) - 1, 0)));

// At 1440x900 one view holds every switch, the agent, the suggestion and all
// of tomorrow's changes, so a flip needs no scrolling to be seen; on a phone
// the heading and the whole of tomorrow fit one screen.
async function checkTomorrowInView(page, label) {
  const wide = await page.evaluate(() => innerWidth >= 900);
  const parts = wide
    ? ['#share-0-switch', '#share-3-switch', '#agent', '#say-bubble', '#tomorrow [data-was] > [data-prop]', '#tomorrow [data-will] > [data-prop]']
    : ['#tomorrow-sheet', '#payoff-title'];
  const span = () => page.evaluate(parts => {
    const rects = parts.flatMap(selector => [...document.querySelectorAll(selector)])
      .filter(el => el.getBoundingClientRect().width > 0).map(el => el.getBoundingClientRect());
    const nav = document.querySelector('#nav')?.getBoundingClientRect().bottom ?? 0;
    return { top: Math.min(...rects.map(r => r.top)), bottom: Math.max(...rects.map(r => r.bottom)), nav, height: innerHeight };
  }, parts);
  const first = await span();
  const top = await page.evaluate(() => scrollY) + first.top - first.nav - 4;
  await scrollTo(page, Math.round(top));
  await settle(page);
  const seen = await span();
  assert(seen.top >= seen.nav - 1 && seen.bottom <= seen.height,
    `${label}: ${wide ? 'the switches, the agent, the suggestion and tomorrow' : 'the heading and tomorrow'} fit one view: ${Math.round(seen.top)}-${Math.round(seen.bottom)} of ${seen.height}`);
  if (wide) await checkTomorrowInked(page, label);
  return top;
}

// With the switches in view, tomorrow is finished: home, the office, the
// night and every stretch that goes as today went are fully inked and in
// the window, never faint pencil waiting for the dot, whatever is shared.
async function checkTomorrowInked(page, label) {
  for (const want of [DEFAULTS, [0, 0, 0, 0], [1, 1, 1, 1]]) {
    await share(page, want);
    await tomorrowFollows(page);
    await page.waitForTimeout(700);
    const faint = await page.evaluate(() => {
      const sheet = document.querySelector('#tomorrow-sheet');
      // How much of it shows: its own opacity and its groups' up to the sheet.
      const strength = el => {
        let seen = 1;
        for (let node = el; node && node !== sheet; node = node.parentElement) seen *= Number(getComputedStyle(node).opacity);
        return getComputedStyle(el).visibility === 'visible' ? seen : 0;
      };
      const plain = [...document.querySelectorAll('#tomorrow-sheet > [data-prop], #tomorrow [data-fixed]')];
      for (const stream of [0, 1, 2, 3]) {
        if (!document.querySelector(`#share-${stream}`).checked) {
          plain.push(...document.querySelectorAll(`#tomorrow [data-was="${stream}"] > *`));
        }
      }
      const nav = document.querySelector('#nav')?.getBoundingClientRect().bottom ?? 0;
      return plain.filter(el => el.getBoundingClientRect().width > 0).flatMap(el => {
        const rect = el.getBoundingClientRect();
        const inView = rect.top >= nav - 1 && rect.bottom <= innerHeight + 1 && rect.left >= -1 && rect.right <= innerWidth + 1;
        const seen = strength(el);
        return seen > 0.99 && inView ? [] : [`${el.parentElement.dataset.was ? 'was ' + el.parentElement.dataset.was : el.dataset.fixed !== undefined ? 'fixed line' : 'scenery'} ${Math.round(rect.top)}-${Math.round(rect.bottom)} at ${seen.toFixed(2)}`];
      });
    });
    assert.deepEqual(faint, [], `${label}: tomorrow's unchanged parts are fully inked and in view with the switches (${want.join('')})`);
  }
  await share(page, DEFAULTS);
  await tomorrowFollows(page);
}

// The dot stays in view through tomorrow, from its first stretch to the end.
async function checkThroughTomorrow(page, label) {
  const [from, to] = await page.evaluate(() => {
    const sheet = document.querySelector('#tomorrow-sheet').getBoundingClientRect();
    return [sheet.top + scrollY - innerHeight, sheet.bottom + scrollY];
  });
  for (let step = 0; step <= 10; step++) {
    await scrollTo(page, Math.round(from + (to - from) * step / 10));
    const at = await settle(page);
    assert(at.x >= 0 && at.x <= at.width && at.y >= 0 && at.y <= at.height,
      `${label}: the dot is in view through tomorrow at ${at.scroll}px: ${Math.round(at.x)},${Math.round(at.y)}`);
  }
}

// How much of the line is drawn, and where the dot is in the window.
const tip = page => page.evaluate(() => {
  let drawn = 0;
  let total = 0;
  for (const path of document.querySelectorAll('#spine .spine-line')) {
    const dash = parseFloat(path.getAttribute('stroke-dasharray'));
    const offset = parseFloat(path.getAttribute('stroke-dashoffset'));
    total += dash - 1;
    drawn += Math.min(dash - 1, Math.max(0, dash - offset));
  }
  const dot = document.querySelector('#spine-dot').getBoundingClientRect();
  return {
    drawn, total, x: dot.left + dot.width / 2, y: dot.top + dot.height / 2,
    width: innerWidth, height: innerHeight, scroll: scrollY,
  };
});

// The dot eases after the scroll: let the pending scroll event and a frame
// run, then wait for the engine to clear data-run when it comes to rest.
async function settle(page) {
  await page.evaluate(() => new Promise(done => requestAnimationFrame(() => requestAnimationFrame(done))));
  try {
    await page.waitForFunction(() => !document.documentElement.hasAttribute('data-run'), null, {
      polling: 'raf', timeout: 15000,
    });
  } catch (error) {
    const at = await tip(page);
    throw new Error(`the line never came to rest within 15s: ${JSON.stringify(at)}`, { cause: error });
  }
  return tip(page);
}

const scrollTo = (page, top) => page.evaluate(top => window.scrollTo({ top, behavior: 'instant' }), top);

// With motion allowed, scrolling draws the line and scrolling back rewinds it,
// the dot stays in view the whole way, each switch flip visibly reaches the
// agent without scrolling, and a resize measures the page again.
async function checkJourney(type, baseURL, viewport, theme = 'light') {
  const browser = await type.launch({ headless: true });
  const label = `${type.name()} ${viewport.width}x${viewport.height} ${theme}`;
  try {
    const context = await browser.newContext({ viewport, colorScheme: theme, reducedMotion: 'no-preference' });
    await context.route(`${MEDIA}**`, route => route.fulfill({ status: 404, body: '' }));
    const page = await context.newPage();
    page.setDefaultTimeout(15000);
    const errors = [];
    page.on('pageerror', error => errors.push(error.message));
    await page.goto(baseURL, { waitUntil: 'networkidle' });
    await page.locator('html[data-hydrated="true"][data-spine="moving"]').waitFor();
    await page.evaluate(() => document.fonts.ready);
    // Content never waits on scroll: every word is there from the start.
    const hidden = await page.locator('main :is(h1, h2, p, [id$="-ask"], [id$="-answer"])').evaluateAll(nodes =>
      nodes.filter(node => node.textContent.trim() && !node.closest('#say, #film-summary') &&
        !node.checkVisibility({ opacityProperty: true, visibilityProperty: true })).map(node => node.id || node.textContent.slice(0, 20)));
    assert.deepEqual(hidden, [], `${label}: words wait for nothing`);

    const end = await page.evaluate(() => document.documentElement.scrollHeight - innerHeight);
    const SAMPLES = 24;
    const seen = [];
    for (let step = 0; step < SAMPLES; step++) {
      const top = Math.round(end * step / (SAMPLES - 1));
      await scrollTo(page, top);
      const at = await settle(page);
      seen.push(at);
      // Nothing the line does may move the scroll, as scroll anchoring on the dot once did.
      assert(Math.abs(at.scroll - top) <= 2, `${label}: the page stays at ${top}px, not ${at.scroll}px`);
      assert(at.x >= 0 && at.x <= at.width && at.y >= 0 && at.y <= at.height,
        `${label}: the dot is in view at ${at.scroll}px: ${Math.round(at.x)},${Math.round(at.y)}`);
      if (step > 0) assert(at.drawn >= seen[step - 1].drawn - 0.5, `${label}: the line advances at ${at.scroll}px`);
    }
    assert(seen[0].drawn < seen[0].total * 0.1, `${label}: little is drawn at the top`);
    assert(seen.at(-1).drawn > seen.at(-1).total - 2, `${label}: the line is whole at the bottom`);
    const middle = seen[SAMPLES >> 1];
    await scrollTo(page, middle.scroll);
    const back = await settle(page);
    assert(back.drawn < seen.at(-1).drawn * 0.8 && Math.abs(back.drawn - middle.drawn) < middle.total * 0.02,
      `${label}: scrolling back rewinds the line: ${Math.round(back.drawn)} vs ${Math.round(middle.drawn)}`);
    assert(back.y >= 0 && back.y <= back.height, `${label}: the dot is in view after rewinding`);

    // The stretch past the hop: the dot becomes the mark's sun.
    await scrollTo(page, end);
    await settle(page);
    assert(await page.locator('#start-mark[data-lit]').count(), `${label}: the mark lights at the end`);

    // Each flip, with the switches in view, sends a drawing to the agent or
    // takes it back, and the agent and its suggestion answer, and tomorrow.
    await checkThroughTomorrow(page, label);
    await checkTomorrowInView(page, label);
    await checkFlips(page, label);
    await checkSwitches(page);
    await checkTomorrow(page, label);

    // A new width measures the page again: the line follows the new layout.
    const narrow = viewport.width < 900;
    await page.setViewportSize(narrow ? { width: 320, height: 640 } : { width: 1024, height: 768 });
    await page.waitForFunction(total => {
      let sum = 0;
      for (const path of document.querySelectorAll('#spine .spine-line')) sum += parseFloat(path.getAttribute('stroke-dasharray')) - 1;
      return Math.abs(sum - total) > 1;
    }, seen[0].total);
    // The drawing covers the home page at its new size, footer aside.
    await page.waitForFunction(() => {
      const [spine, home] = ['#spine', '#home'].map(id => document.querySelector(id).getBoundingClientRect());
      return Math.abs(spine.width - home.width) < 2 && Math.abs(spine.height - home.height) < 2;
    });
    const resized = await page.evaluate(() => document.documentElement.scrollHeight - innerHeight);
    await scrollTo(page, Math.round(resized / 2));
    const after = await settle(page);
    assert(after.y >= 0 && after.y <= after.height && after.x >= 0 && after.x <= after.width,
      `${label}: the dot is in view after a resize`);
    assert(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth + 1), `${label}: no overflow after a resize`);
    assert.deepEqual(errors, [], `${label}: no page errors`);
    await context.close();
    console.log(`Journey ${label}: ${SAMPLES} positions in view, line ${Math.round(seen.at(-1).total)}px`);
  } finally {
    await browser.close();
  }
}

// On a slow machine every frame is long. Each frame here busies the main
// thread for 160ms first; after any scroll the dot must still be in the
// window by the next painted frame, with no settling time.
async function checkSlowFrames(type, baseURL, viewport) {
  const browser = await type.launch({ headless: true });
  const label = `${type.name()} ${viewport.width}x${viewport.height} slow frames`;
  try {
    const context = await browser.newContext({ viewport, reducedMotion: 'no-preference' });
    await context.route(`${MEDIA}**`, route => route.fulfill({ status: 404, body: '' }));
    await context.addInitScript(() => {
      const frame = window.requestAnimationFrame.bind(window);
      window.requestAnimationFrame = callback => frame(time => {
        const until = performance.now() + 160;
        while (performance.now() < until);
        callback(time);
      });
    });
    const page = await context.newPage();
    page.setDefaultTimeout(30000);
    await page.goto(baseURL, { waitUntil: 'networkidle' });
    await page.locator('html[data-hydrated="true"][data-spine="moving"]').waitFor();
    const end = await page.evaluate(() => document.documentElement.scrollHeight - innerHeight);
    const painted = () => page.evaluate(() => new Promise(done => requestAnimationFrame(() => requestAnimationFrame(done))));
    await painted();
    for (const share of [0.06, 0.19, 0.31, 0.44, 0.56, 0.69, 0.81, 0.94, 0.5, 0.12]) {
      await scrollTo(page, Math.round(end * share));
      await painted();
      const at = await tip(page);
      assert(at.x >= 0 && at.x <= at.width && at.y >= 0 && at.y <= at.height,
        `${label}: the dot is in view at ${at.scroll}px: ${Math.round(at.x)},${Math.round(at.y)}`);
    }
    await context.close();
    console.log(`Journey ${label}: the dot stays in view`);
  } finally {
    await browser.close();
  }
}

// Under reduced motion the drawing is finished and still: the whole line,
// every pin, the notebook locked, the mark lit, and nothing moves on scroll.
async function checkStill(page, label) {
  await page.locator('html[data-spine="still"]').waitFor();
  const whole = () => page.evaluate(() => [...document.querySelectorAll('#spine .spine-line')].every(path =>
    parseFloat(path.getAttribute('stroke-dasharray')) - parseFloat(path.getAttribute('stroke-dashoffset')) >= -0.01));
  assert(await whole(), `${label}: the whole line is drawn`);
  assert.equal(await page.locator('#home [data-pop]:not([data-on])').count(), 0, `${label}: every drawing is complete`);
  assert(await page.locator('#start-mark[data-lit]').count(), `${label}: the mark is lit`);
  assert.equal(await page.locator('#vault-lock').evaluate(el => getComputedStyle(el).opacity), '1', `${label}: the notebook is locked`);
  // Tomorrow is finished at once: a flip shows its change on the next frame,
  // with nothing moving.
  await page.locator('#share-0-switch input').click();
  assert.deepEqual(await page.evaluate(() => new Promise(done => requestAnimationFrame(() => done(['was', 'will'].map(way =>
    Number(getComputedStyle(document.querySelector(`#tomorrow [data-${way}="0"]`)).opacity)))))), [0, 1],
    `${label}: the walk is there at once`);
  assert.equal(await page.evaluate(() => document.getAnimations().filter(animation => animation.effect?.target?.closest('#tomorrow')).length), 0,
    `${label}: and nothing in tomorrow moves`);
  await page.locator('#share-0-switch input').click();
  await tomorrowFollows(page);
  const before = await tip(page);
  await scrollTo(page, 2000);
  await page.waitForTimeout(300);
  const after = await tip(page);
  assert(Math.abs(after.drawn - before.drawn) < 0.01, `${label}: nothing draws on scroll`);
  assert.equal(await page.evaluate(() => document.getAnimations().filter(animation => animation.playState === 'running').length), 0,
    `${label}: nothing moves`);
  await scrollTo(page, 0);
}

// Reduced motion and the switches, in another engine.
async function checkStillIn(type, baseURL) {
  const browser = await type.launch({ headless: true });
  try {
    const page = await browser.newPage({ viewport: { width: 1440, height: 900 }, reducedMotion: 'reduce' });
    await page.route(`${MEDIA}**`, route => route.fulfill({ status: 404, body: '' }));
    await page.goto(baseURL, { waitUntil: 'networkidle' });
    await page.locator('html[data-hydrated="true"]').waitFor();
    await checkStill(page, type.name());
    await checkSwitches(page);
  } finally {
    await browser.close();
  }
}

// Draw and encode a short WebM and a WebP poster in the browser.
async function makeMedia(browser) {
  const page = await browser.newPage();
  const { webm, poster } = await page.evaluate(async () => {
    const canvas = Object.assign(document.createElement('canvas'), { width: 320, height: 180 });
    const pen = canvas.getContext('2d');
    const paint = t => {
      pen.fillStyle = '#fffdf6';
      pen.fillRect(0, 0, 320, 180);
      pen.fillStyle = '#e04f2c';
      pen.beginPath();
      pen.arc(40 + (t % 240), 90, 12, 0, Math.PI * 2);
      pen.fill();
    };
    paint(0);
    const poster = canvas.toDataURL('image/webp').split(',')[1];
    const recorder = new MediaRecorder(canvas.captureStream(30), { mimeType: 'video/webm' });
    const chunks = [];
    recorder.ondataavailable = event => chunks.push(event.data);
    const done = new Promise(resolve => { recorder.onstop = resolve; });
    recorder.start();
    let t = 0;
    const timer = setInterval(() => paint(t += 8), 33);
    await new Promise(resolve => setTimeout(resolve, 1500));
    clearInterval(timer);
    recorder.stop();
    await done;
    const bytes = new Uint8Array(await new Blob(chunks, { type: 'video/webm' }).arrayBuffer());
    let binary = '';
    for (const byte of bytes) binary += String.fromCharCode(byte);
    return { webm: btoa(binary), poster };
  });
  await page.close();
  return { webm: Buffer.from(webm, 'base64'), poster: Buffer.from(poster, 'base64') };
}

// Answer the film's URLs: the media, or nothing at all.
async function serveMedia(target, media, { fail = false } = {}) {
  await target.route(`${MEDIA}**`, route => {
    const url = route.request().url();
    if (!fail && url.endsWith('.webm')) {
      return route.fulfill({ status: 200, contentType: 'video/webm', body: media.webm });
    }
    if (!fail && url.endsWith('.webp')) {
      return route.fulfill({ status: 200, contentType: 'image/webp', body: media.poster });
    }
    return route.fulfill({ status: 404, body: '' });
  });
}

const film = page => page.locator('#film-video');
const filmState = page => film(page).evaluate(video => ({
  paused: video.paused, muted: video.muted, loop: video.loop, controls: video.controls,
  preload: video.preload, time: video.currentTime, role: video.getAttribute('role'),
}));

// With motion allowed, the film plays muted and looping while mostly in view,
// pauses when scrolled away, and "Play with sound" starts it over with sound.
async function checkFilmPlays(browser, baseURL, media) {
  const context = await browser.newContext({ viewport: { width: 1440, height: 1000 }, reducedMotion: 'no-preference' });
  await serveMedia(context, media);
  const page = await context.newPage();
  await page.goto(baseURL, { waitUntil: 'networkidle' });
  await page.locator('html[data-hydrated="true"]').waitFor();
  await page.waitForFunction(() => {
    const video = document.querySelector('#film-video');
    return !video.paused && video.muted && video.loop;
  });
  const playing = await filmState(page);
  assert.equal(playing.role, null, 'once it can play, the native controls name it');
  assert.equal(playing.preload, 'metadata');
  await page.waitForFunction(() => document.querySelector('#film-video').controls, null, { timeout: 5000 });
  await page.locator('#vault').scrollIntoViewIfNeeded();
  await page.waitForFunction(() => document.querySelector('#film-video').paused);
  await page.evaluate(() => window.scrollTo(0, 0));
  await page.waitForFunction(() => !document.querySelector('#film-video').paused);
  await page.waitForFunction(() => document.querySelector('#film-video').currentTime > 0.3);
  await page.locator('#film-play').click();
  await page.waitForFunction(() => document.querySelector('#film').dataset.film === 'sound');
  const sound = await filmState(page);
  assert(!sound.muted && !sound.loop && sound.time < 0.3, `restarted with sound: ${JSON.stringify(sound)}`);
  await page.waitForFunction(() => !document.querySelector('#film-video').paused);
  assert(!(await page.locator('#film-play').isVisible()), 'the sound button steps aside while it plays');
  await context.close();
}

// Under reduced motion, or Save-Data, the film never starts by itself.
async function checkFilmWaits(browser, baseURL, media, how) {
  const context = await browser.newContext({ viewport: { width: 1440, height: 1000 }, reducedMotion: how === 'reduce' ? 'reduce' : 'no-preference' });
  if (how === 'save-data') {
    await context.addInitScript(() => Object.defineProperty(Navigator.prototype, 'connection', {
      configurable: true, get: () => ({ saveData: true }),
    }));
  }
  await serveMedia(context, media);
  const page = await context.newPage();
  await page.goto(baseURL, { waitUntil: 'networkidle' });
  await page.locator('html[data-hydrated="true"]').waitFor();
  await page.waitForTimeout(1500);
  const state = await filmState(page);
  assert(state.paused && state.preload === 'none', `${how}: the film waits: ${JSON.stringify(state)}`);
  assert.equal(await page.locator('#film').getAttribute('data-film'), 'ready');
  assert(await page.locator('#film-poster').isVisible(), 'the poster stands in');
  await page.locator('#film-play').click();
  await page.waitForFunction(() => !document.querySelector('#film-video').paused);
  assert(!(await filmState(page)).muted, `${how}: an explicit press plays with sound`);
  await context.close();
}

// With no film and no poster, the frame keeps its size and its drawing.
async function checkFilmFails(browser, baseURL, media, frame) {
  const context = await browser.newContext({ viewport: { width: 1440, height: 1000 }, reducedMotion: 'no-preference' });
  await serveMedia(context, media, { fail: true });
  const page = await context.newPage();
  await page.goto(baseURL, { waitUntil: 'networkidle' });
  await page.locator('html[data-hydrated="true"]').waitFor();
  await page.waitForFunction(() => document.querySelector('#film').dataset.film === 'failed');
  assert(!(await film(page).isVisible()), 'the empty player is put away');
  assert(!(await page.locator('#film-play').isVisible()), 'nothing offers to play what failed');
  assert(!(await page.locator('#film-poster').isVisible()), 'no broken poster');
  assert(await page.locator('#film-standin svg').first().isVisible(), 'the drawn stand-in shows');
  assert(!(await filmState(page)).controls, 'no player chrome over a failed film');
  assert.deepEqual(await checkFilmBox(page), frame, 'the frame keeps its size when the film fails');
  await page.screenshot({ path: path.join(process.env.OUTPUT, 'film-failed.png') });
  await context.close();
}

(async () => {
  const baseURL = process.env.WHELMO_SITE_URL || process.env.QUANT_SITE_URL ||
    process.env.QUANT_LANDING_URL || 'http://127.0.0.1:4202';
  const output = path.resolve(__dirname, '../../test-results');
  process.env.OUTPUT = output;
  await fs.mkdir(output, { recursive: true });
  const browser = await chromium.launch({ timeout: 20000, headless: true, executablePath: process.env.PLAYWRIGHT_CHROMIUM_EXECUTABLE });
  try {
    console.log("Browser launched");
    const media = await makeMedia(browser);
    const context = await browser.newContext({ viewport: { width: 1440, height: 1000 }, colorScheme: 'light', reducedMotion: 'reduce' });
    await serveMedia(context, media);
    const page = await context.newPage();
    page.setDefaultTimeout(15000);
    console.log("Page created");
    const errors = [];
    page.on('pageerror', error => { errors.push(error.message); console.error('pageerror:', error.message); });
    page.on('console', message => { if (message.type() === 'error') { errors.push(message.text()); console.error('console:', message.text()); } });
    const response = await page.goto(baseURL, { waitUntil: 'networkidle' });
    assert.equal(response.status(), 200);
    console.log("HTTP 200");
    for (const endpoint of ['/healthz', '/readyz']) {
      assert.equal((await context.request.get(`${baseURL}${endpoint}`)).status(), 200);
    }
    // The published API is a typed JSON server function, not the page shell.
    const health = await context.request.get(`${baseURL}/api/health`);
    assert.equal(health.status(), 200);
    assert.match(health.headers()['content-type'], /^application\/json/);
    assert.deepEqual(await health.json(), { ready: true });
    // Registering the API must not turn every unknown path into a hit.
    assert.equal((await context.request.get(`${baseURL}/api/not-a-function`)).status(), 404);
    await page.locator('html[data-hydrated="true"]').waitFor({ timeout: 30000 });
    assert((await page.title()).includes('whelmo'));
    assert((await page.title()).includes('Make sense of your life'));
    assert((await page.locator('meta[name="description"]').getAttribute('content')).includes('whelmo'));
    assert((await page.locator('h1').textContent()).includes('Make sense of your life'));
    assert.equal(await page.locator('h1').count(), 1);
    await checkType(page);
    await checkNav(page);
    await checkHero(page);
    const frame = await checkFilmBox(page);
    assert(frame.bottom <= 1000, 'the film is in the first screen');
    await checkTheme(page, 'system', 'Colour theme: system. Press to use light mode.');
    const words = await visibleWords(page);
    assert(words <= WORD_BUDGET, `${words} visible words in <main>, budget ${WORD_BUDGET}`);
    console.log(`Visible words in <main>: ${words}`);
    await checkTargets(page);
    await checkContrast(page);
    // Reduced motion: nothing moves, and the page is complete.
    await page.waitForFunction(() => document.querySelector('#film').dataset.film === 'ready');
    assert((await filmState(page)).paused, 'reduced motion: the film waits');
    await checkStill(page, 'chromium');
    await checkSwitches(page);
    assert.equal(await page.locator('#home').evaluate(el => el.getAnimations({ subtree: true }).length), 0, 'reduced motion is static');
    await page.screenshot({ path: path.join(output, 'desktop-hero.png') });
    await page.locator('#theme-toggle').press('Enter');
    assert(await page.locator('#theme-toggle').evaluate(el => el.matches(':focus-visible')));
    await checkTheme(page, 'light', 'Colour theme: light. Press to use dark mode.');
    await page.waitForFunction(() => document.documentElement.dataset.theme === 'light');
    await page.locator('#theme-toggle').click();
    await page.waitForFunction(() => document.documentElement.dataset.theme === 'dark');
    await checkTheme(page, 'dark', 'Colour theme: dark. Press to follow your system.');
    await checkContrast(page);
    await page.evaluate(() => window.scrollTo(0, 0));
    await page.screenshot({ path: path.join(output, 'desktop-dark-hero.png') });
    await page.reload({ waitUntil: 'networkidle' });
    await page.locator('html[data-hydrated="true"]').waitFor();
    await page.waitForFunction(() => document.documentElement.dataset.theme === 'dark');
    await checkTheme(page, 'dark', 'Colour theme: dark. Press to follow your system.');

    // Every width, both themes: no sideways scrolling, and a full-page record.
    for (const theme of ['light', 'dark']) {
      if (theme === 'light') {
        await page.locator('#theme-toggle').click();
        await page.waitForFunction(() => !document.documentElement.dataset.theme);
        await page.emulateMedia({ colorScheme: 'light' });
      } else {
        await page.emulateMedia({ colorScheme: 'dark' });
      }
      for (const width of WIDTHS) {
        await page.setViewportSize({ width, height: width < 700 ? 844 : 1000 });
        await page.evaluate(() => window.scrollTo(0, 0));
        assert(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth + 1), `no horizontal overflow at ${width} (${theme})`);
        await checkFilmBox(page);
        await page.screenshot({ path: path.join(output, `home-${theme}-${width}.png`), fullPage: true });
      }
    }
    await page.emulateMedia({ colorScheme: 'light' });
    await page.setViewportSize({ width: 1440, height: 1000 });

    await page.locator('#nav-links').getByRole('link', { name: 'Privacy', exact: true }).click();
    await page.waitForURL('**/privacy');
    assert((await page.locator('h1').textContent()).includes('plain language'));
    await checkType(page);
    // The questions people ask live on /support, folded shut.
    await page.goto(baseURL + '/support', { waitUntil: 'networkidle' });
    await page.locator('html[data-hydrated="true"]').waitFor();
    await checkType(page);
    assert.equal(await page.locator('#faq [id$="-button"]').count(), 5);
    assert.equal(await page.locator('[id^="faq-"][id$="-answer"]').count(), 0);
    assert.equal(await page.locator('#faq-0-button').textContent(), 'Is whelmo open source?', 'each question is written once');
    await page.locator('#faq-0-button').click();
    await page.waitForFunction(() => document.querySelector('#faq-0-button')?.getAttribute('aria-expanded') === 'true');
    assert(await page.locator('#faq-0-answer').isVisible());
    assert((await page.locator('#faq-0-answer').textContent()).includes('Unlicense'));
    await page.locator('#faq-0-button').click();
    await page.waitForFunction(() => !document.querySelector('#faq-0-answer'));
    await page.screenshot({ path: path.join(output, 'support.png'), fullPage: true });
    const privacy = await context.request.get(`${baseURL}/privacy`);
    assert.equal(privacy.status(), 200);
    assert((await privacy.text()).includes('Where it lives'));
    const missing = await context.request.get(`${baseURL}/not-a-page`);
    assert.equal(missing.status(), 404);

    await page.setViewportSize({ width: 390, height: 844 });
    await page.goto(baseURL, { waitUntil: 'networkidle' });
    await page.locator('html[data-hydrated="true"]').waitFor();
    const phoneFrame = await checkFilmBox(page);
    assert(phoneFrame.bottom <= 844, `the film is on a phone's first screen: ${phoneFrame.bottom}`);
    await page.locator('#menu-toggle').click();
    await page.waitForFunction(() => document.querySelector('#menu-toggle')?.getAttribute('aria-expanded') === 'true');
    assert(await page.locator('#nav-menu').isVisible());
    await checkNav(page, true);
    await page.screenshot({ path: path.join(output, 'mobile-menu.png') });
    await page.locator('#menu-toggle').click();
    await page.waitForFunction(() => !document.querySelector('#nav-menu'));
    await checkHero(page);
    await checkTargets(page);
    await page.locator('#theme-toggle').click();
    await checkTheme(page, 'light', 'Colour theme: light. Press to use dark mode.');
    const paper = await page.locator('body').evaluate(el => getComputedStyle(el).backgroundColor);
    await page.locator('#theme-toggle').click();
    await page.waitForFunction(() => document.documentElement.dataset.theme === 'dark');
    assert.notEqual(await page.locator('body').evaluate(el => getComputedStyle(el).backgroundColor), paper);
    await page.locator('#theme-toggle').click();
    await checkTheme(page, 'system', 'Colour theme: system. Press to use light mode.');

    // The film, with motion allowed, held back, and failing.
    await checkFilmPlays(browser, baseURL, media);
    await checkFilmWaits(browser, baseURL, media, 'reduce');
    await checkFilmWaits(browser, baseURL, media, 'save-data');
    await checkFilmFails(browser, baseURL, media, frame);

    // Without script: the same page, the same box, and the inputs still work.
    const staticPage = await browser.newPage({ javaScriptEnabled: false, reducedMotion: 'reduce', viewport: { width: 1440, height: 1000 } });
    await serveMedia(staticPage, media);
    await staticPage.goto(baseURL);
    await checkTheme(staticPage, 'system', 'Colour theme: system. Press to use light mode.');
    await checkHero(staticPage);
    assert.deepEqual(await checkFilmBox(staticPage), frame, 'hydration does not move the film');
    assert.equal(await staticPage.locator('#film-play').getAttribute('href'), `${MEDIA}${CUT}.mp4`,
      'without script, Play with sound opens the film in the browser player');
    assert(await staticPage.locator('#film-poster').isVisible());
    // Every moment of the day is there, and the switches still pick the suggestion.
    for (const moment of [0, 1, 2, 3]) assert(await staticPage.locator(`#moment-${moment}-answer`).isVisible());
    assert.equal(await staticPage.locator('#spine').count(), 0, 'without script there is no drawn spine');
    await checkSwitches(staticPage, { live: false });
    await checkTomorrow(staticPage, 'without script');
    await staticPage.goto(baseURL + '/not-a-page');
    await checkType(staticPage);
    await staticPage.close();
    assert.deepEqual(errors, []);
    // The journey, in both engines.
    for (const type of [chromium, webkit]) {
      await checkJourney(type, baseURL, { width: 1440, height: 900 });
      await checkJourney(type, baseURL, { width: 390, height: 844 });
    }
    await checkJourney(chromium, baseURL, { width: 1440, height: 900 }, 'dark');
    await checkSlowFrames(webkit, baseURL, { width: 1440, height: 900 });
    await checkSlowFrames(webkit, baseURL, { width: 390, height: 844 });
    await checkStillIn(webkit, baseURL);
    console.log('PASS: hydration, themes/persistence, type, nav, word budget, targets, contrast, agent switches and suggestion, film autoplay/reduced motion/Save-Data/failure/no-script, FAQ on /support, routes, 404, menu, no overflow at every width; journey (draws, rewinds, dot in view, also with 160ms frames, flips reach the agent in view, resize, still under reduced motion; tomorrow follows the switches, before hydration too, is finished in view of them, and a flip redraws it) in Chromium and WebKit');
    console.log(`Screenshots: ${output}`);
    await context.close();
  } finally {
    await browser.close();
  }
})().catch(error => { console.error(error); process.exitCode = 1; });
