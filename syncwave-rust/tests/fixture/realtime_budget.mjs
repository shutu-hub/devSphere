// S4 real budget: 100 real ticket-consumption handshakes, 100 WS sends and
// 100 WS reads at each 1/5/10 worker tier, using real Identity, Collaboration,
// Outbox Worker, single Router and two Gateways. No mocks or in-memory buses.
import crypto from 'node:crypto';
import { makeFriends } from './g2_friend.mjs';

const identityBase = process.env.SYNCWAVE_REALTIME_IDENTITY_ENDPOINT ?? 'http://127.0.0.1:17001';
const collaborationBase =
  process.env.SYNCWAVE_REALTIME_COLLABORATION_ENDPOINT ?? 'http://127.0.0.1:17002';
const gatewayA = process.env.SYNCWAVE_REALTIME_GATEWAY_A ?? 'ws://127.0.0.1:17003';
const gatewayB = process.env.SYNCWAVE_REALTIME_GATEWAY_B ?? 'ws://127.0.0.1:17004';
const WS_SUBPROTOCOL = 'syncwave.ws.v3';
const password = 'correct horse battery';
const unique = prefix => `${prefix}${crypto.randomBytes(8).toString('hex')}`;
const TIERS = [1, 5, 10];
const OPERATIONS_PER_TIER = 100;
let frameVersionViolations = 0;

async function request(base, method, path, token, body) {
  const headers = { Accept: 'application/json' };
  if (body !== undefined) headers['Content-Type'] = 'application/json';
  if (token) headers.Authorization = `Bearer ${token}`;
  const response = await fetch(`${base}${path}`, {
    method,
    headers,
    body: body === undefined ? undefined : JSON.stringify(body),
  });
  const text = await response.text();
  let json = null;
  if (text) {
    try {
      json = JSON.parse(text);
    } catch {
      json = null;
    }
  }
  return { status: response.status, json };
}

async function user(prefix, login) {
  const username = unique(prefix);
  const registered = await request(identityBase, 'POST', '/v1/auth/register', null, {
    username,
    password,
  });
  if (registered.status !== 201) throw new Error(`register failed: ${registered.status}`);
  if (!login) return { id: registered.json.user.id };
  const loggedIn = await request(identityBase, 'POST', '/v1/auth/login', null, {
    username,
    password,
    device: { name: 'S4 budget', platform: 'test' },
  });
  if (loggedIn.status !== 200) throw new Error(`login failed: ${loggedIn.status}`);
  return { id: loggedIn.json.user.id, token: loggedIn.json.access_token };
}

async function issueTicket(account) {
  const started = performance.now();
  const issued = await request(identityBase, 'POST', '/v1/auth/ws-ticket', account.token);
  if (issued.status !== 200) throw new Error(`ws-ticket failed: ${issued.status}`);
  return { ticket: issued.json.ticket, latency_ms: performance.now() - started };
}

function openSocket(gateway, ticket) {
  return new Promise((resolve, reject) => {
    const ws = new WebSocket(`${gateway}/ws?ticket=${encodeURIComponent(ticket)}`, [
      WS_SUBPROTOCOL,
    ]);
    const frames = [];
    let closed = null;
    ws.addEventListener('message', event => {
      const frame = JSON.parse(event.data);
      if (frame.version !== 3) frameVersionViolations += 1;
      frames.push(frame);
    });
    ws.addEventListener('close', event => {
      closed = { code: event.code, reason: event.reason };
    });
    ws.addEventListener('open', () => {
      if (ws.protocol !== WS_SUBPROTOCOL) {
        reject(new Error(`unexpected subprotocol ${ws.protocol}`));
        return;
      }
      resolve({ ws, frames, closed: () => closed });
    });
    ws.addEventListener('error', () => reject(new Error('WebSocket error')));
  });
}

