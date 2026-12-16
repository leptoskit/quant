// Exercise the built, hydrated app against an already running local server.
// Run: WHELMO_SITE_URL=http://127.0.0.1:4202 npm run test:browser
// (QUANT_SITE_URL and QUANT_LANDING_URL remain accepted for existing CI.)
const assert = require('node:assert/strict');
const fs = require('node:fs/promises');
const path = require('node:path');
const { chromium } = require('playwright');

async function checkType(page) {
  await page.evaluate(() => document.fonts.ready);
  assert(await page.evaluate(() => [...document.fonts].some(face =>
    face.family.includes('Skribble Sketch') && face.status === 'loaded'
  )), 'the sketch font loaded');
  const headings = page.locator('h1, h2, h3, :is(h1, h2, h3) span');
  assert(await headings.evaluateAll(nodes => nodes.every(node =>
    !node.textContent.trim() || getComputedStyle(node).fontFamily.includes('Skribble Sketch')
  )), 'headings use the notebook hand');
  assert(await page.locator('p, p span').evaluateAll(nodes =>
    nodes.every(node => getComputedStyle(node).fontFamily.includes('sans-serif'))
  ), 'body copy stays in sans');
}

async function checkNav(page, menu = false) {
  const links = page.locator(menu ? '#nav-menu a' : '#nav-links a');
  assert.equal(await links.count(), menu ? 4 : 3);
  const offsets = await links.evaluateAll(links => links.map(link => {
    const center = rect => rect.top + rect.height / 2;
    const text = document.createRange();
    text.selectNodeContents(link.querySelector('span'));
    const target = link.closest('#nav-bar')?.querySelector('#theme-toggle') ?? link;
    return center(text.getBoundingClientRect()) - center(target.getBoundingClientRect());
  }));
  assert(offsets.every(offset => Math.abs(offset) <= 2), `link text offsets: ${offsets}`);
}

async function checkTheme(page, mode, name) {
  const button = page.getByRole('button', { name, exact: true });
  assert.equal(await button.textContent(), '');
  assert.equal(await button.locator('svg:visible').count(), 1);
  assert(await button.locator(`#theme-${mode}`).isVisible());
}

async function checkLayout(page, vertical) {
  const { line, marker, title } = await page.evaluate(() => {
    const rect = selector => document.querySelector(selector).getBoundingClientRect().toJSON();
    return { line: rect('#hero-line-2'), marker: rect('#hero-title svg path'), title: rect('#hero-title') };
  });
  assert(line.left >= marker.left && line.right <= marker.right && marker.bottom >= line.bottom - 2, 'highlight spans the phrase');
  assert(marker.right <= title.right + 2 && title.height < marker.height * 2.2, 'two-line hero fits');
  assert(await page.evaluate(() => document.querySelector('#nav-tools').getBoundingClientRect().right <= innerWidth),
    'navigation fits the viewport');
  const steps = page.locator('#steps');
  assert.deepEqual(await steps.getByRole('heading').allTextContents(), ['Capture', 'Vault', 'Agents']);
  const circles = await steps.locator('[id$="-mark"]').evaluateAll(nodes =>
    nodes.map(node => node.getBoundingClientRect().toJSON())
  );
  const arrows = await steps.locator('[id^="step-arrow-"] svg:visible').evaluateAll(nodes =>
    nodes.map(node => node.querySelector('path').getBoundingClientRect().toJSON())
  );
  assert.equal(arrows.length, 2);
  const [start, end, cross, size] = vertical ? ['top', 'bottom', 'left', 'width'] : ['left', 'right', 'top', 'height'];
  const center = rect => rect[cross] + rect[size] / 2;
  arrows.forEach((arrow, index) => {
    const before = circles[index], after = circles[index + 1];
    for (const gap of [arrow[start] - before[end], after[start] - arrow[end]]) {
      assert(gap >= 0 && gap <= 24, `arrow ${index + 1} leaves ${gap}px beside a circle`);
    }
    assert(Math.abs(center(arrow) - center(before)) < 6 && Math.abs(center(arrow) - center(after)) < 6,
      'arrow follows the axis of both circles');
  });
  assert.equal(await steps.evaluate(el => el.getAnimations({ subtree: true }).length), 0, 'reduced motion is static');
}

async function checkMotion(page) {
  await page.emulateMedia({ reducedMotion: 'no-preference' });
  const progress = await page.locator('#steps').evaluate(async steps => {
    const at = async fraction => {
      const rect = steps.getBoundingClientRect();
      window.scrollBy({ top: rect.top - innerHeight + fraction * rect.height, behavior: 'instant' });
      await new Promise(resolve => requestAnimationFrame(() => requestAnimationFrame(resolve)));
      return steps.getAnimations({ subtree: true })
        .filter(animation => animation.animationName === 'ink-in')
        .map(animation => animation.effect.getComputedTiming().progress);
    };
    return [await at(0.25), await at(1)];
  });
  const [first, second] = progress[0];
  assert(first > 0 && first < 1 && second === 0, `arrows draw in sequence: ${progress}`);
  assert.deepEqual(progress[1], [1, 1]);
  await page.emulateMedia({ reducedMotion: 'reduce' });
}

