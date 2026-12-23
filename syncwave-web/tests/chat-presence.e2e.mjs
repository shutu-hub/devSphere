// Task 11.12 real packaged-Electron presence E2E. Run only against an isolated
// stack; SYNCWAVE_TEST_REALTIME_CONTAINER must name its Gateway A container.
// The runner copies the packaged app to a normal-ACL path before launching it.
import test from 'node:test';
import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { setTimeout as sleep } from 'node:timers/promises';
import WebSocket from 'ws';
import {
  appEnv,
  api,
  bearer,
  createGroup,
  dialogWithHeading,
  launchApp,
  loginUi,
  makeFriends,
  registerApi,
  services,
  uniqueSuffix,
} from './chat-helpers.mjs';

const presenceLine = (scope, userId) => scope.locator(`[data-presence-user="${userId}"]`).first();

async function openContacts(page) {
  await page.getByRole('button', { name: '通讯录', exact: true }).click();
  await page.getByRole('heading', { name: '联系人', exact: true }).waitFor();
}

async function openMessages(page) {
  await page.getByRole('button', { name: '消息', exact: true }).click();
  await page.getByRole('heading', { name: '消息', exact: true }).waitFor();
}

async function loginWithDevice(username, password, device) {
  return api('identity', '/v1/auth/login', {
    method: 'POST',
    headers: { 'content-type': 'application/json' },
    body: JSON.stringify({ username, password, device }),
  });
}

async function connectSocket(token, endpoint) {
  const { ticket } = await api('identity', '/v1/auth/ws-ticket', {
    method: 'POST',
    headers: bearer(token),
  });
  const url = new URL('/ws', endpoint);
  url.protocol = 'ws:';
  url.searchParams.set('ticket', ticket);
  const socket = new WebSocket(url, ['syncwave.ws.v5'], { handshakeTimeout: 10000, maxPayload: 512 * 1024 });
  socket.on('error', () => {});
  const ready = await new Promise((resolve, reject) => {
    const timer = setTimeout(() => {
      socket.terminate();
      reject(new Error('Gateway did not deliver connection.ready'));
    }, 15000);
    socket.on('message', body => {
      let frame;
      try { frame = JSON.parse(body.toString()); } catch { return; }
      if (frame.type !== 'connection.ready') return;
      clearTimeout(timer);
      resolve(frame);
    });
    socket.once('close', code => {
      clearTimeout(timer);
      reject(new Error(`Gateway closed before ready: ${code}`));
    });
  });
  return { socket, ready };
}

function waitForSocketClose(socket, timeoutMs = 45000) {
  return new Promise((resolve, reject) => {
    if (socket.readyState === WebSocket.CLOSED) {
      resolve();
      return;
    }
    const timer = setTimeout(() => reject(new Error('WebSocket did not close in time')), timeoutMs);
    socket.once('close', () => {
      clearTimeout(timer);
      resolve();
    });
  });
}

async function waitPresence(scope, userId, predicate, timeout = 45000) {
  const deadline = Date.now() + timeout;
  let last = 'missing';
  while (Date.now() < deadline) {
    try {
      const lines = scope.locator(`[data-presence-user="${userId}"]`);
      const count = await lines.count();
      for (let index = 0; index < count; index += 1) {
        const line = lines.nth(index);
        const state = await line.getAttribute('data-presence-state');
        const text = ((await line.innerText()) ?? '').trim();
        last = `${state}:${text}`;
        if (predicate(state, text)) return;
      }
    } catch {
      // The view may be settling while the connection state changes.
    }
    await sleep(200);
  }
  throw new Error(`presence did not converge for ${userId}; last=${last}`);
}

function docker(...args) {
  return execFileSync('wsl', [
    '-d', process.env.SYNCWAVE_WSL_DISTRO ?? 'Ubuntu-22.04',
    '--exec', 'docker', ...args,
  ], { encoding: 'utf8', windowsHide: true, timeout: 60000 }).trim();
}

async function waitGatewayReady(endpoint, timeoutMs = 45000) {
  const deadline = Date.now() + timeoutMs;
  while (Date.now() < deadline) {
    const response = await fetch(`${endpoint}/health/ready`, { signal: AbortSignal.timeout(1500) }).catch(() => null);
    if (response?.ok) return;
    await sleep(250);
  }
  throw new Error('Gateway did not become ready');
}

