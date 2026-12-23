import test from 'node:test';
import assert from 'node:assert/strict';
import {
  api, appEnv, bearer, createDirect, createGroup, launchApp, loginApi, loginUi, makeFriends,
  pinRoom, registerApi, sendApi, services, uniqueSuffix,
} from './chat-helpers.mjs';
import { startRealtimeProxy } from './chat-realtime-proxy.mjs';
import { contrast } from './contrast.mjs';

const sleep = ms => new Promise(resolve => setTimeout(resolve, ms));

async function resize(app, page, width, height) {
  if (width < 960) {
    await app.evaluate(({ BrowserWindow }) => {
      BrowserWindow.getAllWindows()[0].setMinimumSize(390, 640);
    });
  }
  await app.evaluate(({ BrowserWindow }, size) => {
    BrowserWindow.getAllWindows()[0].setSize(...size);
  }, [width, height]);
  await page.waitForFunction(w => window.innerWidth === w, width);
  await page.waitForTimeout(250);
}

async function assertNoOverflow(page, label) {
  const overflow = await page.evaluate(() =>
    Math.max(document.documentElement.scrollWidth, document.body.scrollWidth) > window.innerWidth);
  assert.equal(overflow, false, `${label}: no horizontal overflow`);
}

function roomRow(page, roomId) {
  return page.locator(`[data-room-id="${roomId}"]`);
}

async function waitRoomOrder(page, ids) {
  await page.waitForFunction(
    expected => JSON.stringify(Array.from(document.querySelectorAll('aside [data-room-id]'))
      .map(element => element.getAttribute('data-room-id'))) === JSON.stringify(expected),
    ids,
    { timeout: 30000 },
  );
}

async function waitRooms(page, rooms) {
  for (const room of rooms) {
    await roomRow(page, room.id).waitFor({ timeout: 30000 });
  }
}

async function openPinAction(page, room) {
  const row = roomRow(page, room.id);
  await row.getByRole('button', { name: /^会话操作，/ }).click();
  await page.getByRole('menu').waitFor();
  return row;
}

async function roomFromApi(token, roomId) {
  const result = await api('collaboration', '/v1/rooms?limit=100', { headers: bearer(token) });
  const room = result.items.find(item => item.id === roomId);
  assert.ok(room, `room ${roomId} must be present in GET /v1/rooms`);
  return room;
}

async function memberEpoch(token, roomId, userId) {
  const page = await api('collaboration', `/v1/rooms/${roomId}/members?limit=50`, {
    headers: bearer(token),
  });
  const member = page.items.find(item => item.user_id === userId);
  assert.ok(member, `member ${userId} must be present`);
  return member.membership_epoch;
}

