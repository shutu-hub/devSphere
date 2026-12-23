import assert from 'node:assert/strict';
import { randomBytes } from 'node:crypto';
import { mkdir, readFile, writeFile } from 'node:fs/promises';
import path from 'node:path';
import { monitorEventLoopDelay } from 'node:perf_hooks';
import { setTimeout as delay } from 'node:timers/promises';
import WebSocket from 'ws';
import { api, bearer, createDirect, createGroup, loginApi, makeFriends, registerApi, services, uniqueSuffix } from './chat-helpers.mjs';
import { observeRealAgent } from './chat-capacity-agent.mjs';
import { connectPostgresObserver, observeCommits } from './chat-capacity-observer.mjs';
import { issueCapacitySend, openCapacitySender } from './chat-capacity-sender.mjs';
import { passesCapacityPhase } from './chat-capacity-verdict.mjs';

const mode = process.env.SYNCWAVE_CAPACITY_MODE ?? 'hot';
const trials = [[1, 1000], [5, 1000], [10, 1000]];
const reportPath = path.resolve(process.env.SYNCWAVE_CAPACITY_REPORT ?? 'test-results/capacity-v5.json');
const fixturePath = process.env.SYNCWAVE_CAPACITY_FIXTURE;
const notOfflinePush = process.env.SYNCWAVE_CAPACITY_NOT_OFFLINE_PUSH === '1';
const withAgent = process.env.SYNCWAVE_CAPACITY_WITH_AGENT === '1';
const diagnosticRoom = process.env.SYNCWAVE_CAPACITY_DIAGNOSTIC_ROOM;
const diagnosticRateInput = process.env.SYNCWAVE_CAPACITY_DIAGNOSTIC_RATES?.trim();
const diagnosticRates = diagnosticRateInput ? diagnosticRateInput.split(',').map(Number) : [];
const diagnosticGroupSize = Number(process.env.SYNCWAVE_CAPACITY_DIAGNOSTIC_GROUP_SIZE ?? 1);
const separateSender = process.env.SYNCWAVE_CAPACITY_SEPARATE_SENDER === '1';
const traceEndpoints = process.env.SYNCWAVE_CAPACITY_TRACE_ENDPOINTS === '1';
const reuseParsedFrames = process.env.SYNCWAVE_CAPACITY_REUSE_IDENTICAL_FRAMES === '1';
const parsedFrames = reuseParsedFrames ? new Map() : null;
const sockets = new Set();
const byClientId = new Map();
const rooms = new Map();
const startingSequences = new Map();
const orderErrors = [];
const loop = monitorEventLoopDelay({ resolution: 20 });
const report = { mode, notOfflinePush, separateSender, startedAt: new Date().toISOString(), endpoints: services, phases: [] };
let closing = false;
let observerError;
let observersDone = false;

function log(message, details = {}) {
  process.stdout.write(`${new Date().toISOString()} ${message} ${JSON.stringify(details)}\n`);
}

function validateEnvironment() {
  assert.ok(['hot', 'bursts', 'independent'].includes(mode), 'capacity mode must be hot, bursts or independent');
  for (const endpoint of Object.values(services)) {
    const url = new URL(endpoint);
    assert.equal(url.origin, endpoint, 'endpoint must be a loopback origin');
    assert.equal(url.hostname, '127.0.0.1', 'this benchmark uses an isolated loopback fixture');
    assert.ok(Number(url.port) >= 1024 && !['17001', '17002', '17003', '17004', '17005'].includes(url.port),
      'do not seed or benchmark the live services');
  }
  assert.notEqual(services.realtime, services.realtimeB, 'two Gateway origins are required');
  if (withAgent) {
    assert.ok(mode === 'hot' && !notOfflinePush, 'mixed Agent capacity uses the default hot group');
    assert.ok(process.env.SYNCWAVE_TEST_EXECUTABLE && process.env.SYNCWAVE_TEST_AGENT_MODEL
      && process.env.SYNCWAVE_TEST_AGENT_OPENAI_KEY, 'configure the isolated packaged Agent and authorized model');
  }
  if (diagnosticRoom) {
    assert.match(diagnosticRoom, /^[1-9][0-9]{0,18}$/);
    assert.ok(fixturePath && (mode === 'bursts' || (mode === 'hot' && withAgent)),
      'room reuse requires a burst or mixed Agent run and its verified actor fixture');
  }
  if (diagnosticRates.length) {
    assert.equal(mode, 'bursts', 'pacing is only used in the hot-room diagnostic');
    assert.ok(diagnosticRates.every(rate => Number.isSafeInteger(rate) && rate > 0), 'diagnostic rates must be positive integer messages per second');
    report.diagnosticRates = diagnosticRates;
  }
  assert.ok(Number.isInteger(diagnosticGroupSize) && diagnosticGroupSize >= 1 && diagnosticGroupSize <= 32);
  if (diagnosticGroupSize > 1) {
    assert.ok(diagnosticRates.length > 0, 'pulse grouping requires a fixed-rate diagnostic');
    report.diagnosticGroupSize = diagnosticGroupSize;
  }
  if (reuseParsedFrames) {
    assert.ok(mode === 'bursts' && diagnosticRoom && diagnosticRates.length > 0,
      'frame parsing comparison requires a paced isolated hot-room diagnostic');
    report.frameParsing = { reused: 0, parsed: 0 };
  }
}

