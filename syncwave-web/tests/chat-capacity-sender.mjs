import { parentPort, Worker } from 'node:worker_threads';
import { AsyncLocalStorage } from 'node:async_hooks';
import { channel } from 'node:diagnostics_channel';
import { setTimeout as delay } from 'node:timers/promises';

const traceEndpoints = process.env.SYNCWAVE_CAPACITY_TRACE_ENDPOINTS === '1';
const traceContext = traceEndpoints ? new AsyncLocalStorage() : null;

if (traceContext) {
  const active = new WeakMap();
  channel('undici:request:create').subscribe(({ request }) => {
    const clock = traceContext.getStore();
    if (!clock || clock.createdMs !== undefined) return;
    clock.createdMs = performance.now() - clock.start;
    active.set(request, clock);
  });
  channel('undici:client:sendHeaders').subscribe(({ request }) => {
    const clock = active.get(request);
    if (clock && clock.sentMs === undefined) clock.sentMs = performance.now() - clock.start;
  });
  channel('undici:request:headers').subscribe(({ request, response }) => {
    const clock = active.get(request);
    if (!clock || response.statusCode < 200) return;
    clock.receivedMs = performance.now() - clock.start;
    active.delete(request);
  });
}

export async function issueCapacitySend({ url, token, body }) {
  const start = performance.now();
  const startedAt = performance.timeOrigin + start;
  const clock = traceContext ? { start } : null;
  try {
    const options = {
      method: 'POST',
      headers: { authorization: `Bearer ${token}`, 'content-type': 'application/json' },
      signal: AbortSignal.timeout(12000),
      body: JSON.stringify(body),
    };
    const response = await (clock ? traceContext.run(clock, () => fetch(url, options)) : fetch(url, options));
    const headersMs = traceEndpoints ? performance.now() - start : undefined;
    const data = await response.json();
    const elapsed = performance.now() - start;
    if (response.status !== 200) {
      return { startedAt, error: `${response.status}:${data.error?.code ?? 'unknown'}` };
    }
    if (data.client_msg_id !== body.client_msg_id || typeof data.message_id !== 'string'
      || Object.hasOwn(data, 'room_seq')) {
      return { startedAt, error: 'invalid_accepted_ack' };
    }
    const httpTrace = clock && {
      createdMs: clock.createdMs, sentMs: clock.sentMs, receivedMs: clock.receivedMs,
    };
    return { startedAt, elapsed, headersMs, httpTrace, messageId: data.message_id, roomId: data.room_id };
  } catch (error) {
    return { startedAt, error: error.name === 'TimeoutError' ? 'request_timeout' : 'request_failed' };
  }
}

async function issuePacedBatch({ requests, concurrency, rate, groupSize, startAt, windowMs }) {
  const results = new Array(requests.length);
  const start = startAt === undefined ? performance.now() : startAt - performance.timeOrigin;
  const laneIntervalMs = concurrency * 1000 / rate;
  const missedSlots = [];
  await Promise.all(Array.from({ length: concurrency }, async (_, lane) => {
    let previousIndex;
    let previousSettledAt;
    for (let index = lane; index < requests.length; index += concurrency) {
      const slot = Math.floor(index / groupSize) * groupSize;
      const due = start + slot * 1000 / rate;
      const ready = performance.now();
      const waiting = due - ready;
      if (waiting > 0) await delay(Math.ceil(waiting));
      const now = performance.now();
      // Never replay a missed turn of a sender or extend the measured window.
      if (windowMs !== undefined && (now >= start + windowMs || now >= due + laneIntervalMs)) {
        const expires = Math.min(start + windowMs, due + laneIntervalMs);
        const previous = results[previousIndex];
        missedSlots.push({
          index, lane, dueMs: due - start, expiresMs: expires - start,
          readyMs: ready - start, observedMs: now - start,
          previous: previous && {
            index: previousIndex, startedMs: previous.startedAt - performance.timeOrigin - start,
            headersMs: previous.headersMs, httpTrace: previous.httpTrace,
            settledMs: previousSettledAt - start, error: previous.error,
          },
        });
        continue;
      }
      const result = { slotLatenessMs: Math.max(0, now - due), ...await issueCapacitySend(requests[index]) };
      results[index] = result;
      previousIndex = index;
      previousSettledAt = performance.now();
      if (windowMs !== undefined) parentPort.postMessage({ type: 'paced-progress', index, result });
    }
  }));
  return { startedAt: performance.timeOrigin + start, submittedMs: performance.now() - start,
    results, skippedSlots: missedSlots.length, missedSlots };
}

if (parentPort) {
  parentPort.on('message', async request => {
    if (request.type === 'paced') {
      parentPort.postMessage({ type: 'paced', batch: await issuePacedBatch(request) });
      return;
    }
    parentPort.postMessage({ id: request.body.client_msg_id, ...await issueCapacitySend(request) });
  });
}

export function openCapacitySender() {
  const worker = new Worker(new URL(import.meta.url));
  const pending = new Map();
  let paced;
  let closed = false;
  function finish() {
    closed = true;
    for (const resolve of pending.values()) resolve({ error: 'send_worker_unavailable' });
    pending.clear();
    paced?.reject(new Error('send_worker_unavailable'));
    paced = undefined;
  }
  worker.on('error', finish);
  worker.on('exit', finish);
  worker.on('message', ({ id, type, ...result }) => {
    if (type === 'paced-progress') {
      paced?.onResult?.(result.index, result.result);
      return;
    }
    if (type === 'paced') {
      paced?.resolve(result.batch);
      paced = undefined;
      return;
    }
    const resolve = pending.get(id);
    if (!resolve) return;
    pending.delete(id);
    resolve(result);
  });
  return {
    send(request) {
      if (closed) return Promise.resolve({ error: 'send_worker_unavailable' });
      return new Promise(resolve => {
        pending.set(request.body.client_msg_id, resolve);
        worker.postMessage(request);
      });
    },
    sendPaced(requests, { concurrency, rate, groupSize, startAt, windowMs, onResult }) {
      if (closed) return Promise.reject(new Error('send_worker_unavailable'));
      if (paced) return Promise.reject(new Error('paced_batch_in_progress'));
      return new Promise((resolve, reject) => {
        paced = { resolve, reject, onResult };
        worker.postMessage({ type: 'paced', requests, concurrency, rate, groupSize, startAt, windowMs });
      });
    },
    close: () => worker.terminate(),
  };
}
