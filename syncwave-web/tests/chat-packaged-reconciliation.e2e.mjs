import assert from 'node:assert/strict';
import { randomBytes } from 'node:crypto';
import path from 'node:path';
import test from 'node:test';
import {
  api, appEnv, bearer, createGroup, launchApp, listMessages, loginApi, loginUi, makeFriends, registerApi, services, uniqueSuffix,
} from './chat-helpers.mjs';
import { startCollaborationProxy } from './chat-collaboration-proxy.mjs';
import { startRealtimeProxy } from './chat-realtime-proxy.mjs';
import { permutations } from './chat-wire-fixture.mjs';

async function sendGapMarker(token, roomId, content) {
  return api('collaboration', `/v1/rooms/${roomId}/messages`, {
    method: 'POST', headers: bearer(token), signal: AbortSignal.timeout(5000),
    body: JSON.stringify({ client_msg_id: randomBytes(16).toString('hex'), content_type: 'text/plain', content,
      metadata: { not_offline_push: true } }),
  });
}

async function checkPageGates(gates, messageId) {
  for (const { status, body } of await Promise.all(gates.map(gate => gate.observed))) {
    assert.equal(status, 200);
    assert.ok(JSON.parse(body).items.some(message => message.id === messageId), 'The real response must contain the target message');
  }
}

