import assert from 'node:assert/strict';
import { execFile, spawnSync } from 'node:child_process';
import { randomBytes } from 'node:crypto';
import test from 'node:test';
import { setTimeout as delay } from 'node:timers/promises';
import { fileURLToPath } from 'node:url';
import { promisify } from 'node:util';
import WebSocket from 'ws';
import { requestFixtureJetStream } from './chat-native-jetstream.mjs';
import { api, bearer, createDirect, createGroup, loginApi, makeFriends, registerApi, services, uniqueSuffix } from './chat-helpers.mjs';

function postgres(database, sql, id) {
  assert.match(id, /^[1-9][0-9]{0,18}$/);
  const testPsql = process.env.SYNCWAVE_CAPACITY_PSQL;
  assert.ok(testPsql && process.env.PGHOST === '127.0.0.1' && process.env.PGPORT === '38132');
  const result = spawnSync(testPsql, ['-X', '-A', '-t', '-w', '-v', 'ON_ERROR_STOP=1',
    '-d', `syncwave_${database}`, '-c', sql.replaceAll('MESSAGE_ID', id)], {
    env: { ...process.env, PGOPTIONS: '-c default_transaction_read_only=on -c statement_timeout=3000' },
    encoding: 'utf8',
    timeout: 5000,
  });
  assert.equal(result.status, 0, `Fixture SQL failed for ${database}`);
  return result.stdout.trim();
}

async function eventually(read, expected) {
  const expires = Date.now() + 25000;
  let value;
  do {
    value = read();
    if (value === expected) return;
    await delay(125);
  } while (Date.now() < expires);
  assert.equal(value, expected);
}

async function replayFanout(messageId) {
  const setup = process.env.SYNCWAVE_TEST_NATS_SETUP_PASSWORD;
  const publisher = process.env.SYNCWAVE_TEST_NATS_OUTBOX_PASSWORD;
  assert.ok(setup && publisher, 'configure both isolated NATS capabilities');
  const stream = 'SYNCWAVE_NOTIFICATION_FANOUT';
  const shard = Number(postgres('notifications',
    'SELECT shard FROM notification_fanouts WHERE message_id = MESSAGE_ID', messageId));
  assert.ok(Number.isInteger(shard) && shard >= 0 && shard < 16);
  const envelope = JSON.parse(postgres('collaboration',
    `SELECT json_build_object(
         'event_id', id::text, 'event_type', event_type, 'schema_version', schema_version,
         'aggregate_id', aggregate_id::text, 'aggregate_version', aggregate_version,
         'occurred_at', created_at, 'trace_id', trace_id, 'data', payload)
       FROM outbox_events WHERE aggregate_id = MESSAGE_ID AND event_type = 'notification.message_fanout'`, messageId));
  const publish = data => requestFixtureJetStream(38222, publisher,
    'events.notification.fanout.' + shard, data, 'outbox');

  async function consumed(ack) {
    assert.equal(ack.stream, stream, 'a new delivery reached JetStream');
    assert.ok(Number.isSafeInteger(ack.seq) && ack.seq > 0);
    const subject = '$JS.API.CONSUMER.INFO.' + stream + '.notification-fanout-' + shard;
    const expires = Date.now() + 15000;
    while (Date.now() <= expires) {
      const consumer = await requestFixtureJetStream(38222, setup, subject);
      if (consumer.ack_floor?.stream_seq >= ack.seq) return;
      await delay(200);
    }
    throw new Error('The real Notifications consumer did not ACK the replay');
  }

  await consumed(await publish(envelope));
  assert.equal(postgres('notifications',
    'SELECT count(*) FROM notification_fanouts WHERE message_id = MESSAGE_ID', messageId), '1');
  const poisoned = await publish({ ...envelope, data: { ...envelope.data, room_seq: 0 } });
  await consumed(poisoned);
  assert.equal(postgres('notifications',
    `SELECT count(*) FROM notification_dead_letters WHERE source_type = 'fanout'
       AND source_id = MESSAGE_ID AND reason_code = 'fanout_source_invalid'`, String(poisoned.seq)), '1');
}

