import test from 'node:test';
import assert from 'node:assert/strict';
import {
  appEnv, createGroup, launchApp, loginApi, loginUi, makeFriends, registerApi, sendApi, services,
  uniqueSuffix,
} from './chat-helpers.mjs';
import { startRealtimeProxy } from './chat-realtime-proxy.mjs';

const CONTROL_MESSAGE = '\u0001'.repeat(8192);
const WORST_ROOM_COUNT = 50;

test('real Electron G2 sync worst page: BFF 2MiB 502 keeps the same cursor and retries with bounded smaller limit', { timeout: 300000 }, async t => {
  const suffix = uniqueSuffix();
  const userA = `lima_${suffix}`;
  const userB = `limb_${suffix}`;
  const password = 'sync limit password 123';
  const baseGroup = `Base ${suffix}`;
  await registerApi(userA, password, 'Alice');
  const b = await registerApi(userB, password, 'Bob');
  const loginA = await loginApi(userA, password);
  const loginB = await loginApi(userB, password);
  await makeFriends(loginA.access_token, loginB.access_token, b.user.id);
  const base = await createGroup(loginA.access_token, baseGroup, [b.user.id]);
  await sendApi(loginA.access_token, base.id, 'base room visible before fallback');

  const proxy = await startRealtimeProxy({ upstream: services.realtime });
  const app = await launchApp(appEnv({ SYNCWAVE_REALTIME_ENDPOINT: proxy.url }));
  t.after(async () => {
    await app.close().catch(() => {});
    await proxy.close();
  });
  const page = await app.firstWindow();
  await page.clock.install({ time: new Date() });
  const errors = [];
  page.on('pageerror', error => errors.push(error.message));
  page.on('console', message => { if (message.type() === 'error') errors.push(message.text()); });
  await loginUi(page, userA, password);
  const baseRow = page.getByRole('button', { name: new RegExp(baseGroup) });
  await baseRow.waitFor({ timeout: 30000 });

  let quiet = -1;
  for (let attempt = 0; attempt < 8; attempt += 1) {
    await page.waitForTimeout(250);
    if (proxy.syncRequests.length === quiet) break;
    quiet = proxy.syncRequests.length;
  }
  const beforeWorst = proxy.syncRequests.length;

  // Real worst-case page data: 50 rooms whose last message is 8192 control
  // characters (~49 KiB JSON-escaped each), so limit=50 exceeds the 2 MiB BFF cap.
  for (let index = 0; index < WORST_ROOM_COUNT; index += 1) {
    const created = await createGroup(loginA.access_token, `Worst ${String(index).padStart(2, '0')} ${suffix}`, [b.user.id]);
    await sendApi(loginA.access_token, created.id, CONTROL_MESSAGE);
  }

  let sawWorstRoom = false;
  let sawLastWorstRoom = false;
  // The final v5 sync payload can require multiple bounded fallback pages and
  // SYNC_PAGES_PER_TICK pages per calibration tick. Advance the fake clock
  // until the last worst-case room is actually visible instead of stopping at
  // the first room while later pages are still pending.
  for (let tick = 0; tick < 8 && (!sawWorstRoom || !sawLastWorstRoom); tick += 1) {
    await page.clock.runFor(37000);
    await page.waitForTimeout(700);
    if (!sawWorstRoom) {
      sawWorstRoom = await page.getByText(`Worst 00 ${suffix}`, { exact: true }).first().isVisible().catch(() => false);
    }
    if (!sawLastWorstRoom) {
      sawLastWorstRoom = await page.getByText(`Worst 49 ${suffix}`, { exact: true }).first().isVisible().catch(() => false);
    }
  }

  const relevant = proxy.syncRequests.slice(beforeWorst).map(entry => {
    const url = new URL(entry.url, 'http://127.0.0.1');
    return {
      status: entry.status,
      since: url.searchParams.get('since'),
      limit: Number(url.searchParams.get('limit')),
    };
  });
  const failedIndex = relevant.findIndex(entry => entry.status === 502 && entry.limit === 50);
  const statusSummary = relevant.map(entry => ({ status: entry.status, limit: entry.limit }));
  assert.ok(failedIndex >= 0, `real limit=50 worst page must hit the BFF 502: ${JSON.stringify(statusSummary)}`);
  const failed = relevant[failedIndex];
  const fallbackChain = [];
  for (let index = failedIndex; index < relevant.length && fallbackChain.length < 9; index += 1) {
    const entry = relevant[index];
    if (index > failedIndex) {
      assert.equal(entry.since, failed.since, 'fallback retries keep the exact same opaque cursor');
      assert.ok(entry.limit < fallbackChain[fallbackChain.length - 1].limit,
        'each fallback retry uses a strictly smaller page limit');
    }
    fallbackChain.push(entry);
    if (entry.status === 200) break;
  }
  assert.ok(fallbackChain.length >= 2, 'a bounded retry must follow the oversized page');
  assert.equal(fallbackChain[0].status, 502);
  const recovered = fallbackChain[fallbackChain.length - 1];
  assert.equal(recovered.status, 200, 'the same-cursor fallback chain eventually succeeds');
  for (const entry of fallbackChain) {
    assert.ok(entry.limit >= 1 && entry.limit <= 50,
      `sync limit stays in the reviewed range: status=${entry.status} limit=${entry.limit}`);
  }
  assert.ok(relevant.filter(entry => entry.status === 502).length <= 8,
    'fallback retries are bounded, not an unbounded retry loop');
  for (const entry of relevant.filter(entry => entry.status === 502)) {
    assert.equal(entry.since, failed.since, 'all oversized attempts stay on the same cursor chain');
  }

  // Old authoritative rooms stay visible while the oversized page is rejected
  // and after the bounded fallback pages succeed.
  assert.equal(await baseRow.count(), 1);
  assert.equal(sawWorstRoom, true, 'the first worst-case page converges through the bounded fallback');
  assert.equal(sawLastWorstRoom, true, 'all worst-case rooms converge through the fallback page budget');
  const publicEntry = entry => ({ status: entry.status, limit: entry.limit, has_cursor: entry.since !== null });
  console.log(JSON.stringify({
    scenario: 'sync_response_too_large_same_cursor_fallback',
    failed: publicEntry(failed),
    fallback_chain: fallbackChain.map(publicEntry),
    same_cursor: recovered.since === failed.since,
    relevant_requests: relevant.map(publicEntry),
    base_room_preserved: true,
    worst_room_converged: sawWorstRoom,
    last_worst_room_converged: sawLastWorstRoom,
  }));
  assert.deepEqual(errors, []);
});