async function parallel(items, concurrency, work) {
  let next = 0;
  let failed = false;
  const result = new Array(items.length);
  const completed = await Promise.allSettled(Array.from({ length: Math.min(items.length, concurrency) }, async () => {
    while (!failed && next < items.length) {
      const index = next++;
      try { result[index] = await work(items[index], index); }
      catch (error) { failed = true; throw error; }
    }
  }));
  const rejection = completed.find(outcome => outcome.status === 'rejected');
  if (rejection) throw rejection.reason;
  return result;
}

function openedRoom(id, members) {
  const room = { id, members, targets: new Map(members.map((member, index) => [member.user.id, index])) };
  rooms.set(room.id, room);
  startingSequences.set(room.id, 0);
  return room;
}

async function bindStartingSequence(room, sequence) {
  assert.ok(Number.isSafeInteger(sequence) && sequence >= 0);
  const latest = await api('collaboration', `/v1/rooms/${room.id}/messages?limit=1`, {
    headers: bearer(room.members[0].access_token), signal: AbortSignal.timeout(5000),
  });
  assert.equal(latest.items.at(-1)?.room_seq ?? 0, sequence, 'room must begin at a durable boundary');
  startingSequences.set(room.id, sequence);
  for (const member of room.members) member.lastSeq.set(room.id, sequence);
}

async function reuseDiagnosticRoom(postgres, members) {
  const roster = await postgres.query(`SELECT m.user_id, r.last_seq FROM rooms r
    JOIN room_members m ON m.room_id = r.id AND m.left_at IS NULL
    WHERE r.id = ${diagnosticRoom} AND r.name LIKE 'capacity %' AND r.status = 'active'`);
  assert.deepEqual(roster.map(([id]) => id).sort(), members.map(member => member.user.id).sort());
  const sequence = Number(roster[0][1]);
  await bindStartingSequence(openedRoom(diagnosticRoom, members), sequence);
  report.diagnosticRoom = { id: diagnosticRoom, initialSequence: sequence };
}