function waitForFrame(socket, predicate) {
  return new Promise((resolve, reject) => {
    function cleanup() {
      clearTimeout(timeout);
      socket.off('message', onMessage);
      socket.off('close', onClose);
    }
    function onClose() {
      cleanup();
      reject(new Error('Gateway closed before the expected frame'));
    }
    function onMessage(raw) {
      let frame;
      try {
        frame = JSON.parse(raw.toString());
      } catch {
        cleanup();
        reject(new Error('Gateway sent an invalid JSON frame'));
        return;
      }
      if (!predicate(frame)) return;
      cleanup();
      resolve(frame);
    }
    const timeout = setTimeout(() => {
      cleanup();
      reject(new Error('Timed out waiting for the expected Gateway frame'));
    }, 8000);
    socket.on('message', onMessage);
    socket.once('close', onClose);
  });
}

test('committed direct and group messages create one bounded notification source', { timeout: 90000 }, async () => {
  const ownerName = `fanout_owner_${uniqueSuffix()}`;
  const peerName = `fanout_peer_${uniqueSuffix()}`;
  const password = 'Local-notification-fanout-fixture';
  await registerApi(ownerName, password);
  const peer = await registerApi(peerName, password);
  const ownerSession = await loginApi(ownerName, password);
  const peerSession = await loginApi(peerName, password);
  const owner = ownerSession.access_token;
  await makeFriends(owner, peerSession.access_token, peer.user.id);
  const rooms = await Promise.all([
    createDirect(owner, peer.user.id),
    createGroup(owner, `Fanout ${uniqueSuffix()}`, [peer.user.id]),
  ]);

  async function send(roomId, payload) {
    const result = await api('collaboration', `/v1/rooms/${roomId}/messages`, {
      method: 'POST', headers: bearer(owner), body: JSON.stringify(payload),
    });
    assert.match(result.message_id, /^[1-9][0-9]{0,18}$/);
    return result.message_id;
  }

  for (const room of rooms) {
    const payload = {
      client_msg_id: randomBytes(16).toString('hex'),
      content_type: 'text/plain',
      content: 'Synthetic notification fan-out fixture.',
    };
    const messageId = await send(room.id, payload);
    assert.equal(await send(room.id, payload), messageId);
    await eventually(() => postgres('collaboration',
      `SELECT count(*) FROM outbox_events
       WHERE aggregate_id = MESSAGE_ID AND event_type = 'notification.message_fanout'
         AND status = 'published' AND payload ? 'offline_push' AND NOT payload ? 'content'`, messageId), '1');
    await eventually(() => postgres('notifications',
      `SELECT state || ':' || targets || ':' || (offline_push IS NULL)
       FROM notification_fanouts WHERE message_id = MESSAGE_ID`, messageId), 'no_target:0:true');
    assert.equal(postgres('notifications',
      'SELECT count(*) FROM notification_intents WHERE message_id = MESSAGE_ID', messageId), '0');
    if (process.env.SYNCWAVE_TEST_FANOUT_REPLAY === '1') await replayFanout(messageId);

    const localToken = process.env.SYNCWAVE_TEST_FANOUT_COLLABORATION_TOKEN;
    assert.ok(localToken);
    const roomSeq = Number(postgres('collaboration',
      'SELECT room_seq FROM messages WHERE id = MESSAGE_ID', messageId));
    const candidatePath = '/internal/v1/notifications/fanout-candidates';
    const body = JSON.stringify({
      message_id: messageId, room_id: room.id, room_seq: roomSeq, sender_id: ownerSession.user.id,
      room_acl_version: 1, after_user_id: null,
    });
    const denied = await fetch(services.collaboration + candidatePath,
      { method: 'POST', headers: bearer(owner), body });
    assert.ok([401, 403].includes(denied.status));
    const read = data => api('collaboration', candidatePath,
      { method: 'POST', headers: bearer(localToken), body: data });
    assert.deepEqual((await read(body)).user_ids, [peer.user.id]);
    assert.deepEqual((await read(JSON.stringify({ ...JSON.parse(body), after_user_id: peer.user.id }))).user_ids, []);
    assert.deepEqual((await read(JSON.stringify({ ...JSON.parse(body), room_seq: roomSeq + 1 }))).user_ids, []);
    await api('collaboration', `/v1/rooms/${room.id}/messages/${messageId}/recall`,
      { method: 'POST', headers: bearer(owner) });
    await eventually(() => postgres('collaboration',
      'SELECT (recalled_at IS NOT NULL)::text FROM messages WHERE id = MESSAGE_ID', messageId), 'true');
    assert.deepEqual((await read(body)).user_ids, []);

    const optedOut = await send(room.id, { ...payload, client_msg_id: randomBytes(16).toString('hex'),
      metadata: { not_offline_push: true } });
    await eventually(() => postgres('collaboration', 'SELECT count(*) FROM messages WHERE id = MESSAGE_ID', optedOut), '1');
    assert.equal(postgres('collaboration',
      `SELECT count(*) FROM outbox_events WHERE aggregate_id = MESSAGE_ID
       AND event_type = 'notification.message_fanout'`, optedOut), '0');
  }
});

