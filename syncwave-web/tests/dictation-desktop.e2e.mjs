import assert from 'node:assert/strict';
import { randomUUID } from 'node:crypto';
import { mkdtemp, rm } from 'node:fs/promises';
import os from 'node:os';
import path from 'node:path';
import { test } from 'node:test';
import { fileURLToPath } from 'node:url';
import { _electron as electron } from 'playwright';

test('packaged Electron captures WAV audio in its isolated renderer and obtains one live Qwen result', { timeout: 90_000 }, async t => {
  const identity = process.env.SYNCWAVE_TEST_IDENTITY_URL;
  const dictation = process.env.SYNCWAVE_TEST_DICTATION_URL;
  const fixture = process.env.SYNCWAVE_TEST_DICTATION_WAV;
  const executablePath = process.env.SYNCWAVE_TEST_EXECUTABLE;
  assert.ok(identity && dictation && fixture && executablePath, 'A real stack, PCM WAV replay and the Windows bundle are required');
  const credentials = { username: `ds_${randomUUID().slice(0, 8)}`, password: randomUUID() };
  const registered = await fetch(`${identity}/v1/auth/register`, {
    method: 'POST', headers: { 'Content-Type': 'application/json' }, body: JSON.stringify(credentials),
  });
  assert.equal(registered.status, 201);
  const profile = await mkdtemp(path.join(os.tmpdir(), 'syncwave-dictation-e2e-'));
  assert.equal(path.dirname(path.resolve(profile)), path.resolve(os.tmpdir()));
  assert.match(path.basename(profile), /^syncwave-dictation-e2e-/);
  let app;
  t.after(async () => {
    await app?.close().catch(() => {});
    await rm(profile, { recursive: true, force: true, maxRetries: 3 }).catch(() => {});
  });
  const env = { ...process.env, SYNCWAVE_IDENTITY_ENDPOINT: identity, SYNCWAVE_DICTATION_URL: dictation };
  for (const key of ['SYNCWAVE_DEV_URL', 'ELECTRON_RUN_AS_NODE', 'SYNCWAVE_DICTATION_QWEN_KEY']) delete env[key];
  app = await electron.launch({
    executablePath, env,
    args: [`--user-data-dir=${profile}`, '--use-fake-device-for-media-stream', `--use-file-for-fake-audio-capture=${fixture}`],
  });
  const page = await app.firstWindow();
  await page.getByLabel('用户名').fill(credentials.username);
  await page.getByLabel('密码').fill(credentials.password);
  await page.getByRole('button', { name: '登录', exact: true }).click();
  await page.getByRole('heading', { name: '消息', exact: true }).waitFor({ timeout: 25000 });
  const checked = await page.evaluate(async () => {
    try {
      const stream = await navigator.mediaDevices.getUserMedia({ audio: true });
      stream.getTracks().forEach(track => track.stop());
      return false;
    } catch {
      return true;
    }
  });
  assert.equal(checked, true, 'Primary UI has no standing microphone permission');
  await page.bringToFront();
  const result = await page.evaluate(async () => {
    const api = window.syncwave.dictation;
    const status = await api.preferences();
    if (!status || await api.savePreferences({ ...status.preferences, consent: true })) return { error: 'preferences' };
    const id = crypto.randomUUID();
    let unsubscribe;
    let captureTimer;
    const events = [];
    const result = new Promise(resolve => {
      const overall = setTimeout(() => finish({ error: 'timeout' }), 18000);
      function finish(value) {
        clearTimeout(overall);
        clearTimeout(captureTimer);
        unsubscribe?.();
        resolve({ ...value, events });
      }
      unsubscribe = api.onUpdate(event => {
        if (event.id !== id) return;
        events.push(event.type === 'phase' ? event.phase : event.type);
        if (event.type === 'phase' && event.phase === 'recording') captureTimer = setTimeout(() => void api.stop(id), 6900);
        if (event.type === 'final') finish({ final: event.text.trim().length });
        if (event.type === 'error' || event.type === 'cancelled') finish({ error: event.code ?? event.type });
      });
      void api.start(id).then(code => { if (code) finish({ error: code }); });
    });
    const value = await result;
    await api.discard(id);
    return value;
  });
  assert.equal(result.error, undefined, JSON.stringify(result));
  assert.ok(result.final > 0);
  assert.ok(result.events.includes('recording') && result.events.includes('finishing') && result.events.includes('partial'));
  assert.equal(result.events.filter(event => event === 'final').length, 1);

  const preferences = await page.evaluate(async () => {
    const api = window.syncwave.dictation;
    const before = await api.preferences();
    const failure = await api.savePreferences({
      ...before.preferences, key: 'F9', control: true, shift: false, alt: true, global: true, mode: 'toggle',
    });
    return { before, failure, after: await api.preferences() };
  });
  assert.equal(preferences.before.preferences.global, false);
  assert.equal(preferences.failure, null);
  assert.equal(preferences.after.registered, true);
  if (process.env.SYNCWAVE_TEST_DICTATION_EXTERNAL === '1') {
    const fixture = fileURLToPath(new URL('./fixtures/dictation-win32-target.ps1', import.meta.url));
    const shell = process.env.SYNCWAVE_TEST_PWSH || 'pwsh.exe';
    const external = await app.evaluate(async ({ BrowserWindow }, { fixture, shell }) => {
      const main = BrowserWindow.getFocusedWindow();
      const processApi = process.getBuiltinModule('node:child_process');
      const child = processApi.spawn(shell, ['-NoProfile', '-STA', '-File', fixture, 'Dictation'], { windowsHide: true });
      main.close();
      const hidden = !main.isDestroyed() && !main.isVisible();
      child.stderr.resume();
      let diagnostic = '';
      child.stdout.on('data', chunk => { diagnostic += chunk; });
      const code = await new Promise((resolve, reject) => {
        const timer = setTimeout(() => child.kill(), 23_000);
        child.once('error', error => { clearTimeout(timer); reject(error); });
        child.once('close', value => { clearTimeout(timer); resolve(value); });
      });
      return { hidden, code, diagnostic: diagnostic.trim() };
    }, { fixture, shell });
    assert.equal(external.hidden, true);
    assert.equal(external.code, 0);
    assert.equal(external.diagnostic, 'changed', 'The authenticated tray app must write Qwen text to the actual external selection');
  } else {
    const hidden = await app.evaluate(({ BrowserWindow }) => {
      const main = BrowserWindow.getFocusedWindow();
      main.close();
      return !main.isDestroyed() && !main.isVisible();
    });
    assert.equal(hidden, true, 'Closing main window with a global binding leaves its tray session running');
  }
});
