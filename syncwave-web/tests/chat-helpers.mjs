import { _electron as electron } from 'playwright';
import { mkdtempSync } from 'node:fs';
import { randomBytes } from 'node:crypto';
import { tmpdir } from 'node:os';
import path from 'node:path';
import { setTimeout as sleep } from 'node:timers/promises';

export const services = {
  identity: process.env.SYNCWAVE_TEST_IDENTITY_ENDPOINT ?? 'http://127.0.0.1:17001',
  collaboration: process.env.SYNCWAVE_TEST_COLLABORATION_ENDPOINT ?? 'http://127.0.0.1:17002',
  realtime: process.env.SYNCWAVE_TEST_REALTIME_ENDPOINT ?? 'http://127.0.0.1:17003',
  realtimeB: process.env.SYNCWAVE_TEST_REALTIME_B_ENDPOINT ?? 'http://127.0.0.1:17004',
  files: process.env.SYNCWAVE_TEST_FILES_ENDPOINT ?? 'http://127.0.0.1:17005',
};

export function appEnv(overrides = {}) {
  const env = { ...process.env };
  delete env.ELECTRON_RUN_AS_NODE;
  delete env.SYNCWAVE_DEV_URL;
  for (const id of ['identity', 'collaboration', 'realtime']) delete env[`SYNCWAVE_${id.toUpperCase()}_ENDPOINT`];
  for (const id of ['identity', 'collaboration', 'realtime', 'files']) {
    const target = id.toUpperCase();
    if (process.env[`SYNCWAVE_TEST_${target}_ENDPOINT`]) env[`SYNCWAVE_${target}_ENDPOINT`] = services[id];
  }
  return { ...env, ...overrides };
}

export async function launchApp(env, { groupInfoSheet = false, userDataDir } = {}) {
  const executablePath = env.SYNCWAVE_TEST_EXECUTABLE ?? env.SYNCWAVE_ELECTRON_BINARY;
  const profile = userDataDir ?? mkdtempSync(path.join(tmpdir(), 'syncwave-chat-e2e-'));
  const app = await electron.launch({
    ...(executablePath
      ? { executablePath, args: [`--user-data-dir=${profile}`] }
      : { args: ['.', `--user-data-dir=${profile}`] }),
    cwd: process.cwd(),
    env,
    timeout: 30000,
  });
  if (groupInfoSheet) {
    await app.firstWindow();
    await app.evaluate(({ BrowserWindow }) => BrowserWindow.getAllWindows()[0].setContentSize(1200, 800));
  }
  return app;
}

export async function registerUi(page, username, password) {
  await page.getByRole('heading', { name: '登录' }).waitFor();
  await page.getByRole('button', { name: '去注册', exact: true }).click();
  await page.getByRole('heading', { name: '注册' }).waitFor();
  await page.getByLabel('用户名').fill(username);
  await page.getByLabel('密码').fill(password);
  await page.getByRole('button', { name: '注册', exact: true }).click();
  await page.getByRole('heading', { name: '消息' }).waitFor({ timeout: 30000 });
}

export async function loginUi(page, username, password) {
  await page.getByRole('heading', { name: '登录' }).waitFor();
  await page.getByLabel('用户名').fill(username);
  await page.getByLabel('密码').fill(password);
  await page.getByRole('button', { name: '登录', exact: true }).click();
  await page.getByRole('heading', { name: '消息' }).waitFor({ timeout: 30000 });
}

export async function api(port, pathname, options = {}) {
  const response = await fetch(`${services[port]}${pathname}`, options);
  const body = await response.json().catch(() => null);
  if (!response.ok) throw new Error(`${port}${pathname} ${response.status} ${JSON.stringify(body)}`);
  return body;
}