test('current notification eligibility respects cleared, hidden, and blocked conversations', { timeout: 90000 }, async () => {
  const caller = process.env.SYNCWAVE_TEST_FANOUT_COLLABORATION_TOKEN;
  assert.ok(caller);
  assert.equal(services.collaboration, 'http://127.0.0.1:38102');
  const password = 'Local notification visibility fixture';
  const senderName = `fanout_acl_${uniqueSuffix()}`;
  const recipientName = `fanout_visibility_${uniqueSuffix()}`;
  await Promise.all([registerApi(senderName, password), registerApi(recipientName, password)]);
  const [sender, recipient] = await Promise.all([loginApi(senderName, password), loginApi(recipientName, password)]);
  await makeFriends(sender.access_token, recipient.access_token, recipient.user.id);

  for (const [reason, method, pathFor] of [
    ['conversation_cleared', 'POST', id => `/v1/conversations/${id}/clear`],
    ['conversation_hidden', 'DELETE', id => `/v1/conversations/${id}`],
    ['blocked', 'PUT', () => `/v1/contacts/blocks/${sender.user.id}`],
  ]) {
    const room = await createGroup(sender.access_token, `Fanout visibility ${uniqueSuffix()}`, [recipient.user.id]);
    const { message_id: messageId } = await api('collaboration', `/v1/rooms/${room.id}/messages`, {
      method: 'POST', headers: bearer(sender.access_token),
      body: JSON.stringify({
        client_msg_id: randomBytes(16).toString('hex'),
        content_type: 'text/plain', content: 'Synthetic authorization boundary.',
      }),
    });
    await eventually(() => postgres('collaboration', 'SELECT count(*) FROM messages WHERE id = MESSAGE_ID', messageId), '1');
    const sequence = Number(postgres('collaboration', 'SELECT room_seq FROM messages WHERE id = MESSAGE_ID', messageId));
    const candidates = () => api('collaboration', '/internal/v1/notifications/fanout-candidates', {
      method: 'POST', headers: bearer(caller),
      body: JSON.stringify({ message_id: messageId, room_id: room.id, room_seq: sequence,
        sender_id: sender.user.id, room_acl_version: 1, after_user_id: null }),
    });
    const dispatch = () => api('collaboration', '/internal/v1/notifications/push-eligibility', {
      method: 'POST', headers: bearer(caller),
      body: JSON.stringify({ items: [{ intent_id: messageId, message_id: messageId,
        room_id: room.id, room_seq: sequence, target_user_id: recipient.user.id }] }),
    });
    assert.deepEqual((await candidates()).user_ids, [recipient.user.id]);
    assert.equal((await dispatch()).items[0].status, 'eligible');
    await api('collaboration', pathFor(room.id), { method, headers: bearer(recipient.access_token) });
    assert.deepEqual((await candidates()).user_ids, []);
    assert.deepEqual((await dispatch()).items, [{ intent_id: messageId, status: 'ineligible', reason }]);
  }
});