async function seed(suffix, postgres) {
  const count = mode === 'independent' ? 20 : 500;
  let fixture = null;
  if (fixturePath) {
    try { fixture = JSON.parse(await readFile(fixturePath, 'utf8')); }
    catch (error) { if (error.code !== 'ENOENT') throw error; }
  }
  if (fixture) {
    assert.equal(fixture.identityEndpoint, services.identity, 'actor fixture is bound to its isolated Identity');
    assert.equal(fixture.usernames.length, count, 'actor fixture must contain the complete required membership');
    assert.equal(new Set(fixture.usernames).size, count);
  }
  const password = fixture?.password ?? `${randomBytes(18).toString('hex')}!`;
  const usernames = fixture?.usernames ?? Array.from({ length: count }, (_, index) => `load_${suffix}_${index}`);
  let completed = 0;
  const members = await parallel(usernames, 6, async (username, index) => {
    if (!fixture) await registerApi(username, password);
    const member = await loginApi(username, password);
    if (++completed % 50 === 0 || completed === count) log(fixture ? 'fixture login' : 'registered', { completed, count });
    return { ...member, lastSeq: new Map(), gateway: index % 2 === 0 ? services.realtime : services.realtimeB };
  });
  if (fixturePath && !fixture) {
    // Only isolated synthetic actors. Keep this file outside source and evidence.
    await writeFile(fixturePath, JSON.stringify({ identityEndpoint: services.identity, usernames, password }), { flag: 'wx', mode: 0o600 });
  }
  if (diagnosticRoom) {
    assert.ok(fixture, 'diagnostic room reuse requires the existing isolated actor fixture');
    await reuseDiagnosticRoom(postgres, members);
  } else if (mode !== 'independent') {
    await parallel(members.slice(1), 12, member => makeFriends(members[0].access_token, member.access_token, member.user.id));
    const room = await createGroup(members[0].access_token, `capacity ${suffix}`, members.slice(1).map(member => member.user.id));
    openedRoom(room.id, members);
  } else {
    await parallel(members.filter((_, index) => index % 2 === 0), 5, async (author, index) => {
      const receiver = members[index * 2 + 1];
      await makeFriends(author.access_token, receiver.access_token, receiver.user.id);
      const room = await createDirect(author.access_token, receiver.user.id);
      assert.match(room.id, /^[1-9][0-9]{0,18}$/);
      openedRoom(room.id, [author, receiver]);
    });
    const roomIds = [...rooms.keys()].join(',');
    const rows = await postgres.query(`SELECT id, last_seq FROM rooms WHERE id IN (${roomIds}) AND type = 'direct'`);
    assert.equal(rows.length, rooms.size, 'every direct room exists in the isolated database');
    await parallel(rows, 5, ([roomId, seq]) => bindStartingSequence(rooms.get(roomId), Number(seq)));
  }
  return members;
}

function onDelivery(member, frame) {
  if (frame.type !== 'message.created' || !rooms.has(frame.data?.room_id)) return;
  const room = rooms.get(frame.data.room_id);
  const recipient = room.targets.get(member.user.id);
  const record = byClientId.get(frame.data.client_msg_id);
  if (frame.version !== 5 || !frame.data.metadata || !record || record.room.id !== room.id || recipient === undefined ||
      frame.data.sender_id !== record.sender || frame.data.content_type !== record.contentType) {
    if (orderErrors.length < 20) orderErrors.push({ kind: 'unexpected_frame', room: room.id, seq: frame.data.room_seq });
    return;
  }
  const expected = (member.lastSeq.get(room.id) ?? 0) + 1;
  if (frame.data.room_seq !== expected || record.deliveries[recipient] !== 0 ||
      (record.messageId && record.messageId !== frame.data.message_id)) {
    if (orderErrors.length < 20) orderErrors.push({ kind: 'delivery_order_or_identity', expected, received: frame.data.room_seq });
    return;
  }
  record.messageId = frame.data.message_id;
  member.lastSeq.set(room.id, frame.data.room_seq);
  record.deliveries[recipient] = performance.now();
  record.deliveryCount += 1;
}

function parseObservedFrame(body) {
  const text = body.toString();
  if (!parsedFrames || body.length > 4096) return JSON.parse(text);
  const previous = parsedFrames.get(text);
  if (previous) {
    report.frameParsing.reused += 1;
    return previous;
  }
  const frame = JSON.parse(text);
  report.frameParsing.parsed += 1;
  if (frame?.type === 'message.created') {
    if (parsedFrames.size === 32) parsedFrames.delete(parsedFrames.keys().next().value);
    parsedFrames.set(text, frame);
  }
  return frame;
}