export async function registerApi(username, password, displayName, avatarUrl) {
  return api('identity', '/v1/auth/register', {
    method: 'POST',
    headers: { 'content-type': 'application/json' },
    body: JSON.stringify({
      username, password,
      ...(displayName ? { display_name: displayName } : {}),
      ...(avatarUrl ? { avatar_url: avatarUrl } : {}),
    }),
  });
}

export async function loginApi(username, password) {
  return api('identity', '/v1/auth/login', {
    method: 'POST',
    headers: { 'content-type': 'application/json' },
    body: JSON.stringify({ username, password }),
  });
}

export function bearer(token) {
  return { authorization: `Bearer ${token}`, 'content-type': 'application/json' };
}

export async function createGroup(token, name, memberIds) {
  return api('collaboration', '/v1/rooms', {
    method: 'POST',
    headers: bearer(token),
    body: JSON.stringify({ type: 'group', name, member_ids: memberIds }),
  });
}

export async function createDirect(token, memberId) {
  return api('collaboration', '/v1/rooms', {
    method: 'POST',
    headers: bearer(token),
    body: JSON.stringify({ type: 'direct', member_ids: [memberId] }),
  });
}

export async function sendFriendRequest(token, targetId, message) {
  return api('collaboration', '/v1/contacts/requests', {
    method: 'POST',
    headers: bearer(token),
    body: JSON.stringify({ target_id: targetId, ...(message !== undefined ? { message } : {}) }),
  });
}

export async function acceptFriendRequest(token, requestId) {
  return api('collaboration', `/v1/contacts/requests/${requestId}/accept`, {
    method: 'POST',
    headers: bearer(token),
  });
}

// Real G2 prerequisite: friendship must exist before a direct room/group can
// be created or a friend invited. No test may bypass the real contact chain.
export async function makeFriends(tokenA, tokenB, targetId, message) {
  const result = await sendFriendRequest(tokenA, targetId, message);
  if (result.outcome === 'pending') {
    await acceptFriendRequest(tokenB, result.request.id);
  } else if (result.outcome !== 'accepted' && result.outcome !== 'already_friends') {
    throw new Error(`unexpected friend request outcome: ${result.outcome}`);
  }
  return result;
}

export async function pinRoom(token, roomId, pinned) {
  return api('collaboration', `/v1/conversations/${roomId}`, {
    method: 'PATCH',
    headers: bearer(token),
    body: JSON.stringify({ pinned }),
  });
}

export function dialogWithHeading(page, title) {
  return page.getByRole('dialog').filter({
    has: page.getByRole('heading', { name: title, exact: true }),
  });
}

export async function openMemberActions(page, userId) {
  const row = page.locator(`[data-member-id="${userId}"]`);
  await row.getByRole('button', { name: /^成员操作：/ }).click();
  const menu = page.getByRole('menu');
  await menu.waitFor();
  return menu;
}

export async function sendApi(token, roomId, content, clientMsgId = randomBytes(16).toString('hex')) {
  return api('collaboration', `/v1/rooms/${roomId}/messages`, {
    method: 'POST',
    headers: bearer(token),
    body: JSON.stringify({ client_msg_id: clientMsgId, content_type: 'text/plain', content }),
  });
}

export async function waitForPersisted(token, roomId, clientId) {
  const query = new URLSearchParams({ room_id: roomId, client_msg_id: clientId });
  for (let attempt = 0; attempt < 40; attempt += 1) {
    const state = await api('collaboration', `/v1/messages/send-status?${query}`, { headers: bearer(token) });
    if (state.state === 'persisted') return state;
    if (state.state === 'failed') throw new Error('A fixture message failed to persist');
    await sleep(100);
  }
  throw new Error('A fixture message did not persist');
}

export async function listMessages(token, roomId) {
  return api('collaboration', `/v1/rooms/${roomId}/messages?limit=50`, {
    headers: { authorization: `Bearer ${token}` },
  });
}

export function uniqueSuffix() {
  return `${Date.now().toString(36).slice(-8)}${Math.random().toString(36).slice(2, 5)}`;
}