test('real Electron pin: pin/unpin sort, selection/draft, cross-device sync and reentry epoch reset', { timeout: 300000 }, async t => {
  const suffix = uniqueSuffix();
  const userA = `pina_${suffix}`;
  const userB = `pinb_${suffix}`;
  const password = 'pin real password 123';
  const a = await registerApi(userA, password, 'Alice');
  const b = await registerApi(userB, password, 'Bob');
  const loginA = await loginApi(userA, password);
  const loginB = await loginApi(userB, password);
  await makeFriends(loginA.access_token, loginB.access_token, b.user.id);

  const direct = await createDirect(loginA.access_token, b.user.id);
  const groupA = await createGroup(loginA.access_token, `PinA ${suffix}`, [b.user.id]);
  const groupB = await createGroup(loginB.access_token, `PinB ${suffix}`, [a.user.id]);
  const groupC = await createGroup(loginB.access_token, `PinC ${suffix}`, [a.user.id]);
  // Distinct server activity timestamps: direct < groupA < groupB < groupC.
  await sendApi(loginA.access_token, direct.id, 'direct seed');
  await sleep(60);
  await sendApi(loginA.access_token, groupA.id, 'groupA seed');
  await sleep(60);
  await sendApi(loginB.access_token, groupB.id, 'groupB seed');
  await sleep(60);
  await sendApi(loginB.access_token, groupC.id, 'groupC seed');
  await sendApi(loginB.access_token, groupB.id, 'unread survives pin reorder');
  const activityOrder = [groupB.id, groupC.id, groupA.id, direct.id];

  const appA = await launchApp(appEnv());
  const appA2 = await launchApp(appEnv());
  let appA2Closed = false;
  t.after(async () => {
    if (!appA2Closed) await appA2.close().catch(() => {});
    await appA.close().catch(() => {});
  });
  const pageA = await appA.firstWindow();
  const pageA2 = await appA2.firstWindow();
  await loginUi(pageA, userA, password);
  await loginUi(pageA2, userA, password);
  await waitRooms(pageA, [direct, groupA, groupB, groupC]);
  await waitRooms(pageA2, [direct, groupA, groupB, groupC]);
  await waitRoomOrder(pageA, activityOrder);
  await waitRoomOrder(pageA2, activityOrder);
  const groupBRow = roomRow(pageA, groupB.id);
  await groupBRow.getByRole('img', { name: '有未读消息' }).waitFor({ timeout: 20000 });
  for (const [width, height] of [[960, 640], [1280, 800], [1440, 900], [390, 640]]) {
    await resize(appA, pageA, width, height);
    await assertNoOverflow(pageA, `pin-${width}`);
    await roomRow(pageA, groupA.id).getByRole('button', { name: '会话操作，未置顶', exact: true }).waitFor();
    if (width === 390) await pageA.screenshot({ path: 'test-results/pin-390.png' });
  }
  await resize(appA, pageA, 1280, 800);
  const pinTrigger = roomRow(pageA, groupA.id)
    .getByRole('button', { name: '会话操作，未置顶', exact: true });
  await pinTrigger.focus();
  // Radix's modal menu marks the app outside the menu aria-hidden while open;
  // role selectors intentionally cannot resolve the trigger then. Measure the
  // trigger before opening the menu (it remains in the DOM and focus returns on
  // Escape).
  const pinTriggerBox = await pinTrigger.boundingBox();
  assert.ok(pinTriggerBox && pinTriggerBox.width >= 44 && pinTriggerBox.height >= 44,
    'pin trigger is at least 44px');
  await pageA.keyboard.press('Enter');
  await pageA.getByRole('menu').waitFor();
  await pageA.waitForTimeout(350);
  const pinMenuItemBox = await pageA.getByRole('menuitem', { name: '置顶会话', exact: true }).boundingBox();
  assert.ok(pinMenuItemBox && pinMenuItemBox.width >= 44 && pinMenuItemBox.height >= 44,
    'pin menu item is at least 44px');
  await contrast(pageA, 'pin-menu');
  await pageA.screenshot({ path: 'test-results/pin-menu.png' });
  await pageA.keyboard.press('Escape');
  await pageA.getByRole('menu').waitFor({ state: 'detached' });
  await pageA.waitForFunction(() => document.activeElement?.getAttribute('aria-label')?.startsWith('会话操作，'));

  const directRow = roomRow(pageA, direct.id);
  await directRow.locator('button').first().click();
  const editor = pageA.getByLabel('输入消息');
  await editor.waitFor();
  await editor.fill('draft survives pin reorder');
  await directRow.locator('button[aria-current="page"]').waitFor();

  // Pin groupA through the real conversation-row DropdownMenu.
  const beforePin = await roomFromApi(loginA.access_token, groupA.id);
  const groupARow = await openPinAction(pageA, groupA);
  await pageA.getByRole('menuitem', { name: '置顶会话', exact: true }).click();
  await waitRoomOrder(pageA, [groupA.id, groupB.id, groupC.id, direct.id]);
  await groupARow.getByRole('button', { name: '会话操作，已置顶', exact: true }).waitFor();
  await groupARow.getByText('正在更新置顶…', { exact: true }).waitFor({ state: 'detached', timeout: 30000 });
  await pageA.screenshot({ path: 'test-results/pin-pinned.png' });
  assert.equal(await editor.inputValue(), 'draft survives pin reorder');
  await directRow.locator('button[aria-current="page"]').waitFor();
  await groupBRow.getByRole('img', { name: '有未读消息' }).waitFor();
  const afterPin = await roomFromApi(loginA.access_token, groupA.id);
  assert.equal(afterPin.membership.pinned, true);
  assert.ok(afterPin.membership.preferences_version >= 2);
  assert.equal(afterPin.last_seq, beforePin.last_seq);
  assert.equal(afterPin.last_change_seq, beforePin.last_change_seq);
  assert.equal(afterPin.last_activity_at, beforePin.last_activity_at);
  assert.equal(afterPin.last_message?.id, beforePin.last_message?.id);
  assert.equal(afterPin.membership.membership_epoch, beforePin.membership.membership_epoch);
  assert.equal(afterPin.membership.last_read_seq, beforePin.membership.last_read_seq);
  assert.equal(afterPin.has_unread, beforePin.has_unread);
  assert.equal(afterPin.acl_version, beforePin.acl_version);
  const pinnedVersion = afterPin.membership.preferences_version;
  const noopPin = await pinRoom(loginA.access_token, groupA.id, true);
  assert.equal(noopPin.pinned, true);
  assert.equal(noopPin.preferences_version, pinnedVersion, 'idempotent target does not increment preferences_version');

  // Unpin: the authoritative order returns to activity order and the version increments.
  await groupARow.getByRole('button', { name: '会话操作，已置顶', exact: true }).click();
  await pageA.getByRole('menuitem', { name: '取消置顶', exact: true }).click();
  await waitRoomOrder(pageA, activityOrder);
  await groupARow.getByRole('button', { name: '会话操作，未置顶', exact: true }).waitFor();
  await groupARow.getByText('正在更新置顶…', { exact: true }).waitFor({ state: 'detached', timeout: 30000 });
  assert.equal(await editor.inputValue(), 'draft survives pin reorder');
  const afterUnpin = await roomFromApi(loginA.access_token, groupA.id);
  assert.equal(afterUnpin.membership.pinned, false);
  assert.ok(afterUnpin.membership.preferences_version > pinnedVersion);

  // Another device (same account, separate Electron profile) sees the pin only after a complete sync/reconnect.
  const directRowA = await openPinAction(pageA, direct);
  await pageA.getByRole('menuitem', { name: '置顶会话', exact: true }).click();
  await waitRoomOrder(pageA, [direct.id, groupB.id, groupC.id, groupA.id]);
  await directRowA.getByRole('button', { name: '会话操作，已置顶', exact: true }).waitFor();
  await directRowA.getByText('正在更新置顶…', { exact: true }).waitFor({ state: 'detached', timeout: 30000 });
  await pageA2.reload();
  await pageA2.getByRole('heading', { name: '消息', exact: true }).waitFor({ timeout: 30000 });
  await waitRooms(pageA2, [direct, groupA, groupB, groupC]);
  await waitRoomOrder(pageA2, [direct.id, groupB.id, groupC.id, groupA.id]);
  await roomRow(pageA2, direct.id).getByRole('button', { name: '会话操作，已置顶', exact: true }).waitFor();
  await appA2.close();
  appA2Closed = true;

  // Pin another group, then rejoin it with a new membership epoch: preference resets.
  const groupCRow = await openPinAction(pageA, groupC);
  await pageA.getByRole('menuitem', { name: '置顶会话', exact: true }).click();
  await waitRoomOrder(pageA, [groupC.id, direct.id, groupB.id, groupA.id]);
  await groupCRow.getByRole('button', { name: '会话操作，已置顶', exact: true }).waitFor();
  await groupCRow.getByText('正在更新置顶…', { exact: true }).waitFor({ state: 'detached', timeout: 30000 });
  const beforeReentry = await roomFromApi(loginA.access_token, groupC.id);
  assert.equal(beforeReentry.membership.pinned, true);
  const oldEpoch = beforeReentry.membership.membership_epoch;
  const memberEpochBefore = await memberEpoch(loginB.access_token, groupC.id, a.user.id);
  await api('collaboration', `/v1/rooms/${groupC.id}/members/${a.user.id}?expected_epoch=${memberEpochBefore}`, {
    method: 'DELETE',
    headers: bearer(loginB.access_token),
  });
  await api('collaboration', `/v1/rooms/${groupC.id}/members`, {
    method: 'POST',
    headers: bearer(loginB.access_token),
    body: JSON.stringify({ user_id: a.user.id }),
  });
  await pageA.reload();
  await pageA.getByRole('heading', { name: '消息', exact: true }).waitFor({ timeout: 30000 });
  await waitRooms(pageA, [direct, groupA, groupB, groupC]);
  const afterReentry = await roomFromApi(loginA.access_token, groupC.id);
  assert.ok(afterReentry.membership.membership_epoch > oldEpoch);
  assert.equal(afterReentry.membership.pinned, false);
  assert.equal(afterReentry.membership.preferences_version, 1);
  await waitRoomOrder(pageA, [direct.id, groupB.id, groupC.id, groupA.id]);
  await roomRow(pageA, groupC.id).getByRole('button', { name: '会话操作，未置顶', exact: true }).waitFor();
  await roomRow(pageA, direct.id).getByRole('button', { name: '会话操作，已置顶', exact: true }).waitFor();
  await roomRow(pageA, groupB.id).getByRole('img', { name: '有未读消息' }).waitFor();
});