const pageFixture = process.env.SYNCWAVE_TEST_FANOUT_500_ROOM;
if (pageFixture) {
  test('the real 500-member authorization endpoint provides bounded, exhaustive pages', { timeout: 40000 }, async () => {
    assert.equal(services.collaboration, 'http://127.0.0.1:38102');
    const localToken = process.env.SYNCWAVE_TEST_FANOUT_COLLABORATION_TOKEN;
    assert.ok(localToken);
    const source = JSON.parse(postgres('collaboration',
      `SELECT json_build_object(
         'message_id', m.id::text, 'room_id', r.id::text, 'room_seq', m.room_seq,
         'sender_id', m.sender_id::text, 'room_acl_version', r.acl_version)
       FROM rooms r JOIN messages m ON m.room_id = r.id
       WHERE r.id = MESSAGE_ID AND r.name LIKE 'capacity %' AND r.status = 'active'
         AND m.recalled_at IS NULL
       ORDER BY m.room_seq DESC LIMIT 1`, pageFixture));
    const members = JSON.parse(postgres('collaboration',
      `SELECT json_agg(user_id::text ORDER BY user_id) FROM room_members
       WHERE room_id = MESSAGE_ID AND left_at IS NULL`, pageFixture));
    assert.equal(members.length, 500);

    let after = null;
    const actual = [];
    const lengths = [];
    for (let page = 0; page < 5; page += 1) {
      const result = await api('collaboration', '/internal/v1/notifications/fanout-candidates', {
        method: 'POST', headers: bearer(localToken),
        body: JSON.stringify({ ...source, after_user_id: after }),
      });
      assert.ok(result.user_ids.length <= 100);
      lengths.push(result.user_ids.length);
      actual.push(...result.user_ids);
      after = result.user_ids.at(-1);
    }
    assert.deepEqual(lengths, [100, 100, 100, 100, 99]);
    assert.deepEqual(actual, members.filter(userId => userId !== source.sender_id));
  });
}

