import assert from 'node:assert/strict';
import test from 'node:test';
import { setTimeout as delay } from 'node:timers/promises';
import { api, appEnv, bearer, launchApp, listMessages, loginApi, loginUi, makeFriends, registerApi, services, uniqueSuffix } from './chat-helpers.mjs';
import { createFixtureGroup } from './chat-candidate-fixture.mjs';
import { startCollaborationProxy } from './chat-collaboration-proxy.mjs';
import { startRealtimeProxy } from './chat-realtime-proxy.mjs';

test('packaged sender resolves 100 actual lost ACKs by same-key retry and authoritative status', { timeout: 240000 }, async t => {
  const suffix = uniqueSuffix();
  const username = `status_a_${suffix}`;
  const password = 'Send status local fixture 2026+';
  await registerApi(username, password);
  const peer = await registerApi(`status_b_${suffix}`, password);
  const sender = await loginApi(username, password);
  const receiver = await loginApi(peer.user.username, password);
  await makeFriends(sender.access_token, receiver.access_token, peer.user.id);
  const room = await createFixtureGroup(sender.access_token, `Status ${suffix}`, [peer.user.id]);
  const collaboration = await startCollaborationProxy({ upstream: services.collaboration });
  const realtime = await startRealtimeProxy({ upstream: services.realtime });
  realtime.setDropRoom(room.id);
  const app = await launchApp(appEnv({ SYNCWAVE_COLLABORATION_ENDPOINT: collaboration.url, SYNCWAVE_REALTIME_ENDPOINT: realtime.url }));
  t.after(async () => {
    await app.close().catch(() => {});
    await Promise.all([collaboration.close(), realtime.close()]);
  });
  const page = await app.firstWindow();
  await loginUi(page, username, password);
  await page.locator(`[data-room-id="${room.id}"]`).click();
  await page.getByRole('region', { name: '与群聊的会话' }).getByText('还没有消息', { exact: true }).waitFor();
  const socketDeadline = Date.now() + 15000;
  while (!realtime.wsOpenedAt && Date.now() < socketDeadline) await delay(100);
  assert.ok(realtime.wsOpenedAt, 'sender must connect to the real Gateway before controlled loss');
  // Keep independent calibration from resolving a record before this fault
  // case exercises its explicit retry or status check.
  realtime.setBlockSync(true);
  const box = page.getByLabel('输入消息');
  const expected = [];
  const cases = 100;

  for (let index = 0; index < cases; index += 1) {
    const text = `真实丢确认 ${suffix} ${index}`;
    await box.fill(text);
    const observed = collaboration.dropNextSendAck(room.id);
    await box.press('Enter');
    const accepted = await observed;
    assert.equal(accepted.status, 200, 'only a genuine server acknowledgment is dropped');
    const first = JSON.parse(accepted.body);
    expected.push(first.message_id);
    const pending = page.locator(`[data-client-msg-id="${first.client_msg_id}"]`);
    const unknown = pending.getByText('待确认', { exact: true });
    await unknown.waitFor();

    if (index % 2 === 0) {
      const replay = collaboration.holdNextSend(room.id, 0);
      await pending.getByRole('button', { name: '重试', exact: true }).click();
      const retry = await replay;
      assert.equal(retry.status, 200);
      const next = JSON.parse(retry.body);
      assert.equal(next.client_msg_id, first.client_msg_id);
      assert.equal(next.message_id, first.message_id);
      await pending.getByText('已接受', { exact: true }).waitFor();
    }

    const query = new URLSearchParams({ room_id: room.id, client_msg_id: first.client_msg_id });
    let status;
    for (let attempt = 0; attempt < 36; attempt += 1) {
      status = await api('collaboration', `/v1/messages/send-status?${query}`, { headers: bearer(sender.access_token) });
      if (status.state === 'persisted') break;
      await delay(100);
    }
    assert.equal(status.state, 'persisted');
    assert.equal(status.message_id, first.message_id);
    await pending.getByRole('button', { name: '检查发送结果', exact: true }).click();
    const displayed = page.locator(`[data-message-id="${first.message_id}"]`);
    await displayed.getByText(text, { exact: true }).waitFor();
    assert.equal(await displayed.count(), 1);
    await unknown.waitFor({ state: 'detached' });
  }

  assert.equal(new Set(expected).size, expected.length);
  const history = [];
  let afterSeq = 0;
  for (let page = 0; page < cases; page += 1) {
    const params = new URLSearchParams({ after_seq: String(afterSeq), limit: '50' });
    const result = await api('collaboration', `/v1/rooms/${room.id}/messages?${params}`, { headers: bearer(receiver.access_token) });
    history.push(...result.items);
    if (!result.has_more) break;
    assert.ok(result.next_after_seq > afterSeq);
    afterSeq = result.next_after_seq;
  }
  assert.deepEqual(history.map(message => message.id), expected);
  assert.deepEqual(history.map(message => message.room_seq), Array.from({ length: cases }, (_, index) => index + 1));
  console.log(JSON.stringify({ lostAcks: cases, sameKeyRetries: cases / 2, statusOnly: cases / 2, recoveredAndPersisted: history.length }));
});

