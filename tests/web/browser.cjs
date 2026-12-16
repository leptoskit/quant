// The Rust browser test starts a real daemon and gateway with a disposable vault.
const assert = require('node:assert/strict');
const fs = require('node:fs/promises');
const path = require('node:path');
const { setTimeout: delay } = require('node:timers/promises');
const { chromium, webkit } = require('playwright');

const {
  QUANT_WEB_URL: owner,
  QUANT_LANDING_URL: landing,
  QUANT_TEST_PASSPHRASE: passphrase,
  QUANT_TEST_VAULT_ID: vaultId,
  QUANT_TEST_CAPTURED: records,
  QUANT_WEB_BROWSER: engine = 'chromium',
  PLAYWRIGHT_CHROMIUM_EXECUTABLE: executablePath,
} = process.env;

const api = '/api/owner';
const marker = { 'X-Quant-Web': '1' };
const output = path.resolve(__dirname, '../../test-results', engine === 'webkit' ? 'webkit' : '');

async function signIn(page, password = passphrase) {
  const field = page.getByLabel('Vault passphrase');
  await field.fill(password);
  const pending = page.waitForResponse(response => response.url() === `${owner}${api}/login`);
  await field.press('Enter');
  return pending;
}

async function visible(page, text) {
  await page.getByText(text, { exact: true }).waitFor();
}

async function notice(page, text) {
  await page.getByRole('status').filter({ hasText: text }).waitFor();
  assert.equal((await page.getByLabel('Vault passphrase').inputValue()).length, 0);
}

async function checkSessionRequest(request, authenticated) {
  const headers = await request.allHeaders();
  assert.equal(headers['x-quant-web'], '1');
  assert.equal('cookie' in headers, false, 'API requests omit cookies');
  assert.equal(Boolean(headers.authorization?.startsWith('Bearer ')), authenticated);
  if (request.method() === 'POST') {
    assert.equal(headers.origin, owner);
  }
}

async function checkIsolation(context) {
  for (const route of ['/privacy', '/api/health', '/v1/owner/status',
    '/pkg/landing_app.js', '/assets/app.css', '/assets/lockup.svg',
    '/quant.db', '/manifest.json', '/quant.sock', '/media/sample', '/pkg/%2e%2e%2fquant.db']) {
    const response = await context.request.get(owner + route, { headers: marker });
    assert.equal(response.status(), 404, route);
  }

  const publicPage = await context.newPage();
  const response = await publicPage.goto(landing);
  assert.equal(response.status(), 200);
  await publicPage.locator('html[data-hydrated="true"]').waitFor();
  assert.equal(await publicPage.getByLabel('Vault passphrase').count(), 0);
  assert.deepEqual(await (await context.request.get(landing + '/api/health')).json(), { ready: true });
  for (const route of ['/owner.js', '/pkg/quant_app.js', api + '/status']) {
    assert.equal((await context.request.get(landing + route, { headers: marker })).status(), 404, route);
  }

  const crossOrigin = await publicPage.evaluate(async url => {
    try {
      await fetch(url, { headers: { 'X-Quant-Web': '1' }, credentials: 'omit' });
      return true;
    } catch {
      return false;
    }
  }, owner + api + '/status');
  assert.equal(crossOrigin, false, 'landing cannot read across the gateway boundary');
  await publicPage.close();
}

async function capture(page, name, timeout) {
  if (engine === 'chromium') {
    await page.screenshot({ path: path.join(output, `${name}.png`), timeout });
    return;
  }

  // Playwright's WebKit screenshot inserts an inline stylesheet, which trips the CSP check.
  const frame = Promise.withResolvers();
  await page.screencast.start({ size: page.viewportSize(), onFrame: ({ data }) => frame.resolve(data) });
  try {
    const image = await Promise.race([frame.promise, delay(timeout ?? 3000, undefined, { ref: false })]);
    assert(image, 'WebKit screencast produced no frame');
    await fs.writeFile(path.join(output, `${name}.jpeg`), image);
  } finally {
    await page.screencast.stop();
  }
}

