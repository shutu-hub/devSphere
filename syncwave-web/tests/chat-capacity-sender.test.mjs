import assert from 'node:assert/strict';
import { once } from 'node:events';
import { createServer } from 'node:http';
import test from 'node:test';

test('the same request is traced through transport and ACK in both sender modes', async () => {
  process.env.SYNCWAVE_CAPACITY_TRACE_ENDPOINTS = '1';
  const { issueCapacitySend, openCapacitySender } = await import('./chat-capacity-sender.mjs');
  const server = createServer(async (request, reply) => {
    const input = [];
    for await (const chunk of request) input.push(chunk);
    const body = JSON.parse(Buffer.concat(input));
    setTimeout(() => {
      reply.writeHead(200, { 'content-type': 'application/json' });
      reply.flushHeaders();
      setTimeout(() => reply.end(JSON.stringify({
        client_msg_id: body.client_msg_id, message_id: '3', room_id: '4',
      })), 40);
    }, body.client_msg_id.endsWith('-slow') ? 100 : 20);
  });
  server.listen(0, '127.0.0.1');
  await once(server, 'listening');
  const sender = openCapacitySender();
  try {
    for (const [name, send] of [['inline', issueCapacitySend], ['worker', sender.send]]) {
      const payload = label => ({
        url: 'http://127.0.0.1:' + server.address().port,
        token: 'fixture', body: { client_msg_id: name + '-' + label },
      });
      const [slow, fast] = await Promise.all([send(payload('slow')), send(payload('fast'))]);
      for (const result of [slow, fast]) {
        assert.equal(result.messageId, '3');
        const { createdMs, sentMs, receivedMs } = result.httpTrace;
        assert.ok(createdMs >= 0 && sentMs >= createdMs);
        assert.ok(receivedMs > sentMs && result.headersMs >= receivedMs);
        assert.ok(result.elapsed - result.headersMs > 20);
      }
      assert.ok((slow.httpTrace.receivedMs - slow.httpTrace.sentMs) -
        (fast.httpTrace.receivedMs - fast.httpTrace.sentMs) > 45);
    }
  } finally {
    await sender.close();
    await new Promise(resolve => server.close(resolve));
  }
});

test('paced sender owns the slot clock and caps in-flight requests per lane', async () => {
  const { openCapacitySender } = await import('./chat-capacity-sender.mjs');
  let inFlight = 0;
  let peak = 0;
  const server = createServer(async (request, response) => {
    const input = [];
    for await (const chunk of request) input.push(chunk);
    const body = JSON.parse(Buffer.concat(input));
    inFlight += 1;
    peak = Math.max(peak, inFlight);
    setTimeout(() => {
      inFlight -= 1;
      response.writeHead(200, { 'content-type': 'application/json' });
      response.end(JSON.stringify({ client_msg_id: body.client_msg_id, message_id: body.client_msg_id, room_id: 'room' }));
    }, 40);
  });
  server.listen(0, '127.0.0.1');
  await once(server, 'listening');
  const sender = openCapacitySender();
  try {
    const requests = Array.from({ length: 8 }, (_, index) => ({
      url: `http://127.0.0.1:${server.address().port}`,
      token: 'fixture', body: { client_msg_id: `paced-${index}` },
    }));
    const result = await sender.sendPaced(requests, { concurrency: 2, rate: 100, groupSize: 2 });
    assert.equal(peak, 2);
    assert.equal(result.results.length, requests.length);
    for (const [index, reply] of result.results.entries()) {
      const slotOffset = Math.floor(index / 2) * 20;
      assert.equal(reply.messageId, requests[index].body.client_msg_id);
      assert.ok(reply.startedAt >= result.startedAt + slotOffset - 1);
      assert.ok(reply.slotLatenessMs >= 0);
      assert.ok(reply.startedAt + reply.elapsed <= result.startedAt + result.submittedMs + 1);
    }
  } finally {
    await sender.close();
    await new Promise(resolve => server.close(resolve));
  }
});

test('fixed-window sends keep their own clock and never fill expired slots', async () => {
  const { openCapacitySender } = await import('./chat-capacity-sender.mjs');
  const server = createServer(async (request, reply) => {
    const chunks = [];
    for await (const chunk of request) chunks.push(chunk);
    const { client_msg_id: id } = JSON.parse(Buffer.concat(chunks));
    reply.writeHead(200, { 'content-type': 'application/json' });
    reply.end(JSON.stringify({ client_msg_id: id, message_id: id, room_id: 'room' }));
  });
  server.listen(0, '127.0.0.1');
  await once(server, 'listening');
  const sender = openCapacitySender();
  const request = id => ({ url: `http://127.0.0.1:${server.address().port}`,
    token: 'fixture', body: { client_msg_id: id } });
  try {
    assert.equal((await sender.send(request('warm'))).messageId, 'warm');
    const startAt = performance.timeOrigin + performance.now() + 100;
    const progress = [];
    const work = sender.sendPaced(Array.from({ length: 4 }, (_, i) => request(`slot-${i}`)), {
      concurrency: 4, rate: 50, groupSize: 1, startAt, windowMs: 600,
      onResult: (index, result) => progress.push([index, result.messageId]),
    });
    Atomics.wait(new Int32Array(new SharedArrayBuffer(4)), 0, 0, 400);
    const observerResumedAt = performance.timeOrigin + performance.now();
    const batch = await work;
    assert.equal(batch.skippedSlots, 0);
    assert.deepEqual(progress.sort((a, b) => a[0] - b[0]), [[0, 'slot-0'], [1, 'slot-1'], [2, 'slot-2'], [3, 'slot-3']]);
    assert.ok(batch.results.every(({ startedAt }) => startedAt >= startAt && startedAt < observerResumedAt));
    const missed = await sender.sendPaced([request('expired')], {
      concurrency: 1, rate: 50, groupSize: 1, startAt: startAt - 1000, windowMs: 100,
    });
    assert.equal(missed.skippedSlots, 1);
    assert.equal(missed.results[0], undefined);
    assert.equal(missed.missedSlots[0].index, 0);
    assert.equal(missed.missedSlots[0].previous, undefined);
    assert.ok(missed.missedSlots[0].observedMs >= missed.missedSlots[0].expiresMs);
  } finally {
    await sender.close();
    await new Promise(resolve => server.close(resolve));
  }
});
