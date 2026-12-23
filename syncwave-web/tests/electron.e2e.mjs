import test from 'node:test';
import assert from 'node:assert/strict';
import http from 'node:http';
import path from 'node:path';
import { mkdir, writeFile } from 'node:fs/promises';
import { createHash } from 'node:crypto';
import { _electron as electron } from 'playwright';

const ids = ['identity', 'collaboration', 'realtime'];
const title = { identity: '身份服务', collaboration: '协作服务', realtime: '实时服务' };
const artifacts = path.resolve('test-results');
const fixtureUser = {
  id: '9223372036854775807', username: 'fixture_user', display_name: 'Fixture User',
  bio: '', avatar_url: null, created_at: '2026-12-16T00:00:00Z', updated_at: '2026-12-16T00:00:00Z',
};
const fixtureTokens = {
  access_token: 'fixture-access', refresh_token: 'fixture-refresh', token_type: 'Bearer',
  expires_in: 900, access_expires_at: '2026-12-16T00:15:00Z', refresh_expires_at: '2027-01-15T00:00:00Z',
};

test('real Electron desktop contract (HTTP fixture, NOT Rust/backend acceptance)', { timeout: 180000 }, async t => {
  await mkdir(artifacts, { recursive: true });
  const counts = { identity: 0, collaboration: 0, realtime: 0 };
  const modes = { identity: 'ok', collaboration: 'ok', realtime: 'ok' };
  const waiting = [];
  let noticeInFlight;
  const servers = [];
  const env = { ...process.env };
  delete env.ELECTRON_RUN_AS_NODE; delete env.SYNCWAVE_DEV_URL;
  for (const id of ids) {
    const server = http.createServer((req, res) => {
      if (req.url === '/v1/auth/login' && req.method === 'POST') {
        req.resume();
        res.setHeader('Content-Type', 'application/json');
        res.end(JSON.stringify({ ...fixtureTokens, user: fixtureUser }));
        return;
      }
      if (req.url === '/v1/users/me' && req.method === 'GET') {
        res.setHeader('Content-Type', 'application/json');
        if (req.headers.authorization !== 'Bearer fixture-access') {
          res.statusCode = 401;
          res.end(JSON.stringify({ error: { code: 'unauthorized', message: 'Authentication required', request_id: 'fixture' } }));
        } else res.end(JSON.stringify(fixtureUser));
        return;
      }
      if (req.url === '/v1/auth/logout' && req.method === 'POST') {
        res.statusCode = 204;
        res.end();
        return;
      }
      if (req.url?.startsWith('/v1/') || req.url?.startsWith('/ws')) {
        // S6 chat is not part of this S1 controlled fixture. Keep it on a
        // real error path so the shell can still expose S1 IPC/security/health.
        req.resume();
        res.statusCode = 503;
        res.setHeader('Content-Type', 'application/json');
        res.end(JSON.stringify({ error: { code: 'dependency_unavailable', message: 'fixture chat disabled', request_id: 'fixture' } }));
        return;
      }
      counts[id]++;
      assert.equal(req.url, '/health/ready');
      const respond = () => {
        const mode = modes[id];
        const checks = id === 'identity' ? { postgres: { status: 'ok', required: true }, redis: { status: mode === 'degraded' ? 'timeout' : 'ok', required: false } } : id === 'collaboration' ? { postgres: { status: 'ok', required: true }, nats: { status: mode === 'degraded' ? 'unavailable' : 'ok', required: false } } : { redis: { status: 'ok', required: true }, nats: { status: 'ok', required: true } };
        if (mode === 'unavailable') { const first = Object.keys(checks)[0]; checks[first].status = 'unavailable'; res.statusCode = 503; }
        if (mode === 'redirect') { res.writeHead(302, { Location: 'https://example.com' }); res.end(); return; }
        if (mode === 'oversize') { res.end('x'.repeat(18000)); return; }
        res.end(JSON.stringify({ service: id, status: mode, checks, request_id: 'fixture', dsn: 'secret-not-visible' }));
      };
      if (modes[id] === 'loading') { waiting.push({ id, respond, socket: req.socket }); noticeInFlight?.(id); }
      else respond();
    });
    await new Promise(resolve => server.listen(0, '127.0.0.1', resolve));
    servers.push(server);
    env[`SYNCWAVE_${id.toUpperCase()}_ENDPOINT`] = `http://127.0.0.1:${server.address().port}`;
  }
  t.after(async () => { for (const server of servers) await new Promise(resolve => { server.closeAllConnections(); server.close(resolve); }); });
  const executablePath = process.env.SYNCWAVE_TEST_EXECUTABLE ?? process.env.SYNCWAVE_ELECTRON_BINARY;
  const app = await electron.launch({ ...(executablePath ? { executablePath, args: [] } : { args: ['.'] }), cwd: process.cwd(), env, timeout: 30000 });
  t.after(async () => { await app.close(); });
  const page = await app.firstWindow();
  const consoleErrors = [];
  page.on('pageerror', error => consoleErrors.push(error.message));
  page.on('console', message => { if (message.type() === 'error') consoleErrors.push(message.text()); });
  await page.getByRole('heading', { name: '登录' }).waitFor();
  await page.getByLabel('用户名').fill('fixture_user');
  await page.getByLabel('密码').fill('fixture password');
  await page.getByRole('button', { name: '登录', exact: true }).click();
  await page.getByRole('heading', { name: '消息' }).waitFor();
  const metadata = await page.evaluate(() => window.syncwave.getAppInfo());
  assert.equal(metadata.version, '0.1.0'); assert.equal(metadata.electronVersion, '45.7.0');
  if (executablePath) assert.equal(metadata.packaged, true);
  assert.deepEqual(counts, { identity: 0, collaboration: 0, realtime: 0 });
  assert.equal(await page.evaluate(() => typeof window.require), 'undefined');
  assert.equal(await page.evaluate(() => typeof window.process), 'undefined');
  assert.deepEqual(await page.evaluate(() => Object.keys(window.syncwave).sort()), ['auth', 'chat', 'checkHealth', 'close', 'files', 'getAppInfo', 'minimize', 'toggleMaximize']);
  assert.deepEqual(await page.evaluate(() => Object.keys(window.syncwave.files).sort()), [
    'cancelOperation', 'cancelUpload', 'onUpload', 'pickUpload', 'readImage', 'readMetadata', 'readVideo', 'retryUpload', 'saveFile',
  ]);
  const emptyMetadata = await page.evaluate(() => window.syncwave.files.readMetadata({ items: [] }));
  assert.equal(emptyMetadata.ok, false);
  assert.equal(emptyMetadata.error.code, 'invalid_request');
  const bridgeAuth = await page.evaluate(async () => {
    const state = await window.syncwave.auth.me();
    return { state, keys: Object.keys(window.syncwave.auth).sort() };
  });
  assert.equal(bridgeAuth.state.authenticated, true);
  assert.equal(bridgeAuth.state.user.username, 'fixture_user');
  assert.equal(bridgeAuth.state.user.id, fixtureUser.id);
  assert.deepEqual(bridgeAuth.keys, ['login', 'logout', 'me', 'onExpired', 'register']);
  assert.equal(JSON.stringify(bridgeAuth.state).includes('access_token'), false);
  const legacyRoute = await page.evaluate(
    path => window.syncwave.chat.request({ method: 'GET', path }),
    `/v1/users/${['00000000', '0000', '4000', '8000', '000000000001'].join('-')}`,
  );
  assert.equal(legacyRoute.ok, false);
  assert.equal(legacyRoute.error.code, 'invalid_request');
  const options = await app.evaluate(({ BrowserWindow }) => { const w = BrowserWindow.getAllWindows()[0]; return { bounds: w.getBounds(), min: w.getMinimumSize(), prefs: w.webContents.getLastWebPreferences() }; });
  assert.equal(options.bounds.width, 1280); assert.equal(options.bounds.height, 800);
  assert.deepEqual(options.min, [960, 640]);
  for (const [key, value] of Object.entries({ nodeIntegration: false, contextIsolation: true, sandbox: true, webSecurity: true })) assert.equal(options.prefs[key], value);
  assert.equal(await page.locator('.title-drag').evaluate(el => getComputedStyle(el).getPropertyValue('-webkit-app-region')), 'drag');
  for (const invalid of ['files', 'http://127.0.0.1:17001', '', null, {}]) {
    const error = await page.evaluate(async value => { try { await window.syncwave.checkHealth(value); return ''; } catch (error) { return error.message; } }, invalid);
    assert.match(error, /Invalid service ID/);
  }
  assert.deepEqual(counts, { identity: 0, collaboration: 0, realtime: 0 });
  const settings = page.getByRole('button', { name: '设置', exact: true });
  await settings.click();
  await page.getByRole('dialog').waitFor();
  await page.waitForFunction(() => document.body.getAttribute('data-scroll-locked') !== null);
  // Capture every true initial idle state before any service check mutates a card.
  for (const [width, height] of [[960, 640], [1280, 800], [1440, 900]]) {
    await app.evaluate(({ BrowserWindow }, size) => BrowserWindow.getAllWindows()[0].setSize(...size), [width, height]);
    await page.waitForFunction(w => window.innerWidth === w, width);
    assert.ok(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth));
    await page.screenshot({ path: path.join(artifacts, `desktop-${width}-idle.png`) });
  }
  const contrastReports = [];
  for (const [width, height] of [[960, 640], [1280, 800], [1440, 900]]) {
    await app.evaluate(({ BrowserWindow }, size) => BrowserWindow.getAllWindows()[0].setSize(...size), [width, height]);
    await page.waitForFunction(w => window.innerWidth === w, width);
    assert.ok(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth));
    for (let round = 0; round < 3; round++) {
      for (const id of ids) {
        const card = page.locator(`[data-service="${id}"]`);
        modes[id] = 'loading';
        const before = counts[id];
        await page.getByRole('button', { name: `检查${title[id]}` }).click();
        await page.waitForFunction(id => document.querySelector(`[data-service="${id}"]`).dataset.state === 'loading', id);
        await page.waitForFunction(() => document.querySelector('button[aria-label="检查身份服务"]') !== null);
        assert.equal(await card.getByRole('button').isDisabled(), true);
        assert.equal(await card.getByRole('button').evaluate(el => getComputedStyle(el).opacity), '1');
        if (round === 0 && id === 'identity') contrastReports.push(await contrast(page, `loading-${width}`));
        // Busy is rejected rather than queued; no second HTTP operation.
        const busy = await page.evaluate(id => window.syncwave.checkHealth(id), id);
        assert.equal(busy.reason, 'busy');
        assert.equal(counts[id], before + 1);
        if (round === 0 && id === 'identity') await page.screenshot({ path: path.join(artifacts, `desktop-${width}-loading.png`) });
        modes[id] = 'ok';
        waiting.splice(waiting.findIndex(item => item.id === id), 1)[0].respond();
        await page.waitForFunction(id => document.querySelector(`[data-service="${id}"]`).dataset.state === 'ok', id);
        assert.equal(counts[id], before + 1);
        if (round === 0 && id === 'identity') await page.screenshot({ path: path.join(artifacts, `desktop-${width}-ok.png`) });
        if (id !== 'realtime') {
          modes[id] = 'degraded'; await card.getByRole('button').click();
          await page.waitForFunction(id => document.querySelector(`[data-service="${id}"]`).dataset.state === 'degraded', id);
          assert.match(await card.textContent(), /可降级/);
          if (round === 0 && id === 'identity') await page.screenshot({ path: path.join(artifacts, `desktop-${width}-degraded.png`) });
        }
        modes[id] = 'unavailable'; await card.getByRole('button').click();
        await page.waitForFunction(id => document.querySelector(`[data-service="${id}"]`).dataset.state === 'unavailable', id);
        assert.match(await card.textContent(), /HTTP 503/);
      }
    }
    await page.screenshot({ path: path.join(artifacts, `desktop-${width}-unavailable.png`) });
    await page.waitForTimeout(300);
    contrastReports.push(await contrast(page, width));
  }
  for (const mode of ['redirect', 'oversize']) {
    modes.identity = mode; const before = counts.identity;
    await page.getByRole('button', { name: '检查身份服务' }).click();
    await page.waitForFunction(() => document.querySelector('[data-service="identity"]').dataset.state === 'unavailable');
    assert.equal(counts.identity, before + 1);
    assert.equal((await page.evaluate(() => window.syncwave.checkHealth('identity'))).reason, mode === 'redirect' ? 'http_error' : 'invalid_response');
  }
  await new Promise(resolve => servers[2].close(resolve));
  await page.getByRole('button', { name: '检查实时服务' }).click();
  await page.getByText('无法连接服务，请确认后端已启动。').waitFor();
  assert.equal((await page.evaluate(() => window.syncwave.checkHealth('realtime'))).reason, 'network_error');
  assert.equal((await page.textContent('body')).includes('secret-not-visible'), false);
  await page.emulateMedia({ reducedMotion: 'reduce' });
  assert.equal(await page.getByRole('button', { name: '检查身份服务' }).evaluate(el => getComputedStyle(el).transitionDuration), '0s');
  await page.getByRole('dialog').getByRole('button', { name: '知道了' }).click();
  await page.getByRole('dialog').waitFor({ state: 'detached' });
  for (const [width, height] of [[960, 640], [1280, 800], [1440, 900]]) {
    await app.evaluate(({ BrowserWindow }, size) => BrowserWindow.getAllWindows()[0].setSize(...size), [width, height]);
    await page.waitForFunction(w => window.innerWidth === w, width);
  for (let round = 0; round < 3; round++) {
    await settings.focus(); await page.keyboard.press('Enter');
    await page.getByRole('dialog').waitFor();
    await page.waitForFunction(() => document.body.getAttribute('data-scroll-locked') !== null);
    const scrollStyle = await page.evaluate(() => Array.from(document.querySelectorAll('style')).find(style => style.textContent.includes('.with-scroll-bars-hidden'))?.textContent);
    assert.equal(createHash('sha256').update(scrollStyle ?? '').digest('base64'), 'nzTgYzXYDNe6BAHiiI7NNlfK8n/auuOAhh2t92YvuXo=');
    assert.equal(await page.evaluate(() => getComputedStyle(document.body).overflow), 'hidden');
    await page.getByText('版本 0.1.0', { exact: false }).waitFor();
    assert.equal(await page.locator('#endpoint-identity').inputValue(), env.SYNCWAVE_IDENTITY_ENDPOINT);
    assert.equal(await page.locator('#endpoint-identity').getAttribute('readonly'), '');
    await page.keyboard.press('Tab');
    assert.ok(await page.evaluate(() => document.querySelector('[role="dialog"]').contains(document.activeElement)));
    if (round === 0) {
      await page.screenshot({ path: path.join(artifacts, `desktop-settings-${width}.png`), animations: 'disabled' });
      const report = await contrast(page, `settings-${width}`);
      assert.equal(report.values.filter(value => value.kind === 'readonly-value').length, 4);
      assert.equal(report.values.filter(value => value.kind === 'placeholder-style').length, 4);
      contrastReports.push(report);
    }
    if (round === 1) await page.getByRole('button', { name: '知道了' }).click();
    else if (round === 2) await page.getByRole('button', { name: '关闭设置', exact: true }).click();
    else await page.keyboard.press('Escape');
    await page.getByRole('dialog').waitFor({ state: 'detached' });
    assert.equal(await page.evaluate(() => document.body.getAttribute('data-scroll-locked')), null);
    assert.equal(await settings.evaluate(el => document.activeElement === el), true);
  }
  }
  // Fail a controlled real-DOM opacity probe to prove the contrast checker sees ancestors.
  await page.evaluate(() => {
    const wrapper = document.createElement('div'); wrapper.id = 'contrast-opacity-probe';
    wrapper.style.opacity = '.25'; wrapper.style.backgroundColor = '#FFFFFF';
    wrapper.style.position = 'fixed'; wrapper.style.top = '80px'; wrapper.style.left = '400px'; wrapper.style.zIndex = '9999';
    const text = document.createElement('span'); text.style.color = '#53616D'; text.textContent = '祖先透明度反例';
    wrapper.append(text); document.body.append(wrapper);
  });
  await assert.rejects(() => contrast(page, 'ancestor-opacity-negative'), /contrast >=4.5:1/);
  await page.evaluate(() => document.getElementById('contrast-opacity-probe').remove());
  // Real second BrowserWindow with the same preload: sender identity must still fail.
  const senderResult = await app.evaluate(async ({ BrowserWindow }, preload) => {
    const other = new BrowserWindow({ show: false, webPreferences: { preload, sandbox: true, contextIsolation: true, nodeIntegration: false } });
    try { await other.loadURL('about:blank'); return await other.webContents.executeJavaScript("window.syncwave.getAppInfo().then(()=> 'unexpected').catch(e=>e.message)"); }
    finally { other.destroy(); }
  }, path.resolve('dist-electron/preload.cjs'));
  assert.match(senderResult, /Unauthorized desktop operation/);
  await page.evaluate(() => { window.open('https://example.com'); });
  assert.equal((await app.windows()).length, 1);
  const csp = await page.locator('meta[http-equiv="Content-Security-Policy"]').getAttribute('content');
  assert.ok(csp.includes("script-src 'self'")); assert.equal(/unsafe-(inline|eval)/.test(csp), false);
  await page.getByRole('button', { name: '最大化或还原' }).click();
  assert.equal(await app.evaluate(({ BrowserWindow }) => BrowserWindow.getAllWindows()[0].isMaximized()), true);
  await page.getByRole('button', { name: '最大化或还原' }).click();
  assert.equal(await app.evaluate(({ BrowserWindow }) => BrowserWindow.getAllWindows()[0].isMaximized()), false);
  await page.getByRole('button', { name: '最小化', exact: true }).click();
  assert.equal(await app.evaluate(({ BrowserWindow }) => BrowserWindow.getAllWindows()[0].isMinimized()), true);
  await app.evaluate(({ BrowserWindow }) => BrowserWindow.getAllWindows()[0].restore());
  const unexpectedErrors = consoleErrors.filter(message => !message.includes('Invalid service ID') && !message.includes('Unauthorized desktop operation'));
  assert.deepEqual(unexpectedErrors, []);
  await writeFile(path.join(artifacts, executablePath ? 'packaged-contract.json' : 'electron-contract.json'), JSON.stringify({ fixture: 'Controlled HTTP fixture ONLY; not actual Rust or PostgreSQL acceptance', metadata, options, counts, consoleErrors, contrastReports, sizes: [960, 1280, 1440] }, null, 2));
  await settings.click();
  await page.getByRole('dialog').waitFor();
  modes.identity = 'loading';
  const arrived = new Promise(resolve => { noticeInFlight = id => { if (id === 'identity') resolve(); }; });
  await page.getByRole('button', { name: '检查身份服务' }).click();
  await arrived;
  await page.waitForFunction(() => document.querySelector('[data-service="identity"]').dataset.state === 'loading');
  const pending = waiting.find(item => item.id === 'identity');
  assert.ok(pending, 'real HTTP request must be in flight before native close');
  await page.getByRole('dialog').getByRole('button', { name: '知道了' }).click();
  await page.getByRole('dialog').waitFor({ state: 'detached' });
  const socketClosed = new Promise(resolve => pending.socket.once('close', resolve));
  const closed = page.waitForEvent('close');
  await page.getByRole('button', { name: '关闭窗口' }).click();
  await Promise.all([closed, socketClosed]);
});

