import test from 'node:test';
import assert from 'node:assert/strict';
import {
  api, appEnv, bearer, createGroup, launchApp, listMessages, loginApi, loginUi, makeFriends,
  registerApi, sendApi, services, uniqueSuffix,
} from './chat-helpers.mjs';

test('real multi-device unread/read convergence for the same user through two Gateways', { timeout: 240000 }, async t => {
  const suffix = uniqueSuffix();
  const userA = `multireada_${suffix}`;
  const userB = `multireadb_${suffix}`;
  const password = 'multi device read password 123';
  const groupName = `Multi Device ${suffix}`;
  const message = `read convergence ${suffix}`;

  await registerApi(userA, password, 'Multi Read A');
  const b = await registerApi(userB, password, 'Multi Read B');
  const loginA = await loginApi(userA, password);
  const loginB = await loginApi(userB, password);
  await makeFriends(loginA.access_token, loginB.access_token, b.user.id);
  const group = await createGroup(loginA.access_token, groupName, [b.user.id]);

  const appA1 = await launchApp(appEnv(), { groupInfoSheet: true });
  const appA2 = await launchApp(appEnv({ SYNCWAVE_REALTIME_ENDPOINT: services.realtimeB }), { groupInfoSheet: true });
  t.after(async () => {
    await Promise.all([appA1.close().catch(() => {}), appA2.close().catch(() => {})]);
  });
  const pageA1 = await appA1.firstWindow();
  const pageA2 = await appA2.firstWindow();
  const errors = [];
  for (const [name, page] of [['A1', pageA1], ['A2', pageA2]]) {
    page.on('pageerror', error => errors.push(`${name}: ${error.message}`));
    page.on('console', message => { if (message.type() === 'error') errors.push(`${name}: ${message.text()}`); });
  }

  await loginUi(pageA1, userA, password);
  await loginUi(pageA2, userA, password);
  const rowA1 = pageA1.locator(`[data-room-id="${group.id}"]`).first();
  const rowA2 = pageA2.locator(`[data-room-id="${group.id}"]`).first();
  await rowA1.waitFor({ timeout: 45000 });
  await rowA2.waitFor({ timeout: 45000 });

  await sendApi(loginB.access_token, group.id, message);
  await rowA1.getByRole('img', { name: '有未读消息' }).waitFor({ timeout: 30000 });
  await rowA2.getByRole('img', { name: '有未读消息' }).waitFor({ timeout: 30000 });

  await rowA1.click();
  await pageA1.getByRole('heading', { name: groupName, exact: true }).waitFor({ timeout: 20000 });
  await rowA1.getByRole('img', { name: '有未读消息' }).waitFor({ state: 'detached', timeout: 20000 });

  // The second device keeps the same authoritative conversation and must
  // converge through v5 sync (the client's real calibration path), not a
  // reload or a second local cache.  Leave room for one full calibration tick.
  await pageA2.bringToFront();
  await rowA2.getByRole('img', { name: '有未读消息' }).waitFor({ state: 'detached', timeout: 70000 });
  const readState = await api('collaboration', `/v1/conversations/${group.id}/read-state`, {
    headers: bearer(loginA.access_token),
  });
  assert.ok(readState.max_seq >= readState.last_read_seq);
  assert.ok(readState.last_read_seq >= 1, 'read state must carry the persisted sequence');
  assert.equal(readState.unread_count, 0, 'the shared read state must be fully read');

  const messages = await listMessages(loginA.access_token, group.id);
  const persisted = messages.items.find(item => item.content === message);
  assert.ok(persisted, 'B message must be persisted');
  assert.ok(readState.last_read_seq >= persisted.room_seq,
    'read state must cover the persisted message sequence');

  await rowA2.click();
  await pageA2.getByRole('heading', { name: groupName, exact: true }).waitFor({ timeout: 20000 });
  await pageA2.getByRole('log', { name: '消息列表' }).getByText(message, { exact: true }).waitFor({ timeout: 20000 });
  assert.deepEqual(errors, []);
});