if (process.env.SYNCWAVE_TEST_FANOUT_PAUSE_WORKER === '1') {
  const fullStream = process.env.SYNCWAVE_TEST_FANOUT_FULL_STREAM === '1';
  const title = fullStream ? 'a full notification stream keeps accepting and delivering IM messages'
    : 'a stopped Notifications worker preserves real online delivery and drains after restart';
  test(title, { timeout: 90000 }, async t => {
    const fixture = process.env.SYNCWAVE_TEST_NATIVE_FIXTURE;
    assert.ok(fixture);
    assert.equal(services.realtimeB, 'http://127.0.0.1:38104');
    assert.equal(services.collaboration, 'http://127.0.0.1:38102');
    const script = fileURLToPath(new URL('./chat-native-notifications.ps1', import.meta.url));
    const run = promisify(execFile);
    const worker = action => run('pwsh', ['-NoProfile', '-File', script, '-FixtureRoot', fixture, '-Action', action],
      { windowsHide: true, timeout: 50000 });
    const stream = 'SYNCWAVE_NOTIFICATION_FANOUT';
    const request = (action, payload) => requestFixtureJetStream(38222, process.env.SYNCWAVE_TEST_NATS_SETUP_PASSWORD,
      '$JS.API.STREAM.' + action + '.' + stream, payload);

    const password = 'Local-notification-fault-fixture';
    const ownerName = `fanout_fault_${uniqueSuffix()}`;
    const peerName = `fanout_wait_${uniqueSuffix()}`;
    await registerApi(ownerName, password);
    const peer = await registerApi(peerName, password);
    const owner = await loginApi(ownerName, password);
    const receiver = await loginApi(peerName, password);
    await makeFriends(owner.access_token, receiver.access_token, peer.user.id);
    const room = await createGroup(owner.access_token, `Fanout service failure ${uniqueSuffix()}`, [peer.user.id]);
    const { ticket } = await api('identity', '/v1/auth/ws-ticket', { method: 'POST', headers: bearer(receiver.access_token) });
    const url = new URL('/ws', services.realtimeB);
    url.protocol = 'ws:';
    url.searchParams.set('ticket', ticket);
    const socket = new WebSocket(url, ['syncwave.ws.v5'], { handshakeTimeout: 5000 });
    socket.on('error', () => {});
    t.after(() => socket.terminate());
    await waitForFrame(socket, frame => frame.type === 'connection.ready' && frame.version === 5);

    let stopped = false;
    let savedConfig;
    async function restoreStream() {
      if (!savedConfig) return;
      const updated = await request('UPDATE', savedConfig);
      assert.equal(updated.config?.max_msgs, savedConfig.max_msgs, 'restore original notification stream limit');
      savedConfig = undefined;
    }
    t.after(async () => {
      try { await restoreStream(); }
      finally { if (stopped) await worker('worker-start'); }
    });
    if (fullStream) {
      assert.ok(process.env.SYNCWAVE_TEST_NATS_SETUP_PASSWORD, 'configure the isolated NATS setup credential');
      const original = await request('INFO');
      assert.equal(original.config?.name, stream);
      assert.equal(original.config.retention, 'workqueue');
      assert.equal(original.config.discard, 'new');
      assert.equal(original.state.messages, 0, 'the isolated notification stream must be empty first');
      savedConfig = original.config;
    }
    await worker('worker-stop');
    stopped = true;
    if (fullStream) {
      const updated = await request('UPDATE', { ...savedConfig, max_msgs: 1 });
      assert.equal(updated.config?.max_msgs, 1);
    }

    const timings = [];
    async function sendAndReceive(stage, text) {
      const clientId = randomBytes(16).toString('hex');
      const receive = waitForFrame(socket, frame => frame.type === 'message.created'
        && frame.data.room_id === room.id && frame.data.client_msg_id === clientId)
        .then(frame => ({ frame, receivedAt: performance.now() }));
      const startedAt = performance.now();
      const send = api('collaboration', `/v1/rooms/${room.id}/messages`, {
        method: 'POST', headers: bearer(owner.access_token),
        body: JSON.stringify({ client_msg_id: clientId, content_type: 'text/plain', content: text }),
      }).then(response => ({ response, acceptedAt: performance.now() }));
      const [{ frame, receivedAt }, { response, acceptedAt }] = await Promise.all([receive, send]);
      assert.equal(frame.data.message_id, response.message_id);
      await eventually(() => postgres('collaboration',
        'SELECT count(*) FROM messages WHERE id = MESSAGE_ID', response.message_id), '1');
      const observed = {
        stage,
        acceptMs: +(acceptedAt - startedAt).toFixed(2),
        onlineMs: +Math.max(0, receivedAt - acceptedAt).toFixed(2),
        durableObservedMs: +(performance.now() - acceptedAt).toFixed(2),
      };
      console.log(JSON.stringify(observed));
      timings.push(observed);
      return response.message_id;
    }
    const messageId = await sendAndReceive('worker_stopped', 'Synthetic worker pause message.');
    await eventually(() => postgres('collaboration',
      `SELECT count(*) FROM outbox_events WHERE aggregate_id = MESSAGE_ID
        AND event_type = 'notification.message_fanout' AND status = 'published'`, messageId), '1');
    assert.equal(postgres('notifications', 'SELECT count(*) FROM notification_fanouts WHERE message_id = MESSAGE_ID', messageId), '0');
    const expected = [messageId];
    if (fullStream) {
      assert.equal((await request('INFO')).state.messages, 1);
      const retainedSource = await sendAndReceive('stream_full', 'Synthetic message while the notification queue is full.');
      await eventually(() => postgres('collaboration',
        `SELECT count(*) FROM outbox_events WHERE aggregate_id = MESSAGE_ID AND status = 'pending'
          AND event_type = 'notification.message_fanout' AND last_error = 'outbox_publish_failed'`, retainedSource), '1');
      assert.equal((await request('INFO')).state.messages, 1);
      expected.push(retainedSource);
      await restoreStream();
    }
    await worker('worker-start');
    for (const expectedId of expected) {
      await eventually(() => postgres('notifications',
        "SELECT count(*) FROM notification_fanouts WHERE message_id = MESSAGE_ID AND state = 'no_target'", expectedId), '1');
    }
    stopped = false;
    for (const { stage, acceptMs, onlineMs, durableObservedMs } of timings) {
      assert.ok(acceptMs < 100, `${stage}: accepting the message exceeded 100 ms`);
      assert.ok(onlineMs <= 2000, `${stage}: online delivery exceeded 2 seconds`);
      assert.ok(durableObservedMs <= 2000, `${stage}: durable history exceeded 2 seconds`);
    }
  });
}