test('real packaged Electron presence: multi-platform contacts/group members, revocation, reconnect calibration', { timeout: 420000 }, async t => {
  assert.ok(process.env.SYNCWAVE_TEST_EXECUTABLE, 'SYNCWAVE_TEST_EXECUTABLE must point at the packaged Electron executable');
  const suffix = uniqueSuffix();
  const userA = `pres_a_${suffix}`;
  const userB = `pres_b_${suffix}`;
  const userC = `pres_c_${suffix}`;
  const password = 'presence ui password 123';
  const groupName = `Presence Group ${suffix}`;
  const gatewayContainer = process.env.SYNCWAVE_TEST_REALTIME_CONTAINER;
  assert.ok(gatewayContainer, 'SYNCWAVE_TEST_REALTIME_CONTAINER must identify the isolated Gateway A container');

  const a = await registerApi(userA, password, 'Alice');
  const b = await registerApi(userB, password, 'Bob');
  const c = await registerApi(userC, password, 'Cara');
  const aOrganizer = await loginWithDevice(userA, password, { name: 'Presence Organizer', platform: 'web' });
  const bIos = await loginWithDevice(userB, password, { name: 'Presence iOS', platform: 'ios' });
  const bAndroid = await loginWithDevice(userB, password, { name: 'Presence Android', platform: 'android' });
  const cLogin = await loginWithDevice(userC, password, { name: 'Presence Offline', platform: 'linux' });
  await makeFriends(aOrganizer.access_token, bIos.access_token, b.user.id);
  await makeFriends(aOrganizer.access_token, cLogin.access_token, c.user.id);
  const group = await createGroup(aOrganizer.access_token, groupName, [b.user.id, c.user.id]);

  const app = await launchApp(appEnv(), { groupInfoSheet: true });
  const page = await app.firstWindow();
  const pageErrors = [];
  page.on('pageerror', error => pageErrors.push(error.message));
  let gatewayStopped = false;
  let bIosSocket = null;
  let bAndroidSocket = null;
  let bIos2Socket = null;
  let bAndroid2Socket = null;
  t.after(async () => {
    if (gatewayStopped) {
      try { docker('start', gatewayContainer); } catch { /* cleanup visibility is recorded by the final cleanup check. */ }
    }
    for (const socket of [bIosSocket, bAndroidSocket, bIos2Socket, bAndroid2Socket]) {
      try { socket?.terminate(); } catch { /* socket already closed */ }
    }
    await app.close().catch(() => {});
  });

  await loginUi(page, userA, password);
  await openContacts(page);
  await page.locator(`[data-contact-id="${b.user.id}"]`).waitFor({ timeout: 30000 });
  await page.locator(`[data-contact-id="${b.user.id}"]`).click();
  await page.getByRole('heading', { name: '联系人资料', exact: true }).waitFor();
  const profilePresence = presenceLine(page, b.user.id);
  await profilePresence.waitFor();
  await waitPresence(page, b.user.id, (state, text) => state === 'ready' && text === '离线');

  const iosConnection = await connectSocket(bIos.access_token, services.realtime);
  const androidConnection = await connectSocket(bAndroid.access_token, services.realtimeB);
  bIosSocket = iosConnection.socket;
  bAndroidSocket = androidConnection.socket;
  await waitPresence(page, b.user.id, (state, text) => state === 'ready' && text.includes('Android') && text.includes('iOS'));

  const sessionList = await api('identity', '/v1/auth/sessions?limit=100', {
    headers: bearer(bAndroid.access_token),
  });
  const iosSession = sessionList.sessions.find(session => session.platform === 'ios' && session.device_name === 'Presence iOS');
  assert.ok(iosSession, 'real Identity session for the iOS device must exist');
  const onlineText = await profilePresence.innerText();
  const pageHtml = await page.content();
  for (const [index, forbidden] of [
    iosSession.session_id, iosSession.device_id, bIos.access_token, bAndroid.access_token,
  ].entries()) {
    assert.equal(onlineText.includes(forbidden), false, `presence text leaked sensitive value ${index}`);
    assert.equal(pageHtml.includes(forbidden), false, `page HTML leaked sensitive value ${index}`);
  }
  for (const forbidden of ['Presence iOS', 'Presence Android', 'background', '后台', 'session', 'connection', 'token']) {
    assert.equal(onlineText.includes(forbidden), false, `presence text exposed ${forbidden}`);
  }

  const iosClosed = waitForSocketClose(bIosSocket);
  const revocationStarted = Date.now();
  await api('identity', '/v1/auth/logout', {
    method: 'POST',
    headers: bearer(bAndroid.access_token),
    body: JSON.stringify({ session_id: iosSession.session_id }),
  });
  await iosClosed;
  await waitPresence(page, b.user.id, (state, text) => state === 'ready' && text.includes('Android') && !text.includes('iOS'));
  const revokedText = await profilePresence.innerText();
  const revocationMs = Date.now() - revocationStarted;

  const androidClosed = waitForSocketClose(bAndroidSocket);
  bAndroidSocket.close(1000, 'presence test disconnect');
  await androidClosed;
  await waitPresence(page, b.user.id, (state, text) => state === 'ready' && text === '离线');
  const offlineText = await profilePresence.innerText();

  const bIos2 = await loginWithDevice(userB, password, { name: 'Presence iOS 2', platform: 'ios' });
  const bAndroid2 = await loginWithDevice(userB, password, { name: 'Presence Android 2', platform: 'android' });
  bIos2Socket = (await connectSocket(bIos2.access_token, services.realtime)).socket;
  bAndroid2Socket = (await connectSocket(bAndroid2.access_token, services.realtimeB)).socket;
  await waitPresence(page, b.user.id, (state, text) => state === 'ready' && text.includes('Android') && text.includes('iOS'));

  await openMessages(page);
  await page.getByRole('button', { name: new RegExp(groupName) }).first().waitFor({ timeout: 30000 });
  await page.getByRole('button', { name: new RegExp(groupName) }).first().click();
  await page.getByRole('heading', { name: groupName, exact: true }).waitFor();
  await page.getByRole('button', { name: '群信息', exact: true }).click();
  const sheet = dialogWithHeading(page, '群信息');
  await sheet.waitFor();
  const bRow = sheet.locator(`[data-member-id="${b.user.id}"]`);
  const cRow = sheet.locator(`[data-member-id="${c.user.id}"]`);
  await bRow.waitFor();
  await cRow.waitFor();
  await waitPresence(sheet, b.user.id, (state, text) => state === 'ready' && text.includes('Android') && text.includes('iOS'));
  await waitPresence(sheet, c.user.id, (state, text) => state === 'ready' && text === '离线');
  const groupBText = await presenceLine(bRow, b.user.id).innerText();
  const groupCText = await presenceLine(cRow, c.user.id).innerText();
  await sheet.getByRole('button', { name: '关闭', exact: true }).click();
  await sheet.waitFor({ state: 'detached' });

  await openContacts(page);
  await page.locator(`[data-contact-id="${b.user.id}"]`).click();
  await page.getByRole('heading', { name: '联系人资料', exact: true }).waitFor();
  await waitPresence(page, b.user.id, (state, text) => state === 'ready' && text.includes('Android') && text.includes('iOS'));

  const bIos2Closed = waitForSocketClose(bIos2Socket, 30000);
  docker('stop', '-t', '1', gatewayContainer);
  gatewayStopped = true;
  await bIos2Closed;
  await waitPresence(page, b.user.id, (state, text) => state === 'unavailable' && text.includes('状态不可用'), 30000);
  const unavailableText = await presenceLine(page, b.user.id).innerText();

  docker('start', gatewayContainer);
  gatewayStopped = false;
  await waitGatewayReady(services.realtime);
  await waitPresence(page, b.user.id, (state, text) => state === 'ready' && text.includes('Android') && !text.includes('iOS'));
  const recoveredAndroidText = await presenceLine(page, b.user.id).innerText();

  bIos2Socket = (await connectSocket(bIos2.access_token, services.realtime)).socket;
  await waitPresence(page, b.user.id, (state, text) => state === 'ready' && text.includes('Android') && text.includes('iOS'));
  const recoveredBothText = await presenceLine(page, b.user.id).innerText();

  assert.equal(await page.getByRole('heading', { name: '联系人资料', exact: true }).isVisible(), true);
  assert.deepEqual(pageErrors, []);
  console.log(JSON.stringify({
    result: 'passed',
    platformOrderObserved: onlineText,
    revokedText,
    offlineText,
    groupBText,
    groupCText,
    unavailableText,
    recoveredAndroidText,
    recoveredBothText,
    revocationMs,
    fixture: { userA: a.user.id, userB: b.user.id, userC: c.user.id, group: group.id },
  }));
});