async function run() {
  assert(owner && landing && passphrase && vaultId && records, 'run through the Rust browser test');
  assert(engine === 'chromium' || engine === 'webkit', 'QUANT_WEB_BROWSER must be chromium or webkit');
  await fs.mkdir(output, { recursive: true });
  const browserType = engine === 'webkit' ? webkit : chromium;
  const browser = await browserType.launch({
    executablePath: engine === 'chromium' ? executablePath : undefined,
    timeout: 20000,
  });
  let page;
  try {
    const context = await browser.newContext({ viewport: { width: 1440, height: 900 } });
    context.setDefaultTimeout(15000);
    await checkIsolation(context);

    page = await context.newPage();
    const faults = [];
    const offOrigin = [];
    page.on('pageerror', () => faults.push('uncaught browser error'));
    page.on('request', request => {
      if (new URL(request.url()).origin !== owner) offOrigin.push('off-origin request');
    });
    await page.addInitScript(() => {
      window.quantPolicyViolations = 0;
      window.addEventListener('securitypolicyviolation', () => window.quantPolicyViolations++);
    });

    await page.setViewportSize({ width: 390, height: 844 });
    const navigation = await page.goto(owner);
    assert.equal(navigation.status(), 200);
    const headers = navigation.headers();
    assert.equal(headers['cache-control'], 'no-store');
    assert.equal(headers['cross-origin-resource-policy'], 'same-origin');
    assert.equal(headers['referrer-policy'], 'same-origin');
    assert.equal(headers['x-content-type-options'], 'nosniff');
    const policy = headers['content-security-policy'];
    assert.match(policy, /script-src 'self' 'wasm-unsafe-eval'/);
    assert.doesNotMatch(policy, /'unsafe-inline'|'unsafe-eval'|https?:/);
    await page.getByLabel('Vault passphrase').waitFor();
    assert(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth));
    await capture(page, 'owner-sign-in-mobile');
    await page.setViewportSize({ width: 1440, height: 900 });
    assert(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth));
    await capture(page, 'owner-sign-in');
    assert.equal((await context.request.get(owner + api + '/status', { headers: marker })).status(), 401);

    await context.addCookies([{ name: 'routing_fixture', value: 'test', url: owner }]);
    const refused = await signIn(page, 'wrong passphrase');
    assert.equal(refused.status(), 401);
    await checkSessionRequest(refused.request(), false);
    await notice(page, 'The vault passphrase was refused.');
    const throttled = await signIn(page);
    assert.equal(throttled.status(), 429);
    await notice(page, 'whelmo is limiting attempts.');

    // Retry within a bounded window while the daemon's real unlock backoff expires.
    const deadline = Date.now() + 8000;
    let signedIn;
    const statusCheck = page.waitForResponse(response =>
      response.url() === owner + api + '/status' && response.status() === 200);
    do {
      await new Promise(resolve => setTimeout(resolve, 350));
      signedIn = await signIn(page);
    } while (signedIn.status() === 429 && Date.now() < deadline);
    assert.equal(signedIn.status(), 200);
    assert.equal('set-cookie' in signedIn.headers(), false);
    const status = await statusCheck;
    await checkSessionRequest(status.request(), true);
    assert.equal(status.headers()['cache-control'], 'no-store');
    assert.equal((await status.json()).status.vault_id, vaultId);
    await page.getByRole('heading', { name: 'Vault status' }).waitFor();
    await visible(page, vaultId);
    await visible(page, `Running · ${records} records`);
    await capture(page, 'owner-status');
    assert.deepEqual((await context.cookies()).map(cookie => cookie.name), ['routing_fixture']);
    await context.clearCookies();
    assert.equal((await context.cookies()).length, 0);
    assert(await page.evaluate(async () => localStorage.length === 0 &&
      sessionStorage.length === 0 && (await indexedDB.databases()).length === 0 &&
      (await caches.keys()).length === 0));

    await context.setOffline(true);
    await page.getByRole('button', { name: 'Refresh status' }).click();
    await visible(page, 'The local gateway is unreachable. Check your connection and try again.');
    assert.equal(await page.getByText(vaultId, { exact: true }).count(), 0);
    await context.setOffline(false);
    await page.getByRole('button', { name: 'Refresh status' }).click();
    await visible(page, vaultId);

    // A new sign-in invalidates the previous browser session at the real gateway.
    const other = await context.newPage();
    await other.goto(owner);
    assert.equal((await signIn(other)).status(), 200);
    await visible(other, vaultId);
    await page.getByRole('button', { name: 'Refresh status' }).click();
    await notice(page, 'Your session ended.');
    await other.close();

    await page.clock.install();
    assert.equal((await signIn(page)).status(), 200);
    await visible(page, vaultId);
    await page.clock.fastForward(16 * 60 * 1000);
    await notice(page, 'Your session ended.');
    await page.clock.setSystemTime(new Date());

    assert.equal((await signIn(page)).status(), 200);
    await visible(page, vaultId);
    const logoutCheck = page.waitForResponse(response => response.url() === owner + api + '/logout');
    await page.getByRole('button', { name: 'Sign out' }).click();
    const logout = await logoutCheck;
    assert.equal(logout.status(), 204);
    assert.equal('set-cookie' in logout.headers(), false);
    await checkSessionRequest(logout.request(), true);
    await notice(page, 'Signed out.');
    const authorization = (await logout.request().allHeaders()).authorization;
    const revoked = await context.request.get(owner + api + '/status', {
      headers: { ...marker, authorization },
    });
    assert.equal(revoked.status(), 401);

    assert.equal((await signIn(page)).status(), 200);
    await visible(page, vaultId);
    assert.equal(await page.evaluate(() => window.quantPolicyViolations), 0);
    await page.reload();
    await page.getByLabel('Vault passphrase').waitFor();
    assert.equal(await page.getByText(vaultId, { exact: true }).count(), 0);
    assert.equal((await context.cookies()).length, 0);
    assert.equal(new URL(page.url()).search, '');
    assert.equal(new URL(page.url()).hash, '');
    assert.equal(await page.evaluate(() => window.quantPolicyViolations), 0);
    assert.deepEqual(faults, []);
    assert.deepEqual(offOrigin, []);
    console.log(`PASS (${engine} ${browser.version()}): real browser sign-in, throttling and recovery, daemon status, offline recovery, expiration, revocation, reload, and landing isolation`);
  } catch (error) {
    if (page) await capture(page, 'owner-browser-failure', 3000).catch(() => {});
    throw error;
  } finally {
    await browser.close();
  }
}

run().catch(error => {
  console.error(error);
  process.exitCode = 1;
});