function waitClose(ws, timeoutMs = 2_000) {
  return new Promise(resolve => {
    if (ws.readyState === WebSocket.CLOSED) {
      resolve();
      return;
    }
    let done = false;
    const timer = setTimeout(() => {
      if (!done) {
        done = true;
        resolve();
      }
    }, timeoutMs);
    ws.addEventListener(
      'close',
      () => {
        if (!done) {
          done = true;
          clearTimeout(timer);
          resolve();
        }
      },
      { once: true },
    );
  });
}

async function waitFor(client, predicate, timeoutMs = 20_000) {
  const started = Date.now();
  while (Date.now() - started < timeoutMs) {
    const found = client.frames.find(predicate);
    if (found) return found;
    if (client.closed() && client.closed().code !== 1000) {
      throw new Error(`closed ${client.closed().code}`);
    }
    await new Promise(resolve => setTimeout(resolve, 10));
  }
  throw new Error('frame timeout');
}

async function connect(gateway, account) {
  const issued = await issueTicket(account);
  const client = await openSocket(gateway, issued.ticket);
  const ready = await waitFor(client, frame => frame.type === 'connection.ready');
  if (ready.version !== 3) throw new Error(`ready version ${ready.version}`);
  if (client.ws.protocol !== WS_SUBPROTOCOL) {
    throw new Error(`negotiated subprotocol ${client.ws.protocol}`);
  }
  return { client, ready, ticket_latency_ms: issued.latency_ms };
}

function quantile(sorted, q) {
  if (sorted.length === 0) return 0;
  const index = Math.min(sorted.length - 1, Math.max(0, Math.ceil(q * sorted.length) - 1));
  return Number(sorted[index].toFixed(3));
}

function stats(latencies) {
  const sorted = [...latencies].sort((left, right) => left - right);
  return {
    count: sorted.length,
    success: sorted.length,
    p50_ms: quantile(sorted, 0.5),
    p95_ms: quantile(sorted, 0.95),
    p99_ms: quantile(sorted, 0.99),
    max_ms: sorted.length ? Number(sorted[sorted.length - 1].toFixed(3)) : 0,
  };
}

const owner = await user('bdo', true);
const member = await user('bdm', true);
await makeFriends(collaborationBase, owner, member);
const created = await request(collaborationBase, 'POST', '/v1/rooms', owner.token, {
  type: 'group',
  name: `S4 budget ${Date.now()}`,
  member_ids: [member.id],
});
if (created.status !== 201) throw new Error(`create room failed: ${created.status}`);
const roomId = created.json.id;

// 100 real ticket-consumption handshakes, sequential, with ready/close.
const ticketLatencies = [];
const ticketErrors = [];
let lastSeq = 0;
for (let index = 0; index < 100; index += 1) {
  try {
    const started = performance.now();
    const issued = await issueTicket(owner);
    const client = await openSocket(index % 2 === 0 ? gatewayA : gatewayB, issued.ticket);
    const ready = await waitFor(client, frame => frame.type === 'connection.ready');
    if (ready.version !== 3) throw new Error(`ready version ${ready.version}`);
    ticketLatencies.push(performance.now() - started);
    client.ws.close(1000, 'ticket budget');
    await waitClose(client.ws);
  } catch (error) {
    ticketErrors.push(String(error.message));
  }
}