if (process.env.SYNCWAVE_TEST_FANOUT_BATCH_OUTCOMES === '1') {
  test('only source rows with a real PubAck are published in a partially rejected batch', { timeout: 120000 }, async t => {
    const fixture = process.env.SYNCWAVE_TEST_NATIVE_FIXTURE;
    const password = process.env.SYNCWAVE_TEST_NATS_SETUP_PASSWORD;
    assert.ok(fixture && password);
    assert.equal(services.identity, 'http://127.0.0.1:38101');
    assert.equal(services.collaboration, 'http://127.0.0.1:38102');
    const controller = fileURLToPath(new URL('./chat-native-fault-control.ps1', import.meta.url));
    const notifications = fileURLToPath(new URL('./chat-native-notifications.ps1', import.meta.url));
    const run = promisify(execFile);
    const publisherCommand = action => [
      '-NoProfile', '-File', controller, '-FixtureRoot', fixture, '-Role', 'outbox', '-Action', action,
    ];
    const worker = action => run('pwsh', ['-NoProfile', '-File', notifications, '-FixtureRoot', fixture, '-Action', action],
      { windowsHide: true, timeout: 50000 });
    const request = (action, payload) => requestFixtureJetStream(38222, password,
      '$JS.API.STREAM.' + action + '.SYNCWAVE_NOTIFICATION_FANOUT', payload);

    let outboxStopped = false;
    let workerStopped = false;
    let originalConfig;
    async function restoreConfig() {
      if (!originalConfig) return;
      const updated = await request('UPDATE', originalConfig);
      assert.equal(updated.config?.max_msgs, originalConfig.max_msgs);
      originalConfig = undefined;
    }
    t.after(async () => {
      try { await restoreConfig(); }
      finally {
        if (outboxStopped) await worker('outbox-start');
        if (workerStopped) await worker('worker-start');
      }
    });

    const suffix = uniqueSuffix();
    const localPassword = 'Local notification publication batch fixture';
    const owner = `fanout_batch_${suffix}`, peer = `fanout_peer_${suffix}`;
    await Promise.all([registerApi(owner, localPassword), registerApi(peer, localPassword)]);
    const [sender, receiver] = await Promise.all([loginApi(owner, localPassword), loginApi(peer, localPassword)]);
    await makeFriends(sender.access_token, receiver.access_token, receiver.user.id);
    const room = await createGroup(sender.access_token, `Fanout batch ${suffix}`, [receiver.user.id]);
    const original = await request('INFO');
    assert.equal(original.config?.discard, 'new');
    assert.equal(original.config?.retention, 'workqueue');
    assert.equal(original.state?.messages, 0);
    originalConfig = original.config;
    await worker('worker-stop');
    workerStopped = true;
    await run('pwsh', publisherCommand('down'), { windowsHide: true, timeout: 15000 });
    outboxStopped = true;
    const limited = await request('UPDATE', { ...originalConfig, max_msgs: 1 });
    assert.equal(limited.config?.max_msgs, 1);

    const ids = [];
    for (let index = 0; index < 4; index += 1) {
      const { message_id } = await api('collaboration', `/v1/rooms/${room.id}/messages`, {
        method: 'POST', headers: bearer(sender.access_token),
        body: JSON.stringify({
          client_msg_id: randomBytes(16).toString('hex'),
          content_type: 'text/plain', content: 'Synthetic batch publication.',
        }),
      });
      ids.push(message_id);
    }
    const statuses = () => ids.map(id => postgres('collaboration',
      `SELECT status || ':' || coalesce(last_error,'none') FROM outbox_events
       WHERE aggregate_id = MESSAGE_ID AND event_type = 'notification.message_fanout'`, id)).sort().join(',');
    await eventually(statuses, 'pending:none,pending:none,pending:none,pending:none');
    assert.equal((await request('INFO')).state.messages, 0);
    await worker('outbox-start');
    outboxStopped = false;
    await eventually(statuses, 'pending:outbox_publish_failed,pending:outbox_publish_failed,pending:outbox_publish_failed,published:none');
    assert.equal((await request('INFO')).state.messages, 1);

    await restoreConfig();
    await worker('worker-start');
    for (const id of ids) {
      await eventually(() => postgres('notifications',
        "SELECT count(*) FROM notification_fanouts WHERE message_id = MESSAGE_ID AND state = 'no_target'", id), '1');
    }
    assert.equal(statuses(), 'published:none,published:none,published:none,published:none');
    workerStopped = false;
    console.log(JSON.stringify({ batchedSources: ids.length, initiallyPublished: 1, rejectedByFullStream: 3, recovered: ids.length }));
  });
}
