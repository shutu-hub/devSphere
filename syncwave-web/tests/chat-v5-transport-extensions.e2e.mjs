import assert from 'node:assert/strict';
import { randomBytes } from 'node:crypto';
import test from 'node:test';
import { api, appEnv, bearer, createDirect, launchApp, loginApi, loginUi, makeFriends, registerApi, sendApi, services, uniqueSuffix, waitForPersisted } from './chat-helpers.mjs';

test('packaged chat keeps the connection for durable extension types and stream chunks', { timeout: 90000 }, async t => {
  const suffix = uniqueSuffix();
  const password = 'Final v5 extension transport fixture';
  const names = ['v5_ext_author_', 'v5_ext_peer_'].map(prefix => prefix + suffix);
  await registerApi(names[0], password);
  const peer = await registerApi(names[1], password);
  const [author, recipient] = await Promise.all(names.map(name => loginApi(name, password)));
  await makeFriends(author.access_token, recipient.access_token, peer.user.id);
  const room = await createDirect(author.access_token, peer.user.id);
  const app = await launchApp(appEnv({ SYNCWAVE_REALTIME_ENDPOINT: services.realtimeB }));
  t.after(() => app.close());
  const page = await app.firstWindow();
  await loginUi(page, names[1], password);
  await page.locator(`[data-room-id="${room.id}"]`).click();
  const log = page.getByRole('log', { name: '消息列表' });
  await page.waitForFunction(async () => (await window.syncwave.chat.realtime.connect()).state === 'open');
  const opening = await page.evaluate(() => window.syncwave.chat.realtime.connect());
  await page.evaluate(roomId => {
    window.extensionTrace = { frames: [], states: [] };
    window.syncwave.chat.realtime.onState(state => window.extensionTrace.states.push(state));
    window.syncwave.chat.realtime.onFrame(event => {
      const frame = JSON.parse(event.frame);
      if (frame.data?.room_id === roomId) {
        window.extensionTrace.frames.push({ type: frame.type, id: frame.data.message_id, connectionId: event.connectionId });
      }
    });
  }, room.id);
  const send = (contentType, content) => api('collaboration', `/v1/rooms/${room.id}/messages`, {
    method: 'POST', headers: bearer(author.access_token),
    body: JSON.stringify({ client_msg_id: randomBytes(16).toString('hex'), content_type: contentType, content }),
  });

  const markdown = await send('markdown', '# Synthetic formatting');
  if (process.env.SYNCWAVE_EXPECT_EXTENDED_PROTOCOL_ERROR === '1') {
    const fault = await page.waitForFunction(() => window.extensionTrace.states.find(state => state.error?.code === 'protocol_mismatch'));
    const state = await fault.jsonValue();
    assert.equal(state.connectionId, opening.connectionId);
    assert.equal(state.closeCode, 1008);
    console.log(JSON.stringify({ MarkdownFrameProtocolError: true, closeCode: state.closeCode }));
    return;
  }
  const first = await waitForPersisted(author.access_token, room.id, markdown.client_msg_id);
  assert.equal(first.room_seq, 1);
  await log.getByText('暂不支持的消息', { exact: true }).waitFor();
  const initial = await send('stream', '{"type":"markdown","content":"","packets":[],"end":false}');
  const stream = await waitForPersisted(author.access_token, room.id, initial.client_msg_id);
  assert.equal(stream.room_seq, 2);
  await api('collaboration', `/v1/messages/${stream.message_id}/stream/append`, {
    method: 'POST', headers: bearer(author.access_token),
    body: JSON.stringify({ start_index: 0, packets: ['Synthetic stream chunk'], end: false }),
  });
  await page.waitForFunction(id => window.extensionTrace.frames.some(frame => frame.type === 'stream.chunk' && frame.id === id), stream.message_id);
  const normal = await sendApi(author.access_token, room.id, 'Text after valid extension frames');
  const final = await waitForPersisted(author.access_token, room.id, normal.client_msg_id);
  assert.equal(final.room_seq, 3);
  await log.getByText('Text after valid extension frames', { exact: true }).waitFor();
  assert.equal(await log.getByText('暂不支持的消息', { exact: true }).count(), 2);
  assert.equal(await log.getByText('Synthetic stream chunk', { exact: true }).count(), 0);
  const trace = await page.evaluate(() => window.extensionTrace);
  const selected = trace.frames.filter(frame => [first.message_id, stream.message_id, final.message_id].includes(frame.id));
  assert.deepEqual(selected.map(frame => frame.type), ['message.created', 'message.created', 'stream.chunk', 'message.created']);
  assert.ok(selected.every(frame => frame.connectionId === opening.connectionId));
  assert.ok(trace.states.every(state => state.state === 'open'));
  const end = await page.evaluate(() => window.syncwave.chat.realtime.connect());
  assert.equal(end.state, 'open');
  assert.equal(end.connectionId, opening.connectionId);

  await page.reload();
  const login = page.getByRole('heading', { name: '登录', exact: true });
  await login.or(page.getByRole('heading', { name: '消息', exact: true })).first().waitFor();
  if (await login.isVisible()) await loginUi(page, names[1], password);
  await page.locator(`[data-room-id="${room.id}"]`).click();
  await log.getByText('Text after valid extension frames', { exact: true }).waitFor();
  assert.equal(await log.getByText('暂不支持的消息', { exact: true }).count(), 2);
  console.log(JSON.stringify({ sameConnection: true, unsupportedDisplayedSafely: 2, streamChunks: 1, ordinarySequence: 3, historyReopened: true }));
});