test('real Electron pin failure: a rejected pin shows the real error, keeps the row and refresh removes it', { timeout: 180000 }, async t => {
  const suffix = uniqueSuffix();
  const userA = `pinfaila_${suffix}`;
  const userB = `pinfailb_${suffix}`;
  const password = 'pin failure password 123';
  const a = await registerApi(userA, password, 'Alice');
  const b = await registerApi(userB, password, 'Bob');
  const loginA = await loginApi(userA, password);
  const loginB = await loginApi(userB, password);
  await makeFriends(loginA.access_token, loginB.access_token, b.user.id);
  const group = await createGroup(loginB.access_token, `Removed ${suffix}`, [a.user.id]);
  await sendApi(loginB.access_token, group.id, 'removed seed');

  const app = await launchApp(appEnv());
  t.after(async () => { await app.close().catch(() => {}); });
  const page = await app.firstWindow();
  await loginUi(page, userA, password);
  const row = roomRow(page, group.id);
  await row.waitFor({ timeout: 30000 });
  await row.getByRole('button', { name: '会话操作，未置顶', exact: true }).waitFor();

  const epoch = await memberEpoch(loginB.access_token, group.id, a.user.id);
  await api('collaboration', `/v1/rooms/${group.id}/members/${a.user.id}?expected_epoch=${epoch}`, {
    method: 'DELETE',
    headers: bearer(loginB.access_token),
  });
  // The directory still contains the stale row; the server rejects the real write.
  await row.getByRole('button', { name: /^会话操作，/ }).click();
  await page.getByRole('menu').waitFor();
  await page.getByRole('menuitem', { name: '置顶会话', exact: true }).click();
  const alert = row.getByRole('alert');
  await alert.waitFor({ timeout: 30000 });
  await alert.getByText(/你已不在该会话中。|会话不存在。/, { exact: false }).waitFor();
  await alert.getByRole('button', { name: '重试', exact: true }).waitFor();
  await page.screenshot({ path: 'test-results/pin-error.png' });
  const refresh = alert.getByRole('button', { name: '刷新', exact: true });
  await refresh.click();
  await row.waitFor({ state: 'detached', timeout: 30000 });
});