test('packaged sender and receiver reconcile actual HTTP acceptance and WS creation in both orders', { timeout: 100000 }, async t => {
  const suffix = uniqueSuffix();
  const senderName = `ordered_a_${suffix}`;
  const receiverName = `ordered_b_${suffix}`;
  const password = 'Packaged ordering fixture 2026+';
  await registerApi(senderName, password);
  const peer = await registerApi(receiverName, password);
  const [sender, receiver] = await Promise.all([loginApi(senderName, password), loginApi(receiverName, password)]);
  await makeFriends(sender.access_token, receiver.access_token, peer.user.id);
  const room = await createFixtureGroup(sender.access_token, `Packaged order ${suffix}`, [peer.user.id]);
  const collaboration = await startCollaborationProxy({ upstream: services.collaboration });
  const realtime = await startRealtimeProxy({ upstream: services.realtime });
  t.after(async () => { await Promise.all([collaboration.close(), realtime.close()]); });

  const senderApp = await launchApp(appEnv({ SYNCWAVE_COLLABORATION_ENDPOINT: collaboration.url, SYNCWAVE_REALTIME_ENDPOINT: realtime.url }));
  t.after(() => senderApp.close().catch(() => {}));
  const receiverApp = await launchApp(appEnv({ SYNCWAVE_REALTIME_ENDPOINT: services.realtimeB }));
  t.after(() => receiverApp.close().catch(() => {}));
  const senderPage = await senderApp.firstWindow();
  const receiverPage = await receiverApp.firstWindow();
  await Promise.all([loginUi(senderPage, senderName, password), loginUi(receiverPage, receiverName, password)]);
  for (const page of [senderPage, receiverPage]) {
    await page.locator(`[data-room-id="${room.id}"]`).click();
    await page.getByRole('region', { name: '与群聊的会话' }).getByText('还没有消息', { exact: true }).waitFor();
    await page.waitForFunction(async () => (await window.syncwave.chat.realtime.connect()).state === 'open', null, { timeout: 15000 });
  }

  const box = senderPage.getByLabel('输入消息');
  const expectedIds = [];
  for (const order of ['ack-created', 'created-ack']) {
    const content = `${suffix} ${order}`;
    const wsGate = order === 'ack-created' ? realtime.gateCreated(room.id, content) : null;
    const ackGate = order === 'created-ack' ? collaboration.gateNextSend(room.id) : null;
    const observedAck = ackGate?.observed ?? collaboration.holdNextSend(room.id, 0);
    try {
      await box.fill(content);
      await box.press('Enter');
      const observed = await observedAck;
      assert.equal(observed.status, 200);
      const accepted = JSON.parse(observed.body);
      const id = accepted.message_id;
      const senderMessage = senderPage.locator(`[data-message-id="${id}"]`);
      const pending = senderPage.locator(`[data-client-msg-id="${accepted.client_msg_id}"]`);
      const receiverMessage = receiverPage.locator(`[data-message-id="${id}"]`);
      const received = receiverMessage.getByText(content, { exact: true }).waitFor({ timeout: 20000 });
      if (wsGate) {
        const [frame] = await Promise.all([wsGate.observed, received]);
        assert.equal(frame.data.message_id, id);
        await pending.getByText('已接受', { exact: true }).waitFor({ timeout: 10000 });
        assert.equal(await senderMessage.count(), 0);
        wsGate.release();
      } else {
        await received;
        await senderMessage.getByText(content, { exact: true }).waitFor({ timeout: 15000 });
        await pending.waitFor({ state: 'detached', timeout: 10000 });
        ackGate.release();
        assert.equal(await ackGate.delivered, true);
        await senderPage.evaluate(() => new Promise(resolve => requestAnimationFrame(() => requestAnimationFrame(resolve))));
      }
      await senderMessage.getByText(content, { exact: true }).waitFor({ timeout: 15000 });
      await pending.waitFor({ state: 'detached', timeout: 10000 });
      assert.equal(await senderMessage.count(), 1);
      assert.equal(await receiverMessage.count(), 1);
      expectedIds.push(id);
      console.log(JSON.stringify({ order, senderRows: 1, receiverRows: 1, pendingRows: 0 }));
    } finally {
      wsGate?.release();
      ackGate?.release();
    }
  }

  const history = await listMessages(receiver.access_token, room.id);
  assert.deepEqual(history.items.map(message => message.id), expectedIds);
  assert.deepEqual(history.items.map(message => message.room_seq), [1, 2]);
});