async function connect(member, warm = false) {
  await renewAccess(member);
  const { ticket } = await api('identity', '/v1/auth/ws-ticket', { method: 'POST', headers: bearer(member.access_token) });
  const url = new URL('/ws', member.gateway);
  url.protocol = 'ws:';
  url.searchParams.set('ticket', ticket);
  const socket = new WebSocket(url, ['syncwave.ws.v5'], { handshakeTimeout: 10000, maxPayload: 512 * 1024 });
  sockets.add(socket);
  let ready = false;
  socket.on('error', () => {});
  socket.on('close', code => {
    sockets.delete(socket);
    if (ready && !warm && !closing) {
      report.unexpectedCloses = (report.unexpectedCloses ?? 0) + 1;
      if (orderErrors.length < 20) orderErrors.push({ kind: 'socket_closed', code });
    }
  });
  return new Promise((resolve, reject) => {
    const gateway = url.port;
    const timer = setTimeout(() => {
      socket.terminate();
      reject(new Error(`Gateway ${gateway} did not deliver connection.ready`));
    }, 12000);
    socket.on('message', body => {
      let frame;
      try { frame = parseObservedFrame(body); } catch {
        if (orderErrors.length < 20) orderErrors.push({ kind: 'non_json_frame' });
        return;
      }
      if (!ready) {
        if (frame.type !== 'connection.ready' || frame.version !== 5 || frame.user_id !== member.user.id) return;
        ready = true;
        clearTimeout(timer);
        resolve({ connectionId: frame.connection_id, socket });
        return;
      }
      onDelivery(member, frame);
    });
    socket.once('close', () => {
      clearTimeout(timer);
      if (!ready) reject(new Error(`Gateway ${gateway} closed during ready handshake`));
    });
  });
}

async function warmGateway(member) {
  const failures = [];
  for (let attempt = 0; attempt < 8; attempt += 1) {
    try {
      const connection = await connect(member, true);
      const closed = new Promise(resolve => connection.socket.once('close', resolve));
      connection.socket.terminate();
      await closed;
      return { gateway: member.gateway, failures };
    } catch (error) {
      failures.push(error.message);
      await delay(450);
    }
  }
  throw new Error(`Gateway setup did not recover at ${member.gateway}: ${failures.at(-1)}`);
}

async function renewAccess(member, remainingMs = 90_000) {
  if (Date.parse(member.access_expires_at) - Date.now() > remainingMs) return;
  member.renewal ??= api('identity', '/v1/auth/refresh', {
    method: 'POST', headers: { 'content-type': 'application/json' }, signal: AbortSignal.timeout(6000),
    body: JSON.stringify({ refresh_token: member.refresh_token }),
  }).then(result => {
    assert.equal(typeof result.access_token, 'string');
    assert.equal(typeof result.refresh_token, 'string');
    assert.ok(Date.parse(result.access_expires_at) > Date.now());
    member.access_token = result.access_token;
    member.refresh_token = result.refresh_token;
    member.access_expires_at = result.access_expires_at;
    report.accessRefreshes = (report.accessRefreshes ?? 0) + 1;
  }).finally(() => { member.renewal = null; });
  await member.renewal;
}

function trackSend(room, member, records, contentType) {
  const clientId = randomBytes(16).toString('hex');
  const record = { clientId, room, sender: member.user.id, contentType,
    deliveries: new Float32Array(room.targets.size), deliveryCount: 0 };
  records.push(record);
  byClientId.set(clientId, record);
  return record;
}

function sendRequest(record, member, content = 'syncwave capacity sample') {
  return {
    url: `${services.collaboration}/v1/rooms/${record.room.id}/messages`,
    token: member.access_token,
    body: {
      client_msg_id: record.clientId, content_type: record.contentType, content,
      ...(notOfflinePush ? { metadata: { not_offline_push: true } } : {}),
    },
  };
}

function receiveAcceptance(record, result) {
  if (result.error) {
    record.error = result.error;
  } else if (result.roomId !== record.room.id || (record.messageId && record.messageId !== result.messageId)) {
    record.error = 'invalid_accepted_ack';
  } else {
    record.started = result.startedAt - performance.timeOrigin;
    record.messageId = result.messageId;
    record.accepted = result.elapsed;
    record.headersMs = result.headersMs;
    record.httpTrace = result.httpTrace;
  }
}

async function send(room, member, records, contentType = 'text/plain', content) {
  const record = trackSend(room, member, records, contentType);
  try { await renewAccess(member); }
  catch { record.error = 'access_refresh_failed'; return record; }
  const request = sendRequest(record, member, content);
  if (traceEndpoints) record.senderEnqueued = performance.now();
  receiveAcceptance(record, await (sendWorker ? sendWorker.send(request) : issueCapacitySend(request)));
  return record;
}

function observe(record) {
  const from = byClientId.get(record.clientId);
  if (!from || from.room.id !== record.roomId || from.sender !== record.senderId || from.contentType !== record.contentType ||
      (from.messageId && from.messageId !== record.messageId)) {
    if (orderErrors.length < 20) orderErrors.push({ kind: 'persisted_identity', seq: record.seq });
    return;
  }
  from.messageId = record.messageId;
  from.committed = record.observedAt;
}