test('all four real delivery sources reconcile in every order in packaged Electron', { timeout: 600000 }, async t => {
  const orderLimit = Number(process.env.SYNCWAVE_TEST_ORDER_LIMIT ?? 24);
  assert.ok(Number.isInteger(orderLimit) && orderLimit >= 1 && orderLimit <= 24);
  assert.ok(process.env.SYNCWAVE_TEST_EXECUTABLE, 'Use a packaged Windows desktop');
  const packedCandidate = process.env.SYNCWAVE_TEST_RECONCILIATION_PACKED_CANDIDATE === '1';
  if (packedCandidate) {
    assert.equal(orderLimit, 24);
    assert.equal(services.collaboration, 'http://127.0.0.1:39296');
    assert.equal(services.realtime, 'http://127.0.0.1:39297');
    assert.equal(services.realtimeB, 'http://127.0.0.1:39298');
  }
  const suffix = uniqueSuffix();
  const password = 'Packaged four-source ordering 2026+';
  const senderName = `four_a_${suffix}`;
  const receiverName = `four_b_${suffix}`;
  await registerApi(senderName, password);
  const peer = await registerApi(receiverName, password);
  const [sender, receiver] = await Promise.all([loginApi(senderName, password), loginApi(receiverName, password)]);
  await makeFriends(sender.access_token, receiver.access_token, peer.user.id);
  let room;
  for (let attempt = 0; attempt < 40; attempt += 1) {
    const name = packedCandidate ? `Four inputs ${suffix} ${attempt}` : `Four inputs ${suffix}`;
    const candidate = await createGroup(sender.access_token, name, [peer.user.id]);
    if (packedCandidate) {
      let hash = 14695981039346656037n;
      for (const byte of Buffer.from(candidate.id)) hash = BigInt.asUintN(64, (hash ^ BigInt(byte)) * 1099511628211n);
      if (hash % 32n < 16n) continue;
    }
    room = candidate;
    break;
  }
  assert.ok(room, 'reconciliation fixture needs a room owned by the candidate');

  const actors = [];
  for (const [name, endpoint] of [[senderName, services.realtime], [receiverName, services.realtimeB]]) {
    const collaboration = await startCollaborationProxy({ upstream: services.collaboration });
    const realtime = await startRealtimeProxy({ upstream: endpoint });
    const app = await launchApp(appEnv({ SYNCWAVE_COLLABORATION_ENDPOINT: collaboration.url, SYNCWAVE_REALTIME_ENDPOINT: realtime.url }));
    t.after(async () => {
      await app.close().catch(() => {});
      await Promise.all([collaboration.close(), realtime.close()]);
    });
    const page = await app.firstWindow();
    await page.clock.install();
    await loginUi(page, name, password);
    await page.locator(`[data-room-id="${room.id}"]`).click();
    await page.getByRole('region', { name: '与群聊的会话' }).getByText('还没有消息', { exact: true }).waitFor();
    await page.waitForFunction(async () => (await window.syncwave.chat.realtime.connect()).state === 'open', null, { timeout: 15000 });
    actors.push({ page, collaboration, realtime });
  }

  async function verifyVisible(messageId, content) {
    await Promise.all(actors.map(async ({ page }) => {
      const row = page.locator(`[data-message-id="${messageId}"]`);
      await row.getByText(content, { exact: true }).waitFor({ timeout: 12000 });
      assert.equal(await row.count(), 1);
    }));
  }

  const seed = `基线 ${suffix}`;
  const first = await sendGapMarker(sender.access_token, room.id, seed);
  await verifyVisible(first.message_id, seed);
  const expected = [first.message_id];
  const box = actors[0].page.getByLabel('输入消息');
  const orders = permutations(['ack', 'created', 'history', 'sync']).slice(0, orderLimit);

  for (const [index, order] of orders.entries()) {
    const content = `时序消息 ${suffix} ${index}`;
    const nextContent = `触发缺口 ${suffix} ${index}`;
    const ack = actors[0].collaboration.gateNextSend(room.id);
    const frames = actors.map(actor => actor.realtime.gateCreated(room.id, content));
    const gaps = actors.map(actor => actor.collaboration.gateNextGap(room.id));
    const changes = [];
    try {
      await box.fill(content);
      await box.press('Enter');
      const observed = await ack.observed;
      assert.equal(observed.status, 200);
      const accepted = JSON.parse(observed.body);
      const targetId = accepted.message_id;
      for (const frame of await Promise.all(frames.map(gate => gate.observed))) {
        assert.equal(frame.data.message_id, targetId);
      }
      const marker = await sendGapMarker(sender.access_token, room.id, nextContent);
      await checkPageGates(gaps, targetId);

      for (const { collaboration } of actors) changes.push(collaboration.gateNextChanges(room.id));
      // Only the renderer's scheduled calibration is accelerated. HTTP replies,
      // Gateway frames, session tokens and Main transport deadlines are real.
      await Promise.all(actors.map(actor => actor.page.clock.fastForward(37000)));
      await checkPageGates(changes, targetId);

      const pending = actors[0].page.locator(`[data-client-msg-id="${accepted.client_msg_id}"]`);
      const markOfficial = async () => {
        await verifyVisible(targetId, content);
        await pending.waitFor({ state: 'detached', timeout: 10000 });
      };
      let authoritySeen = false;
      for (const source of order) {
        if (source === 'ack') {
          ack.release();
          assert.equal(await ack.delivered, true);
          if (!authoritySeen) {
            await pending.getByText('已接受', { exact: true }).waitFor({ timeout: 10000 });
          }
        } else if (source === 'created') {
          frames.forEach(gate => gate.release());
        } else {
          const pages = source === 'history' ? gaps : changes;
          pages.forEach(gate => gate.release());
          assert.deepEqual(await Promise.all(pages.map(gate => gate.delivered)), [true, true]);
        }
        if (source !== 'ack') authoritySeen = true;
        if (authoritySeen) {
          await markOfficial();
        } else {
          for (const { page } of actors) assert.equal(await page.locator(`[data-message-id="${targetId}"]`).count(), 0);
        }
      }
      await verifyVisible(marker.message_id, nextContent);
      expected.push(targetId, marker.message_id);
      console.log(JSON.stringify({ order, senderRows: 1, receiverRows: 1, pendingRows: 0 }));
    } finally {
      ack.release();
      for (const gate of [...frames, ...gaps, ...changes]) gate.release();
    }
  }
  const history = await listMessages(receiver.access_token, room.id);
  assert.deepEqual(history.items.map(message => message.id), expected);
  assert.deepEqual(history.items.map(message => message.room_seq), expected.map((_, index) => index + 1));
  if (packedCandidate) {
    const evidence = process.env.SYNCWAVE_TEST_RECONCILIATION_EVIDENCE;
    assert.ok(evidence && path.isAbsolute(evidence));
    await Promise.all(actors.map(({ page }, index) => page.screenshot({
      path: path.join(evidence, index === 0 ? 'sender.png' : 'receiver.png'),
      animations: 'disabled',
    })));
  }
  console.log(JSON.stringify({ completedOrders: orders.length, realHistoryRows: history.items.length }));
});