test('real Electron stale pin summary: a held pre-pin sync response cannot overwrite a committed pin', { timeout: 180000 }, async t => {
  const suffix = uniqueSuffix();
  const userA = `pinstalea_${suffix}`;
  const userB = `pinstaleb_${suffix}`;
  const password = 'pin stale password 123';
  await registerApi(userA, password, 'Alice');
  const b = await registerApi(userB, password, 'Bob');
  const loginA = await loginApi(userA, password);
  const loginB = await loginApi(userB, password);
  await makeFriends(loginA.access_token, loginB.access_token, b.user.id);
  const group = await createGroup(loginA.access_token, `StalePin ${suffix}`, [b.user.id]);
  await sendApi(loginA.access_token, group.id, 'seed');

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
  const row = roomRow(page, group.id);
  await row.waitFor({ timeout: 30000 });
  await row.getByRole('button', { name: '会话操作，未置顶', exact: true }).waitFor();

  // Let the initial sync settle, then hold the next real calibration response.
  let previousCount = -1;
  for (let quiet = 0; quiet < 8; quiet += 1) {
    await page.waitForTimeout(250);
    if (proxy.syncRequests.length === previousCount) break;
    previousCount = proxy.syncRequests.length;
  }
  const hold = proxy.holdNextSyncResponse();
  await page.clock.runFor(37000);
  await hold.observed;

  // The pin HTTP response applies immediately while the older sync page is still held.
  await row.getByRole('button', { name: /^会话操作，/ }).click();
  await page.getByRole('menu').waitFor();
  await page.getByRole('menuitem', { name: '置顶会话', exact: true }).click();
  await row.getByRole('button', { name: '会话操作，已置顶', exact: true }).waitFor();
  await row.getByText('正在更新置顶…', { exact: true }).waitFor();
  await page.emulateMedia({ reducedMotion: 'reduce' });
  const spinnerDuration = await row.getByRole('status').locator('svg')
    .evaluate(element => getComputedStyle(element).animationDuration);
  assert.equal(spinnerDuration, '0s', 'pending spinner respects reduced motion');
  hold.release();
  await row.getByText('正在更新置顶…', { exact: true }).waitFor({ state: 'detached', timeout: 30000 });
  await row.getByRole('button', { name: '会话操作，已置顶', exact: true }).waitFor();
  const finalState = await roomFromApi(loginA.access_token, group.id);
  assert.equal(finalState.membership.pinned, true);
  assert.ok(finalState.membership.preferences_version >= 2);
  assert.deepEqual(errors, []);
});