function percentiles(values) {
  if (values.length === 0) return null;
  values.sort((left, right) => left - right);
  return Object.fromEntries([50, 95, 99].map(p => [`p${p}`, +values[Math.ceil(values.length * p / 100) - 1].toFixed(2)]));
}

function receiverPercentiles(records) {
  // Ceiling to milliseconds bounds rounding error and avoids a giant sorted
  // array of per-recipient observations for the 500 x 30,000 soak.
  const buckets = new Map();
  let count = 0;
  for (const record of records) {
    for (const arrival of record.deliveries) {
      if (arrival <= 0) continue;
      const ms = Math.ceil(Math.max(0, arrival - record.started - record.accepted));
      buckets.set(ms, (buckets.get(ms) ?? 0) + 1);
      count += 1;
    }
  }
  const result = { samples: count };
  let cumulative = 0;
  for (const [ms, n] of [...buckets].sort(([a], [b]) => a - b)) {
    cumulative += n;
    for (const p of [50, 95, 99]) {
      if (result[`p${p}`] === undefined && cumulative >= count * p / 100) result[`p${p}`] = ms;
    }
  }
  return result;
}

async function drain(records, deadlineMs = 30000) {
  const deadline = performance.now() + deadlineMs;
  while (performance.now() < deadline && !observerError) {
    if (records.every(record => record.error || (record.committed !== undefined && record.deliveryCount === record.deliveries.length))) break;
    await delay(100);
  }
}

function summarize(label, records, submittedMs, extra = {}) {
  const accepted = records.filter(record => record.accepted !== undefined);
  const settled = accepted.filter(record => record.committed !== undefined);
  const fullyDelivered = accepted.filter(record => record.deliveryCount === record.deliveries.length);
  const errors = {};
  for (const record of records) if (record.error) errors[record.error] = (errors[record.error] ?? 0) + 1;
  return {
    phase: label, attempted: records.length, accepted: accepted.length, persisted: settled.length,
    fullyDelivered: fullyDelivered.length, recipientsExpected: accepted.reduce((sum, item) => sum + item.deliveries.length, 0),
    recipientsObserved: accepted.reduce((sum, item) => sum + item.deliveryCount, 0), failedButPersisted: records.filter(r => r.error && r.committed !== undefined).length,
    errors, acceptedPerSecond: +(accepted.length * 1000 / submittedMs).toFixed(2), windowMs: Math.round(submittedMs),
    acceptMs: percentiles(accepted.map(item => item.accepted)),
    durableObservedMs: percentiles(settled.map(item => Math.max(0, item.committed - item.started - item.accepted))),
    onlineTailMs: percentiles(fullyDelivered.map(item => Math.max(0, Math.max(...item.deliveries) - item.started - item.accepted))),
    onlineEachMs: receiverPercentiles(accepted), observerLoopP99Ms: +(loop.percentile(99) / 1e6).toFixed(2), ...extra,
  };
}

function endpointTimings(records, start) {
  const sinceStart = observed => observed === undefined ? null : +(observed - start).toFixed(2);
  const senderClock = (record, elapsed) => sinceStart(elapsed === undefined ? undefined : record.started + elapsed);
  return {
    windowStartedAt: new Date(performance.timeOrigin + start).toISOString(),
    messages: records.map(record => {
      let gatewayA;
      let gatewayB;
      for (const [index, arrival] of record.deliveries.entries()) {
        if (!arrival) continue;
        if (record.room.members[index].gateway === services.realtime) {
          gatewayA = Math.max(gatewayA ?? 0, arrival);
        } else {
          gatewayB = Math.max(gatewayB ?? 0, arrival);
        }
      }
      return {
        messageId: record.messageId ?? null,
        ...(record.scheduled === undefined ? {} : { scheduledAtMs: sinceStart(record.scheduled) }),
        senderEnqueuedAtMs: sinceStart(record.senderEnqueued),
        startedAtMs: sinceStart(record.started),
        transportRequestCreatedAtMs: senderClock(record, record.httpTrace?.createdMs),
        transportSendHeadersAtMs: senderClock(record, record.httpTrace?.sentMs),
        transportResponseHeadersAtMs: senderClock(record, record.httpTrace?.receivedMs),
        responseHeadersObservedAtMs: senderClock(record, record.headersMs),
        acceptedAtMs: senderClock(record, record.accepted),
        persistedObservedAtMs: sinceStart(record.committed),
        gatewayALastObservedAtMs: sinceStart(gatewayA),
        gatewayBLastObservedAtMs: sinceStart(gatewayB),
        delivered: record.deliveryCount,
        error: record.error ?? null,
      };
    }),
  };
}

