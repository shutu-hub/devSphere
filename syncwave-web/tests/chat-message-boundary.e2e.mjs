import assert from 'node:assert/strict';
import { randomBytes } from 'node:crypto';
import { readFile } from 'node:fs/promises';
import { setTimeout } from 'node:timers/promises';
import test from 'node:test';
import { MAX_MESSAGE_CONTENT_BYTES, MAX_MESSAGE_WIRE_BYTES } from '../src/shared/lib/bytes.ts';
import { api, appEnv, bearer, launchApp, listMessages, loginApi, loginUi, makeFriends, registerApi, services, uniqueSuffix } from './chat-helpers.mjs';
import { openGatewaySocket, waitForGatewayFrame } from './chat-wire-fixture.mjs';
import { createFixtureGroup, usesPackedCandidate } from './chat-candidate-fixture.mjs';

async function actors(suffix) {
  const fixturePath = process.env.SYNCWAVE_TEST_WIRE_ACTORS;
  if (fixturePath) {
    assert.equal(services.identity, 'http://127.0.0.1:38101');
    assert.equal(services.collaboration, usesPackedCandidate ? 'http://127.0.0.1:39296' : 'http://127.0.0.1:38102');
    const fixture = JSON.parse(await readFile(fixturePath, 'utf8'));
    assert.equal(fixture.identityEndpoint, services.identity);
    assert.equal(fixture.usernames.length, 500);
    assert.equal(new Set(fixture.usernames).size, 500);
    // Measure the history reopen on a recipient whose directory was created for
    // this experiment. Reuse the rest of the load fixture to keep 500 members.
    const recipient = `wireb_${suffix}`;
    await registerApi(recipient, fixture.password);
    const usernames = [fixture.usernames[0], recipient, ...fixture.usernames.slice(2)];
    const logins = [];
    for (let offset = 0; offset < usernames.length; offset += 12) {
      const batch = usernames.slice(offset, offset + 12);
      logins.push(...await Promise.all(batch.map(username => loginApi(username, fixture.password))));
    }
    return { logins, password: fixture.password };
  }
  const password = 'Wire boundary password 2026+';
  const first = `wirea_${suffix}`;
  const second = `wireb_${suffix}`;
  await registerApi(first, password);
  await registerApi(second, password);
  return { logins: await Promise.all([loginApi(first, password), loginApi(second, password)]), password };
}

