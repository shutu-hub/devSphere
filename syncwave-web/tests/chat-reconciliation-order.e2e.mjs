import assert from 'node:assert/strict';
import { randomBytes } from 'node:crypto';
import test from 'node:test';
import { setTimeout as delay } from 'node:timers/promises';
import {
  applyAfterChangePage, applyAfterSeqPage, applyHistoryPage, applyMessageCreated,
  emptyRoomMessages, messageFromCreated,
} from '../src/features/chat/model/messages.ts';
import {
  applyPendingAck, createPending, createPendingSession, pendingForRoom, reconcilePendingOfficial,
} from '../src/features/chat/model/pending.ts';
import { api, bearer, createGroup, listMessages, loginApi, makeFriends, registerApi, services, uniqueSuffix } from './chat-helpers.mjs';
import { openGatewaySocket, permutations, waitForGatewayFrame } from './chat-wire-fixture.mjs';

async function readRoom(login, roomId, query) {
  const params = new URLSearchParams(query);
  return api('collaboration', `/v1/rooms/${roomId}/messages?${params}`, {
    headers: bearer(login.access_token), signal: AbortSignal.timeout(5000),
  });
}

async function waitForPersisted(sender, roomId, clientMsgId) {
  const params = new URLSearchParams({ room_id: roomId, client_msg_id: clientMsgId });
  for (let attempt = 0; attempt < 50; attempt += 1) {
    const status = await api('collaboration', `/v1/messages/send-status?${params}`, {
      headers: bearer(sender.access_token), signal: AbortSignal.timeout(5000),
    });
    if (status.state === 'persisted') return status;
    assert.notEqual(status.state, 'failed');
    await delay(100);
  }
  throw new Error('The original send did not reach PostgreSQL');
}