const tiers = [];
for (const workers of TIERS) {
  const ownerClients = [];
  for (let index = 0; index < workers; index += 1) {
    ownerClients.push(
      await connect(index % 2 === 0 ? gatewayA : gatewayB, owner),
    );
  }
  const perWorker = OPERATIONS_PER_TIER / workers;
  const sendLatencies = [];
  const sendErrors = [];
  await Promise.all(
    ownerClients.map(async (client, workerIndex) => {
      for (let index = 0; index < perWorker; index += 1) {
        const requestId = `budget-send-${workers}-${workerIndex}-${index}`;
        const clientMessageId = `budget-${workers}-${workerIndex}-${index}-${crypto.randomBytes(4).toString('hex')}`;
        const started = performance.now();
        client.client.ws.send(
          JSON.stringify({
            type: 'message.send',
            version: 3,
            request_id: requestId,
            room_id: roomId,
            client_msg_id: clientMessageId,
            content_type: 'text/plain',
            content: `budget tier ${workers} message ${workerIndex}-${index}`,
          }),
        );
        try {
          const persisted = await waitFor(
            client.client,
            frame => frame.type === 'message.persisted' && frame.request_id === requestId,
          );
          sendLatencies.push(performance.now() - started);
          lastSeq = Math.max(lastSeq, persisted.room_seq);
        } catch (error) {
          sendErrors.push(String(error.message));
        }
      }
    }),
  );
  // Wait until all owner connections observe the complete tier, not just the
  // first created frame.
  const tierStartSeq = lastSeq - OPERATIONS_PER_TIER + 1;
  for (const client of ownerClients) {
    const started = Date.now();
    while (Date.now() - started < 20_000) {
      const count = client.client.frames.filter(
        frame =>
          frame.type === 'message.created' &&
          frame.data?.room_id === roomId &&
          frame.data?.room_seq >= tierStartSeq,
      ).length;
      if (count >= OPERATIONS_PER_TIER) break;
      await new Promise(resolve => setTimeout(resolve, 25));
    }
  }

  const memberClients = [];
  for (let index = 0; index < workers; index += 1) {
    memberClients.push(
      await connect(index % 2 === 0 ? gatewayA : gatewayB, member),
    );
  }
  const readLatencies = [];
  const readErrors = [];
  await Promise.all(
    memberClients.map(async (client, workerIndex) => {
      for (let index = 0; index < perWorker; index += 1) {
        const requestId = `budget-read-${workers}-${workerIndex}-${index}`;
        const started = performance.now();
        client.client.ws.send(
          JSON.stringify({
            type: 'message.read',
            version: 3,
            request_id: requestId,
            room_id: roomId,
            last_read_seq: lastSeq,
          }),
        );
        try {
          await waitFor(
            client.client,
            frame => frame.type === 'read.updated' && frame.request_id === requestId,
          );
          readLatencies.push(performance.now() - started);
        } catch (error) {
          readErrors.push(String(error.message));
        }
      }
    }),
  );
  const ownerCreatedCounts = ownerClients.map(
    client =>
      client.client.frames.filter(
        frame =>
          frame.type === 'message.created' &&
          frame.data?.room_id === roomId &&
          frame.data?.room_seq >= tierStartSeq,
      ).length,
  );
  tiers.push({
    workers,
    sends: stats(sendLatencies),
    send_errors: sendErrors.length,
    reads: stats(readLatencies),
    read_errors: readErrors.length,
    owner_message_created_counts: ownerCreatedCounts,
    final_room_seq: lastSeq,
  });
  for (const client of ownerClients) {
    client.client.ws.close(1000, 'budget tier complete');
    await waitClose(client.client.ws);
  }
  for (const client of memberClients) {
    client.client.ws.close(1000, 'budget tier complete');
    await waitClose(client.client.ws);
  }
}

if (frameVersionViolations !== 0) {
  throw new Error(`observed ${frameVersionViolations} non-v3 server frames`);
}

console.log(
  JSON.stringify(
    {
      room_id: roomId,
      owner_user_id: owner.id,
      member_user_id: member.id,
      ticket_consumption: {
        attempts: 100,
        success: ticketLatencies.length,
        errors: ticketErrors,
        latency_ms: stats(ticketLatencies),
      },
      tiers,
      final_room_seq: lastSeq,
      ws_protocol: 3,
      ws_subprotocol: WS_SUBPROTOCOL,
      frame_version_violations: frameVersionViolations,
      note:
        'Outbox/Router business counts are verified independently from PostgreSQL/stream/DLQ state after this run.',
    },
    null,
    2,
  ),
);
await new Promise(resolve => setTimeout(resolve, 300));