test('valid escaped 64 KiB content reaches JetStream, v5 client and durable history', { timeout: 90000 }, async t => {
  const suffix = uniqueSuffix();
  const { logins: [sender, member, ...others], password } = await actors(suffix);
  const peers = [member, ...others];
  for (let offset = 0; offset < peers.length; offset += 12) {
    await Promise.all(peers.slice(offset, offset + 12).map(peer => makeFriends(sender.access_token, peer.access_token, peer.user.id)));
  }
  const maxGroup = peers.length === 499;
  if (usesPackedCandidate) assert.ok(maxGroup, 'candidate wire boundary requires all 500 real members');
  const notOfflinePush = process.env.SYNCWAVE_TEST_NOT_OFFLINE_PUSH === '1';
  const room = await createFixtureGroup(sender.access_token, `Wire boundary ${suffix}`, peers.map(peer => peer.user.id));
  const clientId = randomBytes(16).toString('hex');
  const verifyReopen = process.env.SYNCWAVE_TEST_WIRE_REOPEN === '1';
  let page;
  if (process.env.SYNCWAVE_TEST_EXECUTABLE) {
    const app = await launchApp(appEnv({ SYNCWAVE_REALTIME_ENDPOINT: services.realtimeB }));
    t.after(async () => { await app.close().catch(() => {}); });
    page = await app.firstWindow();
    await loginUi(page, member.user.username, password);
    await page.locator(`[data-room-id="${room.id}"]`).click();
    await page.getByRole('region', { name: '与群聊的会话' }).getByText('还没有消息', { exact: true }).waitFor({ timeout: 15000 });
    await page.waitForFunction(async () => (await window.syncwave.chat.realtime.connect()).state === 'open', null, { timeout: 15000 });
    await page.evaluate(expected => {
      window.__wireBoundary = null;
      window.syncwave.chat.realtime.onFrame(event => {
        const frame = JSON.parse(event.frame);
        if (frame.type === 'message.created' && frame.data.client_msg_id === expected) {
          window.__wireBoundary = {
            id: frame.data.message_id,
            bytes: new TextEncoder().encode(event.frame).byteLength,
          };
        }
      });
    }, clientId);
  }
  if (verifyReopen) assert.ok(page, 'Reopening history requires the packaged desktop');
  const socket = await openGatewaySocket(services.realtimeB, member.access_token);
  t.after(() => socket.close());
  const controls = length => '\u0001'.repeat(length);
  const metadata = {
    at_user_id_list: maxGroup ? [sender, ...peers].map(peer => peer.user.id) : [member.user.id],
    at_all: true,
    ...(notOfflinePush ? { not_offline_push: true } : {}),
    attached_info: controls(4096), ex: controls(4096),
    offline_push_info: { title: controls(256), desc: controls(2048), ex: controls(4096),
      ios_push_sound: controls(128), ios_badge_count: 1000000 },
    client_format_version: 2_147_483_647,
  };
  const send = (clientMsgId, content, inputMetadata = metadata) => fetch(`${services.collaboration}/v1/rooms/${room.id}/messages`, {
    method: 'POST', headers: bearer(sender.access_token),
    body: JSON.stringify({ client_msg_id: clientMsgId, content_type: 'text/plain', content, metadata: inputMetadata }),
  });
  const content = controls(MAX_MESSAGE_CONTENT_BYTES);
  const delivered = waitForGatewayFrame(socket, frame => frame.type === 'message.created' && frame.data.client_msg_id === clientId);
  const [accepted, delivery] = await Promise.all([send(clientId, content), delivered]);
  assert.equal(accepted.status, 200);
  const confirmed = await accepted.json();
  assert.equal(delivery.frame.data.message_id, confirmed.message_id);
  assert.equal(delivery.frame.data.content, content);
  assert.deepEqual(delivery.frame.data.metadata.at_user_id_list, metadata.at_user_id_list);
  assert.equal(delivery.frame.data.metadata.client_format_version, metadata.client_format_version);
  assert.ok(delivery.bytes > 256 * 1024 && delivery.bytes <= MAX_MESSAGE_WIRE_BYTES);
  if (page) {
    await page.waitForFunction(id => window.__wireBoundary?.id === id, confirmed.message_id, { timeout: 10000 });
    assert.deepEqual(await page.evaluate(() => window.__wireBoundary), { id: confirmed.message_id, bytes: delivery.bytes });
    await page.locator(`[data-message-id="${confirmed.message_id}"]`).waitFor({ timeout: 10000 });
  }

  async function waitForStatus(clientMsgId) {
    const statusQuery = new URLSearchParams({ room_id: room.id, client_msg_id: clientMsgId });
    for (let attempt = 0; attempt < 40; attempt += 1) {
      const status = await api('collaboration', `/v1/messages/send-status?${statusQuery}`, { headers: bearer(sender.access_token) });
      if (status.state === 'persisted') return status;
      await setTimeout(100);
    }
    throw new Error('The accepted boundary message did not reach persisted status');
  }
  const status = await waitForStatus(clientId);
  assert.equal(status.state, 'persisted');
  const oversize = await send(randomBytes(16).toString('hex'), controls(MAX_MESSAGE_CONTENT_BYTES + 1));
  assert.equal(oversize.status, 400);
  assert.equal((await oversize.json()).error.code, 'invalid_request');
  const oversizeMetadata = await send(randomBytes(16).toString('hex'), content, { ...metadata, attached_info: controls(4097) });
  assert.equal(oversizeMetadata.status, 400);
  assert.equal((await oversizeMetadata.json()).error.code, 'invalid_request');
  const history = await listMessages(member.access_token, room.id);
  assert.equal(history.items.length, 1);
  assert.equal(history.items[0].content, content);
  assert.equal(history.items[0].room_seq, status.room_seq);
  console.log(JSON.stringify({ groupMembers: peers.length + 1, mentions: metadata.at_user_id_list.length,
    inputContentBytes: MAX_MESSAGE_CONTENT_BYTES, receivedFrameBytes: delivery.bytes, notOfflinePush, packaged: Boolean(page) }));

  if (verifyReopen) {
    const expected = [confirmed.message_id];
    for (let index = 0; index < 6; index += 1) {
      const id = randomBytes(16).toString('hex');
      const response = await send(id, content, { ...metadata, not_offline_push: true });
      assert.equal(response.status, 200);
      const following = await waitForStatus(id);
      assert.equal(BigInt(following.room_seq), BigInt(status.room_seq) + BigInt(index + 1),
        'oversize requests must not consume room sequence numbers');
      expected.push(following.message_id);
    }

    async function readPages({ query, next, start, prepend = false }) {
      let cursor = start;
      let ids = [];
      let maxBytes = 0;
      for (let page = 1; page <= expected.length; page += 1) {
        const params = new URLSearchParams({ limit: '50' });
        if (cursor !== undefined) params.set(query, String(cursor));
        const result = await api('collaboration', `/v1/rooms/${room.id}/messages?${params}`, { headers: bearer(member.access_token) });
        const bytes = Buffer.byteLength(JSON.stringify(result));
        assert.ok(bytes <= 2 * 1024 * 1024, `${query} page ${page} sent ${bytes} bytes`);
        maxBytes = Math.max(maxBytes, bytes);
        const pageIds = result.items.map(item => item.id);
        ids = prepend ? [...pageIds, ...ids] : [...ids, ...pageIds];
        if (!result.has_more) return { ids, pages: page, maxBytes };
        assert.ok(result[next] && result[next] !== cursor, `${query} cursor must advance`);
        cursor = result[next];
      }
      throw new Error(`${query} did not finish within its bounded pages`);
    }

    const before = await readPages({ query: 'before_seq', next: 'next_before_seq', prepend: true });
    const after = await readPages({ query: 'after_seq', next: 'next_after_seq', start: 0 });
    const changes = await readPages({ query: 'after_change', next: 'next', start: history.change_token });
    assert.deepEqual(before.ids, expected);
    assert.deepEqual(after.ids, expected);
    assert.deepEqual(changes.ids, expected.slice(1));
    console.log(JSON.stringify({ historyPages: before.pages, historyMaxBytes: before.maxBytes, afterSequencePages: after.pages,
      afterSequenceMaxBytes: after.maxBytes, afterChangePages: changes.pages, afterChangeMaxBytes: changes.maxBytes }));
    await page.reload();
    const login = page.getByRole('heading', { name: '登录', exact: true });
    await login.or(page.getByRole('heading', { name: '消息', exact: true })).first().waitFor({ timeout: 15000 });
    if (await login.isVisible()) await loginUi(page, member.user.username, password);
    await page.locator(`[data-room-id="${room.id}"]`).click({ timeout: 15000 }).catch(async error => {
      const directory = await page.evaluate(() => ({
        visibleRooms: document.querySelectorAll('[data-room-id]').length,
        alerts: Array.from(document.querySelectorAll('[role="alert"]'), element => element.textContent?.slice(0, 120)),
      }));
      throw new Error(`Desktop did not display the room after reload: ${JSON.stringify(directory)}`, { cause: error });
    });
    await page.locator(`[data-message-id="${expected.at(-1)}"]`).waitFor({ timeout: 10000 }).catch(async error => {
      const historyError = await page.getByText('消息不可用', { exact: true }).isVisible();
      throw new Error(`Desktop could not reopen valid persisted history (historyError=${historyError})`, { cause: error });
    });
  }
});