async function upload(member, png) {
  await renewAccess(member);
  const response = await fetch(`${services.files}/v1/files`, {
    method: 'POST', signal: AbortSignal.timeout(15000), body: png,
    headers: { authorization: `Bearer ${member.access_token}`, 'x-syncwave-filename': 'capacity.png', 'x-syncwave-purpose': 'message' },
  });
  const body = await response.json().catch(() => null);
  if (response.status !== 201) {
    const reported = body?.error?.code;
    const code = typeof reported === 'string' && /^[a-z0-9_]{1,80}$/.test(reported) ? reported : 'upload_failed';
    throw new Error(`Files upload ${response.status} ${JSON.stringify({ error: { code } })}`);
  }
  assert.match(body?.id ?? '', /^[1-9][0-9]{0,18}$/, 'Files must return the accepted object identity');
  return body.id;
}

async function steadyPhase(lanes, concurrency, count, label, targetRate) {
  const records = [];
  const slotLateness = [];
  loop.reset();
  let start = performance.now();
  let submitted;
  const lanesInUse = lanes.slice(0, concurrency);
  if (targetRate && sendWorker) {
    await Promise.all(lanesInUse.map(({ member }) => renewAccess(member)));
    const requests = Array.from({ length: count }, (_, index) => {
      const { room, member, fileId } = lanesInUse[index % concurrency];
      const record = trackSend(room, member, records, fileId ? 'image' : 'text/plain');
      return sendRequest(record, member, fileId ? JSON.stringify({ file_id: fileId }) : undefined);
    });
    const batch = await sendWorker.sendPaced(requests, { concurrency, rate: targetRate, groupSize: diagnosticGroupSize });
    start = batch.startedAt - performance.timeOrigin;
    submitted = batch.submittedMs;
    assert.equal(batch.results.length, records.length);
    for (const [index, result] of batch.results.entries()) {
      const record = records[index];
      record.scheduled = start + Math.floor(index / diagnosticGroupSize) * diagnosticGroupSize * 1000 / targetRate;
      slotLateness.push(result.slotLatenessMs);
      receiveAcceptance(record, result);
    }
    report.pacedSenderClock = 'worker';
  } else {
    await Promise.all(lanesInUse.map(async ({ room, member, fileId }, lane) => {
      for (let index = lane; index < count; index += concurrency) {
        if (targetRate) {
          const groupedSlot = Math.floor(index / diagnosticGroupSize) * diagnosticGroupSize;
          const dueAt = start + groupedSlot * 1000 / targetRate;
          const waitMs = dueAt - performance.now();
          if (waitMs > 0) await delay(waitMs);
          slotLateness.push(Math.max(0, performance.now() - dueAt));
        }
        await send(room, member, records, fileId ? 'image' : 'text/plain',
          fileId ? JSON.stringify({ file_id: fileId }) : undefined);
      }
    }));
    submitted = performance.now() - start;
  }
  await drain(records);
  if (traceEndpoints && label.startsWith('B')) {
    report.endpointTimings ??= {};
    report.endpointTimings[label] = endpointTimings(records, start);
  }
  const result = summarize(label, records, submitted, {
    concurrency,
    ...(targetRate ? { targetMessagesPerSecond: targetRate, schedulerLatenessMs: percentiles(slotLateness) } : {}),
  });
  log(label, result);
  return result;
}