test('real Electron main window denies same-page navigation', { timeout: 60000 }, async t => {
  const env = { ...process.env };
  delete env.ELECTRON_RUN_AS_NODE;
  delete env.SYNCWAVE_DEV_URL;
  const executablePath = env.SYNCWAVE_TEST_EXECUTABLE ?? env.SYNCWAVE_ELECTRON_BINARY;
  const app = await electron.launch({ ...(executablePath ? { executablePath, args: [] } : { args: ['.'] }), cwd: process.cwd(), env, timeout: 30000 });
  t.after(async () => { await app.close().catch(() => {}); });
  const page = await app.firstWindow();
  await page.getByRole('heading', { name: '登录' }).waitFor();
  const originalURL = page.url();
  await page.evaluate(() => { location.href = 'https://example.com'; });
  await new Promise(resolve => setTimeout(resolve, 300));
  assert.equal(page.url(), originalURL);
  assert.equal(await page.getByRole('heading', { name: '登录' }).isVisible(), true);
});

async function contrast(page, label) {
  const result = await page.evaluate(() => {
    const values = [];
    const rgba = color => {
      if (color === 'transparent') return [0, 0, 0, 0];
      const parts = (color.match(/-?[\d.]+/g) ?? []).map(Number);
      if (color.startsWith('color(srgb')) return [...parts.slice(0, 3).map(v => v * 255), parts[3] ?? 1];
      if (color.startsWith('rgb')) return [...parts.slice(0, 3), parts[3] ?? 1];
      if (color.startsWith('oklch') || color.startsWith('oklab')) {
        const L = parts[0];
        const alpha = parts.length > 3 ? parts[3] : 1;
        let a, b;
        if (color.startsWith('oklch')) {
          const h = parts[2] * Math.PI / 180;
          a = parts[1] * Math.cos(h);
          b = parts[1] * Math.sin(h);
        } else {
          a = parts[1];
          b = parts[2];
        }
        const l_ = L + 0.3963377774 * a + 0.2158037573 * b;
        const m_ = L - 0.1055613458 * a - 0.0638541728 * b;
        const s_ = L - 0.0894841775 * a - 1.2914855480 * b;
        const l = l_ ** 3, m = m_ ** 3, s = s_ ** 3;
        const linear = [
          4.0767416621 * l - 3.3077115913 * m + 0.2309699292 * s,
          -1.2684380046 * l + 2.6097574011 * m - 0.3413193965 * s,
          -0.0041960863 * l - 0.7034186147 * m + 1.7076147010 * s,
        ];
        const compand = v => {
          const clamped = Math.min(1, Math.max(0, v));
          return (clamped <= 0.0031308 ? 12.92 * clamped : 1.055 * clamped ** (1 / 2.4) - 0.055) * 255;
        };
        return [...linear.map(compand), alpha];
      }
      throw new Error(`Unsupported computed color: ${color}`);
    };
    const over = (front, back) => {
      const a = front[3] + back[3] * (1 - front[3]);
      return [...front.slice(0, 3).map((v, i) => a ? (v * front[3] + back[i] * back[3] * (1 - front[3])) / a : 0), a];
    };
    const lum = color => color.slice(0, 3).map(v => { v /= 255; return v <= .04045 ? v / 12.92 : ((v + .055) / 1.055) ** 2.4; }).reduce((sum, v, i) => sum + v * [.2126, .7152, .0722][i], 0);
    const sample = (el, kind, text, pseudo) => {
      const glyph = getComputedStyle(el, pseudo), color = rgba(glyph.color);
      if (pseudo) color[3] *= Number(glyph.opacity);
      let fg = color, bg = [0, 0, 0, 0], opacity = 1;
      // Composite each element group over its parent, including ancestor opacity.
      for (let target = el; target; target = target.parentElement) {
        const style = getComputedStyle(target), background = rgba(style.backgroundColor), alpha = Number(style.opacity);
        fg = over(fg, background); bg = over(bg, background);
        fg[3] *= alpha; bg[3] *= alpha; opacity *= alpha;
      }
      fg = over(fg, [255, 255, 255, 1]); bg = over(bg, [255, 255, 255, 1]);
      const a = lum(fg), b = lum(bg), ratio = (Math.max(a, b) + .05) / (Math.min(a, b) + .05);
      values.push({ text: text.slice(0, 70), kind, fg, bg, opacity, ratio });
    };
    for (const el of document.querySelectorAll('body *')) {
      if (!el.getClientRects().length || el.closest('[aria-hidden="true"], [inert]') || el.classList.contains('sr-only')) continue;
      const style = getComputedStyle(el);
      if (style.visibility === 'hidden' || style.display === 'none') continue;
      if (Array.from(el.childNodes).some(node => node.nodeType === Node.TEXT_NODE && node.textContent.trim())) sample(el, 'text', el.textContent.trim());
      if (el instanceof HTMLInputElement) {
        if (el.value) sample(el, el.readOnly ? 'readonly-value' : 'input-value', el.value);
        if (el.placeholder) sample(el, 'placeholder-style', el.placeholder, '::placeholder');
      }
    }
    return values;
  });
  const failures = result.filter(item => item.ratio < 4.5);
  assert.deepEqual(failures, [], `${label}: contrast >=4.5:1`);
  return { label, minimum: Math.min(...result.map(item => item.ratio)), samples: result.length, values: result };
}