test('production room and pending models converge for every order of captured real v5 inputs', { timeout: 90000 }, async t => {
  const suffix = uniqueSuffix();
  const senderName = `orders_a_${suffix}`;
  const receiverName = `orders_b_${suffix}`;
  const password = 'Real protocol order fixture 2026+';
  await registerApi(senderName, password);
  const recipient = await registerApi(receiverName, password);
  const [sender, receiver] = await Promise.all([loginApi(senderName, password), loginApi(receiverName, password)]);
  await makeFriends(sender.access_token, receiver.access_token, recipient.user.id);
  const room = await createGroup(sender.access_token, `Protocol order ${suffix}`, [recipient.user.id]);
  const members = [{ login: sender, gateway: services.realtime }, { login: receiver, gateway: services.realtimeB }];
  const capture = await Promise.all(members.map(async member => {
    const socket = await openGatewaySocket(member.gateway, member.login.access_token);
    t.after(() => socket.close());
    const firstPage = await listMessages(member.login.access_token, room.id);
    assert.equal(firstPage.items.length, 0);
    assert.ok(firstPage.change_token);
    return { ...member, socket, firstPage };
  }));

  const content = `原始协议时序 ${suffix}`;
  const clientMsgId = randomBytes(16).toString('hex');
  const frames = Promise.all(capture.map(member => waitForGatewayFrame(member.socket, frame =>
    frame.type === 'message.created' && frame.data.room_id === room.id && frame.data.client_msg_id === clientMsgId)));
  const sending = api('collaboration', `/v1/rooms/${room.id}/messages`, {
    method: 'POST', headers: bearer(sender.access_token), signal: AbortSignal.timeout(5000),
    body: JSON.stringify({ client_msg_id: clientMsgId, content_type: 'text/plain', content,
      metadata: { not_offline_push: true } }),
  });
  const [ack, deliveries] = await Promise.all([sending, frames]);
  assert.equal(ack.client_msg_id, clientMsgId);
  assert.equal(ack.room_id, room.id);
  assert.equal(Object.hasOwn(ack, 'room_seq'), false);
  const persisted = await waitForPersisted(sender, room.id, clientMsgId);
  assert.equal(persisted.message_id, ack.message_id);
  assert.equal(persisted.room_seq, 1);

  const histories = await Promise.all(capture.map(member => readRoom(member.login, room.id, { after_seq: '0', limit: '50' })));
  for (const page of histories) {
    assert.deepEqual(page.items.map(message => message.id), [ack.message_id]);
    assert.equal(page.items[0].content, content);
    assert.equal(page.items[0].version, 1);
  }
  await api('collaboration', `/v1/rooms/${room.id}/messages/${ack.message_id}/recall`, {
    method: 'POST', headers: bearer(sender.access_token), signal: AbortSignal.timeout(5000),
  });
  const syncPages = await Promise.all(capture.map(member => readRoom(member.login, room.id, {
    after_change: member.firstPage.change_token, limit: '50',
  })));
  for (const page of syncPages) {
    assert.deepEqual(page.items.map(message => message.id), [ack.message_id]);
    assert.equal(page.items[0].version, 2);
    assert.ok(page.items[0].recalled_at);
  }

  const generation = 1;
  const name = { ack: 'ACK', created: 'WS', history: '历史', sync: '变更' };
  for (const side of capture.keys()) {
    const member = capture[side];
    const created = deliveries[side].frame.data;
    assert.equal(created.message_id, ack.message_id);
    assert.equal(created.content, content);
    const orders = permutations(side === 0 ? ['ack', 'created', 'history', 'sync'] : ['created', 'history', 'sync']);
    assert.equal(orders.length, side === 0 ? 24 : 6);
    for (const order of orders) {
      const label = order.map(event => name[event]).join(' → ');
      let state = applyHistoryPage(emptyRoomMessages(), member.firstPage, 'replace');
      let pending = createPendingSession(member.login.user.id, generation);
      if (side === 0) pending = createPending(pending, generation, {
        roomId: room.id, clientMsgId, content, createdAt: ack.created_at,
      });
      let authoritySeen = false;
      let recalled = false;
      for (const event of order) {
        // A repeated delivery of the same real response is allowed but has no additional visible effect.
        for (let delivery = 0; delivery < 2; delivery += 1) {
          if (event === 'ack') {
            pending = applyPendingAck(pending, generation, room.id, clientMsgId,
              { messageId: ack.message_id, createdAt: ack.created_at });
          } else {
            authoritySeen = true;
            let messages;
            if (event === 'created') {
              state = applyMessageCreated(state, created);
              messages = [messageFromCreated(created)];
            } else if (event === 'history') {
              state = applyAfterSeqPage(state, histories[side]);
              messages = histories[side].items;
            } else {
              state = applyAfterChangePage(state, syncPages[side]);
              messages = syncPages[side].items;
              recalled = true;
            }
            for (const message of messages) {
              pending = reconcilePendingOfficial(pending, generation, {
                room_id: message.room_id, client_msg_id: message.client_msg_id,
                sender_id: message.sender_id, message_id: message.id,
              });
            }
          }
          assert.deepEqual(state.orderedIds, authoritySeen ? [ack.message_id] : [], label);
          assert.deepEqual(Object.keys(state.byId), state.orderedIds, label);
          assert.equal(state.contiguousSeq, authoritySeen ? 1 : 0, label);
          const pendingRows = pendingForRoom(pending, room.id);
          assert.equal(pendingRows.length, side === 0 && !authoritySeen ? 1 : 0, label);
          if (pendingRows.length) assert.equal(pendingRows[0].status, 'acked', label);
          const message = state.byId[ack.message_id];
          if (authoritySeen) {
            assert.equal(message.version, recalled ? 2 : 1, label);
            assert.equal(message.content, recalled ? '' : content, label);
            assert.equal(message.sender_id, sender.user.id, label);
            assert.equal(message.client_msg_id, clientMsgId, label);
          }
        }
      }
    }
  }
  console.log(JSON.stringify({ senderOrders: 24, receiverOrders: 6, repeatedEventsEach: 2, recalledVersion: 2 }));
});