async function auxiliaryTraffic(room, member, png, started, stopAt, media, counters) {
  function failure(operation, error) {
    const http = / (\d{3}) \{"error":\{"code":"([a-z0-9_]+)"/.exec(error.message);
    const reason = http ? http[1] + ':' + http[2]
      : ['TimeoutError', 'AbortError', 'AssertionError'].includes(error.name) ? error.name : 'request_failed';
    const code = operation + ':' + reason;
    counters.failures += 1;
    counters.errors[code] = (counters.errors[code] ?? 0) + 1;
    log('soak auxiliary failure', { code });
  }
  let nextMedia = 0;
  while (performance.now() < stopAt) {
    for (const [method, suffix, body] of [
      ['GET', `/v1/rooms/${room.id}/messages?limit=20`, undefined],
      ['PUT', `/v1/conversations/${room.id}/read`, { target: 'all' }],
    ]) {
      if (performance.now() >= stopAt) break;
      try {
        await renewAccess(member);
        await api('collaboration', suffix, { method, headers: bearer(member.access_token), signal: AbortSignal.timeout(6000),
          body: body ? JSON.stringify(body) : undefined });
        counters[method] += 1;
        if (performance.now() < stopAt) counters.inWindow[method] += 1;
      } catch (error) { failure(method === 'GET' ? 'history' : 'read', error); }
    }
    const elapsed = performance.now();
    if (elapsed < stopAt && elapsed - started >= nextMedia) {
      nextMedia += 30000;
      try {
        const id = await upload(member, png);
        const result = await send(room, member, media, 'image', JSON.stringify({ file_id: id }));
        if (result.accepted !== undefined && performance.now() < stopAt) counters.inWindow.media += 1;
      } catch (error) { failure('media', error); }
    }
    await delay(Math.min(5000, Math.max(0, stopAt - performance.now())));
  }
}

async function soak(room, png) {
  const records = [];
  const media = [];
  const samples = [];
  const auxiliary = { GET: 0, PUT: 0, inWindow: { GET: 0, PUT: 0, media: 0 }, failures: 0, errors: {}, agentIncluded: false };
  const concurrency = 50;
  const interval = 1000;
  const duration = 600000;
  const senders = room.members.slice(0, concurrency);
  let requests;
  if (sendWorker) {
    await parallel(senders, 5, member => renewAccess(member, duration + 90_000));
    for (const member of senders) {
      assert.ok(Date.parse(member.access_expires_at) - Date.now() > duration + 1000,
        'each pacing lane needs a real token valid through the measured window');
    }
    requests = Array.from({ length: duration / interval * concurrency }, (_, index) => {
      const member = senders[index % concurrency];
      return sendRequest(trackSend(room, member, records, 'text/plain'), member);
    });
  }
  let skippedSlots = 0;
  let attempted = 0;
  let scheduling;
  loop.reset();
  const start = performance.now() + (requests ? 1000 : 0);
  const stopAt = start + duration;
  const startedAt = performance.timeOrigin + start;
  if (requests) {
    scheduling = sendWorker.sendPaced(requests, {
      concurrency, rate: concurrency, groupSize: 1, startAt: startedAt, windowMs: duration,
      onResult(index, result) {
        const record = records[index];
        record.attempted = true;
        attempted += 1;
        receiveAcceptance(record, result);
      },
    });
    // Join this promise with the auxiliary work once the shared window begins.
    void scheduling.catch(() => {});
    await delay(Math.max(0, start - performance.now()));
  }
  const observedAgent = withAgent
    ? observeRealAgent(reportPath, startedAt, startedAt + duration).catch(() => ({
      passed: false, reason: 'agent_fixture_failed',
    }))
    : null;
  const sample = setInterval(() => {
    const elapsed = performance.now() - start;
    const memory = process.memoryUsage();
    const observed = { elapsedMs: Math.round(elapsed), sockets: sockets.size, attempted: requests ? attempted : records.length,
      outstandingPersistence: records.filter(r => r.accepted !== undefined && r.committed === undefined).length,
      outstandingDelivery: records.filter(r => r.accepted !== undefined && r.deliveryCount < r.deliveries.length).length,
      rss: memory.rss, eventLoopP99Ms: +(loop.percentile(99) / 1e6).toFixed(2) };
    samples.push(observed);
    log('soak window', observed);
  }, 15000);
  try {
    await Promise.all([
      auxiliaryTraffic(room, room.members[concurrency], png, start, stopAt, media, auxiliary),
      ...(scheduling ? [scheduling] : senders.map(async (member, lane) => {
        let due = start + lane * interval / concurrency;
        while (due < stopAt) {
          const waiting = due - performance.now();
          if (waiting > 0) await delay(waiting);
          if (performance.now() >= stopAt) break;
          await send(room, member, records);
          due += interval;
          const behind = Math.max(0, Math.floor((performance.now() - due) / interval));
          skippedSlots += behind;
          due += behind * interval;
        }
      })),
    ]);
  } finally {
    clearInterval(sample);
  }
  const sentRecords = requests ? records.filter(record => record.attempted) : records;
  let senderClock;
  if (scheduling) {
    const batch = await scheduling;
    skippedSlots = batch.skippedSlots;
    assert.equal(sentRecords.length + skippedSlots, requests.length);
    const lateness = batch.results.filter(Boolean).map(result => result.slotLatenessMs);
    senderClock = { clock: 'worker', latenessMs: percentiles(lateness),
      maxLatenessMs: Math.max(0, ...lateness), missedSlots: batch.missedSlots };
  }
  await drain([...sentRecords, ...media]);
  const agent = await observedAgent;
  auxiliary.agentIncluded = agent?.passed === true;
  const result = summarize('S-hot', sentRecords, duration, { concurrency, targetTextPerSecond: 50, skippedSlots, samples, auxiliary,
    windowStartedAt: new Date(startedAt).toISOString(), windowEndedAt: new Date(startedAt + duration).toISOString(),
    senderClock, agent, files: summarize('S-media', media, duration) });
  log('S-hot complete', { ...result, samples: samples.length });
  return result;
}

validateEnvironment();
const postgres = connectPostgresObserver();
const sendWorker = separateSender ? openCapacitySender() : null;
let observer;
loop.enable();
try {
  await postgres.query('SELECT 1');
  const members = await seed(uniqueSuffix(), postgres);
  assert.equal(new Set(members.map(member => member.user.id)).size, members.length, 'each online device must belong to a distinct account');
  report.gatewayWarmup = await Promise.all([warmGateway(members[0]), warmGateway(members[1])]);
  const connections = await parallel(members, 20, member => connect(member));
  assert.equal(new Set(connections.map(connection => connection.connectionId)).size, members.length);
  assert.equal(sockets.size, members.length);
  report.ready = { total: sockets.size, onA: members.filter(member => member.gateway === services.realtime).length };
  log('ready sockets', report.ready);
  report.startingSequences = Object.fromEntries(startingSequences);
  observer = observeCommits(postgres, [...rooms.keys()], observe, () => observersDone, startingSequences)
    .catch(error => { observerError = error.message; });
  const png = await readFile(new URL('../../syncwave-rust/deploy/sticker-packs/fluent-v1/fluent-everyday/party_popper.png', import.meta.url));
  if (mode !== 'independent') {
    const room = [...rooms.values()][0];
    const lanes = members.slice(0, 10).map(member => ({ room, member }));
    if (diagnosticRates.length) {
      for (const rate of diagnosticRates) {
        report.phases.push(await steadyPhase(lanes, 10, 1000, `B-paced-${rate}`, rate));
      }
    } else {
      for (const [concurrency, count] of trials) report.phases.push(await steadyPhase(lanes, concurrency, count, `B${concurrency}`));
    }
    if (mode === 'hot') report.phases.push(await soak(room, png));
  } else {
    const lanes = [...rooms.values()].map(room => ({ room, member: room.members[0] }));
    for (const [concurrency, count] of trials) report.phases.push(await steadyPhase(lanes, concurrency, count, `A${concurrency}`));
    const files = await parallel(lanes, 5, async lane => ({ ...lane, fileId: await upload(lane.member, png) }));
    for (const [concurrency, count] of trials) report.phases.push(await steadyPhase(files, concurrency, count, `F${concurrency}`));
  }
} catch (error) {
  report.error = error.message;
  log('capacity stopped', { error: report.error });
} finally {
  observersDone = true;
  await observer;
  closing = true;
  for (const socket of sockets) socket.terminate();
  await sendWorker?.close();
  postgres.close();
  loop.disable();
  report.observerError = observerError;
  report.orderErrors = orderErrors;
  report.finishedAt = new Date().toISOString();
  await mkdir(path.dirname(reportPath), { recursive: true });
  await writeFile(reportPath, `${JSON.stringify(report, null, 2)}\n`);
}
const budgets = report.phases.length > 0 && report.phases.every(passesCapacityPhase);
if (report.error || observerError || orderErrors.length || !budgets) process.exitCode = 1;