(async () => {
  const baseURL = process.env.WHELMO_SITE_URL || process.env.QUANT_SITE_URL ||
    process.env.QUANT_LANDING_URL || 'http://127.0.0.1:4202';
  const output = path.resolve(__dirname, '../../test-results');
  await fs.mkdir(output, { recursive: true });
  const browser = await chromium.launch({ timeout: 20000, headless: true, executablePath: process.env.PLAYWRIGHT_CHROMIUM_EXECUTABLE });
  try {
    console.log("Browser launched");
    const context = await browser.newContext({ viewport: { width: 1440, height: 1000 }, colorScheme: 'light', reducedMotion: 'reduce' });
    const page = await context.newPage();
    page.setDefaultTimeout(15000);
    const checkFrames = () => page.waitForFunction(() =>
      getComputedStyle(document.querySelector('#grant > div')).position === 'relative' &&
      getComputedStyle(document.querySelector('#grant svg')).position === 'absolute'
    );
    // Capture the entire sequence even when it is taller than a phone screen.
    const captureSteps = async name => {
      const clip = await page.locator('#how-it-works').evaluate(section => {
        const rect = section.getBoundingClientRect();
        return { x: rect.x, y: rect.y + scrollY, width: rect.width, height: rect.height + 24 };
      });
      await page.screenshot({ path: path.join(output, name), fullPage: true, clip });
    };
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
    await checkFrames();
    assert((await page.title()).includes('whelmo'));
    assert((await page.title()).includes('Make sense of your life'));
    assert((await page.locator('meta[name="description"]').getAttribute('content')).includes('whelmo'));
    assert((await page.locator('h1').textContent()).includes('Make sense of your life'));
    assert.equal(await page.locator('h1').count(), 1);
    await checkType(page);
    await checkNav(page);
    await checkLayout(page, false);
    await checkTheme(page, 'system', 'Colour theme: system. Press to use light mode.');
    await page.screenshot({ path: path.join(output, 'desktop-hero.png') });
    await page.screenshot({ path: path.join(output, 'desktop-light.png'), fullPage: true });
    await captureSteps('desktop-light-steps.png');
    await checkMotion(page);
    await page.locator('#theme-toggle').press('Enter');
    assert(await page.locator('#theme-toggle').evaluate(el => el.matches(':focus-visible')));
    await checkTheme(page, 'light', 'Colour theme: light. Press to use dark mode.');
    await page.waitForFunction(() => document.documentElement.dataset.theme === 'light');
    await checkFrames();
    await page.locator('#theme-toggle').click();
    await page.waitForFunction(() => document.documentElement.dataset.theme === 'dark');
    await checkFrames();
    await checkTheme(page, 'dark', 'Colour theme: dark. Press to follow your system.');
    await captureSteps('desktop-dark-steps.png');
    await page.evaluate(() => window.scrollTo(0, 0));
    await page.screenshot({ path: path.join(output, 'desktop-dark-hero.png') });
    await page.screenshot({ path: path.join(output, 'desktop-dark.png'), fullPage: true });
    await page.reload({ waitUntil: 'networkidle' });
    await page.locator('html[data-hydrated="true"]').waitFor();
    await page.waitForFunction(() => document.documentElement.dataset.theme === 'dark');
    await checkFrames();
    await checkTheme(page, 'dark', 'Colour theme: dark. Press to follow your system.');
    await page.locator('#faq-0-button').click();
    await page.waitForFunction(() => document.querySelector('#faq-0-button')?.getAttribute('aria-expanded') === 'true');
    assert(await page.locator('#faq-0-answer').isVisible());
    await page.locator('#faq-0-button').click();
    await page.waitForFunction(() => !document.querySelector('#faq-0-answer'));
    const input = page.getByRole('textbox', { name: 'Your correction to the held claim' });
    await input.pressSequentially('Tea only on trains', { delay: 30 });
    assert.equal(await input.inputValue(), 'Tea only on trains');
    await checkFrames();
    for (let i = 0; i < 'Tea only on trains'.length; i++) await input.press('ArrowLeft');
    await input.pressSequentially('Hot ', { delay: 30 });
    assert.equal(await input.inputValue(), 'Hot Tea only on trains');
    await input.press('Delete');
    await input.pressSequentially('t');
    assert.equal(await input.inputValue(), 'Hot tea only on trains');
    // Typing keeps the field's own node and caret, so a caret restore queued
    // by one key must never replay over the visitor's next selection. Holding
    // zero-delay timers puts that restore after the select-all, the order a
    // busy main thread can produce on its own.
    await page.evaluate(() => {
      window.__heldTimers = [];
      window.__setTimeout = window.setTimeout;
      window.setTimeout = (callback, delay, ...args) => {
        if (delay === 0 && typeof callback === 'function') {
          window.__heldTimers.push(() => callback(...args));
          return 0;
        }
        return window.__setTimeout(callback, delay, ...args);
      };
    });
    for (let i = 0; i < 3; i++) await input.press('ArrowLeft');
    await input.press('X');
    assert.equal(await input.inputValue(), 'HoXt tea only on trains');
    const selection = () => page.evaluate(() => {
      const field = document.querySelector('#claim-field input');
      return [field.selectionStart, field.selectionEnd];
    });
    await input.press('ControlOrMeta+A');
    assert.deepEqual(await selection(), [0, 23]);
    const afterRestore = await page.evaluate(() => {
      const held = window.__heldTimers.splice(0);
      window.setTimeout = window.__setTimeout;
      for (const callback of held) callback();
      const field = document.querySelector('#claim-field input');
      return [field.selectionStart, field.selectionEnd];
    });
    assert.deepEqual(afterRestore, [0, 23], 'a queued caret restore must not override the select-all');
    await input.press('Z');
    assert.equal(await input.inputValue(), 'Z', 'typing replaces the selection the visitor made');
    await input.press('ControlOrMeta+A');
    await input.pressSequentially('Tea only on trains', { delay: 30 });
    assert.equal(await input.inputValue(), 'Tea only on trains');
    await page.getByRole('button', { name: 'Correct this', exact: true }).click();
    await page.waitForFunction(() => document.querySelector('#claim-fixed-text')?.textContent.includes('Tea only on trains'));
    await page.locator('#nav-links').getByRole('link', { name: 'Privacy', exact: true }).click();
    await page.waitForURL('**/privacy');
    assert((await page.locator('h1').textContent()).includes('plain language'));
    await checkType(page);
    await page.goto(baseURL + '/support');
    await checkType(page);
    const privacy = await context.request.get(`${baseURL}/privacy`);
    assert.equal(privacy.status(), 200);
    assert((await privacy.text()).includes('Where it lives'));
    const missing = await context.request.get(`${baseURL}/not-a-page`);
    assert.equal(missing.status(), 404);
    await page.setViewportSize({ width: 390, height: 844 });
    await page.goto(baseURL, { waitUntil: 'networkidle' });
    await page.locator('html[data-hydrated="true"]').waitFor();
    await page.locator('#menu-toggle').click();
    await page.waitForFunction(() => document.querySelector('#menu-toggle')?.getAttribute('aria-expanded') === 'true');
    assert(await page.locator('#nav-menu').isVisible());
    await checkNav(page, true);
    await page.screenshot({ path: path.join(output, 'mobile-menu.png') });
    await page.locator('#menu-toggle').click();
    await page.waitForFunction(() => !document.querySelector('#nav-menu'));
    assert(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth + 1), 'no mobile horizontal overflow');
    await page.screenshot({ path: path.join(output, 'mobile-dark-hero.png') });
    await checkLayout(page, true);
    await captureSteps('mobile-dark-steps.png');
    await page.locator('#permissions').screenshot({ path: path.join(output, 'mobile-dark-agents.png') });
    await page.screenshot({ path: path.join(output, 'mobile.png'), fullPage: true });
    await page.locator('#theme-toggle').click();
    await checkTheme(page, 'system', 'Colour theme: system. Press to use light mode.');
    const paper = await page.locator('body').evaluate(el => getComputedStyle(el).backgroundColor);
    await page.emulateMedia({ colorScheme: 'dark' });
    assert.notEqual(await page.locator('body').evaluate(el => getComputedStyle(el).backgroundColor), paper);
    await page.locator('#theme-toggle').click();
    await page.waitForFunction(() => document.documentElement.dataset.theme === 'light');
    await page.evaluate(() => window.scrollTo(0, 0));
    await page.screenshot({ path: path.join(output, 'mobile-light-hero.png') });
    await captureSteps('mobile-light-steps.png');
    await page.setViewportSize({ width: 320, height: 700 });
    for (const theme of ['light', 'dark']) {
      await page.evaluate(() => window.scrollTo(0, 0));
      await checkLayout(page, true);
      await page.screenshot({ path: path.join(output, `narrow-${theme}-hero.png`) });
      await captureSteps(`narrow-${theme}-steps.png`);
      if (theme === 'light') await page.locator('#theme-toggle').click();
    }
    const staticPage = await browser.newPage({ javaScriptEnabled: false, reducedMotion: 'reduce' });
    await staticPage.goto(baseURL);
    await checkTheme(staticPage, 'system', 'Colour theme: system. Press to use light mode.');
    await checkLayout(staticPage, false);
    await staticPage.goto(baseURL + '/not-a-page');
    await checkType(staticPage);
    await staticPage.close();
    assert.deepEqual(errors, []);
    console.log('PASS: hydration, themes/persistence, type, nav alignment, step layout and motion, FAQ, correction demo, routes, 404, menu, mobile layout');
    console.log(`Screenshots: ${output}`);
    await context.close();
  } finally {
    await browser.close();
  }
})().catch(error => { console.error(error); process.exitCode = 1; });
