import test from 'node:test';
import assert from 'node:assert/strict';
import { appEnv, launchApp, registerUi, uniqueSuffix } from './chat-helpers.mjs';

test('real realtime connect is idempotent and never returns a ticket', { timeout: 90000 }, async t => {
  const username = `rtidem_${uniqueSuffix()}`;
  const password = 'realtime idempotency password 123';
  const app = await launchApp(appEnv());
  t.after(async () => { await app.close().catch(() => {}); });
  const page = await app.firstWindow();
  const errors = [];
  page.on('pageerror', error => errors.push(error.message));
  page.on('console', message => { if (message.type() === 'error') errors.push(message.text()); });
  await registerUi(page, username, password);
  await page.waitForTimeout(1000);
  const result = await page.evaluate(async () => {
    const [first, second] = await Promise.all([
      window.syncwave.chat.realtime.connect(),
      window.syncwave.chat.realtime.connect(),
    ]);
    return {
      first,
      second,
      keys: Object.keys(window.syncwave.chat.realtime).sort(),
    };
  });
  assert.equal(result.first.connectionId, result.second.connectionId);
  assert.ok(['connecting', 'open'].includes(result.first.state));
  assert.deepEqual(result.keys, ['connect', 'disconnect', 'onFrame', 'onState']);
  const serialized = JSON.stringify(result);
  assert.equal(serialized.includes('ticket'), false);
  assert.equal(serialized.includes('access_token'), false);
  assert.equal(serialized.includes('refresh_token'), false);
  if (result.first.state !== 'open') {
    await page.evaluate(async connectionId => {
      const current = await window.syncwave.chat.realtime.connect();
      if (current.state === 'open') return;
      await new Promise((resolve, reject) => {
        const timeout = setTimeout(() => reject(new Error('realtime connection did not open')), 10000);
        const unsubscribe = window.syncwave.chat.realtime.onState(state => {
          if (state.connectionId === connectionId && state.state === 'open') {
            clearTimeout(timeout);
            unsubscribe?.();
            resolve();
          }
        });
      });
    }, result.first.connectionId);
  }
  assert.deepEqual(errors, []);
});
