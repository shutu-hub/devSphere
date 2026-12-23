import assert from 'node:assert/strict';
import { randomBytes } from 'node:crypto';
import test from 'node:test';
import { api, appEnv, bearer, createDirect, launchApp, loginApi, loginUi, makeFriends, registerApi, sendApi, services, uniqueSuffix, waitForPersisted } from './chat-helpers.mjs';

test('packaged chat keeps the same v5 connection through real ephemeral frames', { timeout: 90000 }, async t => {
  const suffix = uniqueSuffix();
  const password = 'Ephemeral transport fixture 2026+';
  const authorName = 'eph_author_' + suffix;
  const recipientName = 'eph_peer_' + suffix;
  await registerApi(authorName, password);
  const peer = await registerApi(recipientName, password);
  const [author, receiver] = await Promise.all([loginApi(authorName, password), loginApi(recipientName, password)]);
  await makeFriends(author.access_token, receiver.access_token, peer.user.id);
  const room = await createDirect(author.access_token, peer.user.id);
  const app = await launchApp(appEnv({ SYNCWAVE_REALTIME_ENDPOINT: services.realtimeB }));
  t.after(() => app.close());
  const page = await app.firstWindow();
  await loginUi(page, recipientName, password);
  await page.locator(`[data-room-id="${room.id}"]`).click();
  await page.waitForFunction(async () => (await window.syncwave.chat.realtime.connect()).state === 'open');
  const opening = await page.evaluate(() => window.syncwave.chat.realtime.connect());
  await page.evaluate(roomId => {
    window.ephemeralTransport = { frames: [], states: [] };
    window.syncwave.chat.realtime.onState(state => window.ephemeralTransport.states.push(state));
    window.syncwave.chat.realtime.onFrame(event => {
      const frame = JSON.parse(event.frame);
      if (frame.data?.room_id === roomId) {
        window.ephemeralTransport.frames.push({ type: frame.type, id: frame.data.message_id, connectionId: event.connectionId });
      }
    });
  }, room.id);

  async function ephemeral(contentType, content, metadata) {
    return api('collaboration', `/v1/rooms/${room.id}/messages`, {
      method: 'POST', headers: bearer(author.access_token),
      body: JSON.stringify({ client_msg_id: randomBytes(16).toString('hex'), content_type: contentType, content, metadata }),
    });
  }

  const typing = await ephemeral('typing', '{}');
  if (process.env.SYNCWAVE_EXPECT_EPHEMERAL_PROTOCOL_ERROR === '1') {
    const recorded = await page.waitForFunction(() => window.ephemeralTransport.states.find(state => state.error?.code === 'protocol_mismatch'));
    const state = await recorded.jsonValue();
    assert.equal(state.closeCode, 1008);
    assert.equal(state.connectionId, opening.connectionId);
    console.log(JSON.stringify({ legacyConnectionClosed: true, code: state.error.code, closeCode: state.closeCode }));
    return;
  }
  const online = await ephemeral('text/plain', 'Ephemeral-only fixture', { is_online_only: true });
  await page.waitForFunction(ids => ids.every(id => window.ephemeralTransport.frames.some(frame =>
    frame.type === 'message.ephemeral' && frame.id === id)), [typing.message_id, online.message_id]);
  const accepted = await sendApi(author.access_token, room.id, 'Durable after ephemeral');
  const persisted = await waitForPersisted(author.access_token, room.id, accepted.client_msg_id);
  assert.equal(persisted.room_seq, 1);
  const log = page.getByRole('log', { name: '消息列表' });
  await log.getByText('Durable after ephemeral', { exact: true }).waitFor();
  assert.equal(await log.getByText('Ephemeral-only fixture', { exact: true }).count(), 0);
  const trace = await page.evaluate(() => window.ephemeralTransport);
  for (const id of [typing.message_id, online.message_id, persisted.message_id]) {
    const messages = trace.frames.filter(frame => frame.id === id);
    assert.equal(messages.length, 1);
    assert.equal(messages[0].connectionId, opening.connectionId);
  }
  assert.ok(trace.states.every(state => state.state === 'open'));
  const ending = await page.evaluate(() => window.syncwave.chat.realtime.connect());
  assert.equal(ending.state, 'open');
  assert.equal(ending.connectionId, opening.connectionId);
  console.log(JSON.stringify({ sameConnection: true, ephemeralFrames: 2, persistedSequence: persisted.room_seq, durableUi: true }));
});
