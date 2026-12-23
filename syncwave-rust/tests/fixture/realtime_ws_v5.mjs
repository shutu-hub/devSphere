// WS protocol v5 handshake/lifecycle fixture.
// Real Identity tickets, real Gateway, real Redis connection leases.
//
// Proves:
// - missing/retired (including v4)/list/duplicate/case/whitespace subprotocol
//   offers return HTTP 400 unsupported_protocol before ticket consumption or
//   lease writes; the same ticket still upgrades with syncwave.ws.v5;
// - the 101 echoes syncwave.ws.v5, connection.ready and pong are version 5;
// - Redis leases are written on connect, renewed by the Gateway heartbeat, and
//   removed on close;
// - a v4 frame on a v5 connection closes 1008 and never reaches business code.
import crypto from 'node:crypto';
import http from 'node:http';
import { execFileSync } from 'node:child_process';

const identityBase = process.env.SYNCWAVE_REALTIME_IDENTITY_ENDPOINT ?? 'http://127.0.0.1:17001';
const gatewayHost = process.env.SYNCWAVE_REALTIME_GATEWAY_HOST ?? '127.0.0.1';
const gatewayPort = Number(process.env.SYNCWAVE_REALTIME_GATEWAY_V5_PORT ?? 17003);
const gatewayNodeId = process.env.SYNCWAVE_REALTIME_GATEWAY_V5_NODE_ID ?? 'local-gateway';
const gatewayUrl = `ws://${gatewayHost}:${gatewayPort}`;
const WS_SUBPROTOCOL = 'syncwave.ws.v5';
const redisContainer =
  process.env.SYNCWAVE_REALTIME_REDIS_CONTAINER ?? 'syncwave-s1-20261215-redis-1';
const nativeRedisCli = process.env.SYNCWAVE_REALTIME_REDIS_CLI;
const nativeRedisPort = process.env.SYNCWAVE_REALTIME_REDIS_PORT;
const expectedLeaseSeconds = Number(process.env.SYNCWAVE_REALTIME_TEST_LEASE_SECONDS);
const password = 'correct horse battery';
const unique = prefix => `${prefix}${crypto.randomBytes(8).toString('hex')}`;

if (!Number.isInteger(expectedLeaseSeconds) || expectedLeaseSeconds < 1) {
  throw new Error('SYNCWAVE_REALTIME_TEST_LEASE_SECONDS must be a positive integer');
}
if (!process.env.REDIS_REALTIME_PASSWORD) {
  throw new Error('REDIS_REALTIME_PASSWORD is required for real lease observation');
}

function assert(condition, message) {
  if (!condition) throw new Error(message);
}

function redisBuffer(...args) {
  try {
    const auth = { ...process.env, REDISCLI_AUTH: process.env.REDIS_REALTIME_PASSWORD };
    if (nativeRedisCli) {
      assert(/^\d{1,5}$/.test(nativeRedisPort ?? ''), 'native Redis fixture port required');
      return execFileSync(nativeRedisCli,
        ['-h', '127.0.0.1', '-p', nativeRedisPort, '--user', 'realtime', '--raw', ...args],
        { env: auth, windowsHide: true, timeout: 4000 });
    }
    return execFileSync(
      'wsl',
      [
        '-d',
        'Ubuntu-22.04',
        '--exec',
        'docker',
        'exec',
        '-e',
        'REDISCLI_AUTH',
        redisContainer,
        'redis-cli',
        '--no-auth-warning',
        '--user',
        'realtime',
        '--raw',
        ...args,
      ],
      { env: { ...auth, WSLENV: [auth.WSLENV, 'REDISCLI_AUTH'].filter(Boolean).join(':') } },
    );
  } catch {
    throw new Error('real Redis lease observation failed');
  }
}

function redis(...args) {
  return redisBuffer(...args).toString('utf8').trim();
}

function verifyPackedLease(key, userId, connectionId, background = false) {
  const raw = redisBuffer('GET', key);
  assert(raw.at(-1) === 10, 'redis-cli delimiter missing');
  const value = raw.subarray(0, -1);
  assert(value.length >= 43, 'lease record header missing');
  const ids = Array.from({ length: 5 }, (_, index) => value.readBigInt64BE(index * 8));
  assert(ids.every(id => id > 0n), 'lease IDs must be positive');
  assert(ids[0].toString() === connectionId && ids[1].toString() === userId, 'lease IDs differ from WS and Identity');
  assert(value[40] === Number(background), 'background flag differs from the Gateway acknowledgement');
  const platformOffset = 43 + value[41];
  assert(value.length === platformOffset + value[42] && value[42] > 0, 'lease record length differs from header');
  assert(value.subarray(43, platformOffset).toString('utf8') === gatewayNodeId, 'lease node differs from the connected Gateway');
  assert(value.subarray(platformOffset).toString('utf8') === 'test', 'lease platform differs from Identity');
}

function leaseSnapshot(userId) {
  const user = JSON.parse(redis('GET', `syncwave:realtime:user:${userId}:leases`) || '[]').sort();
  const node = redis('SMEMBERS', `syncwave:realtime:node:${gatewayNodeId}:connections`)
    .split('\n')
    .filter(Boolean)
    .sort();
  return { user, node };
}

function sameSnapshot(left, right) {
  return JSON.stringify(left) === JSON.stringify(right);
}

async function request(base, method, path, token, body) {
  const headers = { Accept: 'application/json' };
  if (body !== undefined) headers['Content-Type'] = 'application/json';
  if (token) headers.Authorization = `Bearer ${token}`;
  const response = await fetch(`${base}${path}`, {
    method,
    headers,
    body: body === undefined ? undefined : JSON.stringify(body),
    signal: AbortSignal.timeout(20_000),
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
  return { status: response.status, json, text };
}

async function createUser(prefix) {
  const username = unique(prefix);
  const registered = await request(identityBase, 'POST', '/v1/auth/register', null, {
    username,
    password,
  });
  assert(registered.status === 201, `register failed ${registered.status}`);
  const loggedIn = await request(identityBase, 'POST', '/v1/auth/login', null, {
    username,
    password,
    device: { name: 'WS v5 gate', platform: 'test' },
  });
  assert(loggedIn.status === 200, `login failed ${loggedIn.status}`);
  return { id: loggedIn.json.user.id, token: loggedIn.json.access_token };
}

async function issueTicket(account) {
  const issued = await request(identityBase, 'POST', '/v1/auth/ws-ticket', account.token);
  assert(issued.status === 200, `ws-ticket failed ${issued.status}`);
  assert(
    typeof issued.json?.ticket === 'string' && issued.json.ticket.startsWith('wst2.'),
    'ticket prefix must stay wst2',
  );
  return issued.json.ticket;
}

function rawUpgrade(path, { subprotocol = WS_SUBPROTOCOL, headers = {} } = {}) {
  return new Promise((resolve, reject) => {
    const requestHeaders = {
      Connection: 'Upgrade',
      Upgrade: 'websocket',
      'Sec-WebSocket-Key': crypto.randomBytes(16).toString('base64'),
      'Sec-WebSocket-Version': '13',
      ...headers,
    };
    if (subprotocol !== null && !('Sec-WebSocket-Protocol' in requestHeaders)) {
      requestHeaders['Sec-WebSocket-Protocol'] = subprotocol;
    }
    const req = http.request(
      {
        host: gatewayHost,
        port: gatewayPort,
        path,
        method: 'GET',
        headers: requestHeaders,
      },
      response => {
        let raw = '';
        response.setEncoding('utf8');
        response.on('data', chunk => {
          raw += chunk;
        });
        response.on('end', () => {
          let json = null;
          try {
            json = raw ? JSON.parse(raw) : null;
          } catch {
            json = null;
          }
          resolve({ status: response.statusCode, headers: response.headers, body: raw, json });
        });
      },
    );
    req.on('upgrade', (response, socket) => {
      socket.destroy();
      resolve({ status: response.statusCode, headers: response.headers, body: '', json: null });
    });
    req.on('error', reject);
    req.end();
  });
}

function openV5(ticket) {
  return new Promise((resolve, reject) => {
    const ws = new WebSocket(`${gatewayUrl}/ws?ticket=${encodeURIComponent(ticket)}`, [
      WS_SUBPROTOCOL,
    ]);
    const frames = [];
    let closed = null;
    let errored = false;
    ws.addEventListener('message', event => {
      try {
        frames.push(JSON.parse(event.data));
      } catch {
        frames.push({ type: '__invalid_json__', version: null });
      }
    });
    ws.addEventListener('close', event => {
      closed = { code: event.code, reason: event.reason };
    });
    ws.addEventListener('error', () => {
      errored = true;
      reject(new Error('v5 WebSocket error'));
    });
    ws.addEventListener('open', () => resolve({ ws, frames, closed: () => closed, errored: () => errored }));
  });
}

function waitFor(client, predicate, timeoutMs = 10_000) {
  return new Promise((resolve, reject) => {
    const started = Date.now();
    const timer = setInterval(() => {
      const found = client.frames.find(predicate);
      if (found) {
        clearInterval(timer);
        resolve(found);
      } else if (client.errored()) {
        clearInterval(timer);
        reject(new Error('v5 socket error while waiting for frame'));
      } else if (client.closed()) {
        clearInterval(timer);
        reject(new Error(`v5 socket closed ${client.closed().code}`));
      } else if (Date.now() - started > timeoutMs) {
        clearInterval(timer);
        reject(new Error('v5 frame timeout'));
      }
    }, 20);
  });
}

async function waitForCondition(check, timeoutMs, message) {
  const started = Date.now();
  while (Date.now() - started < timeoutMs) {
    if (check()) return;
    await new Promise(resolve => setTimeout(resolve, 100));
  }
  throw new Error(message);
}

function sleep(ms) {
  return new Promise(resolve => setTimeout(resolve, ms));
}

const account = await createUser('w5g');
const gateTicket = await issueTicket(account);
const baselineLease = leaseSnapshot(account.id);
assert(baselineLease.user.length === 0, 'new user must have no existing connection leases');

const gateCases = {
  missing_subprotocol: { subprotocol: null },
  v4_subprotocol: { subprotocol: 'syncwave.ws.v4' },
  v3_subprotocol: { subprotocol: 'syncwave.ws.v3' },
  list_subprotocol: { subprotocol: 'syncwave.ws.v5, syncwave.ws.v4' },
  duplicate_subprotocol_headers: {
    headers: { 'Sec-WebSocket-Protocol': ['syncwave.ws.v5', 'syncwave.ws.v5'] },
  },
  wrong_case_subprotocol: { subprotocol: 'SYNCWAVE.WS.V5' },
  // Node's HTTP client strips optional leading/trailing header whitespace, so
  // exercise an interior whitespace variant here; the Rust HeaderValue tests
  // cover leading/trailing whitespace.
  whitespace_subprotocol: { subprotocol: 'syncwave.ws. v5' },
  parameterized_subprotocol: { subprotocol: 'syncwave.ws.v5; foo' },
  unknown_subprotocol: { subprotocol: 'syncwave.ws.v6' },
};
const gateResults = {};
let currentLease = baselineLease;
for (const [name, options] of Object.entries(gateCases)) {
  const response = await rawUpgrade(`/ws?ticket=${encodeURIComponent(gateTicket)}`, options);
  assert(response.status === 400, `${name} must be HTTP 400, got ${response.status}`);
  assert(
    response.json?.error?.code === 'unsupported_protocol',
    `${name} must be unsupported_protocol, got ${JSON.stringify(response.json)}`,
  );
  assert(typeof response.json?.error?.request_id === 'string', `${name} must carry request_id`);
  const nextLease = leaseSnapshot(account.id);
  assert(sameSnapshot(currentLease, nextLease), `${name} wrote or removed Redis lease state`);
  currentLease = nextLease;
  gateResults[name] = { status: response.status, code: response.json.error.code };
}

const malformedWithBadProtocol = await rawUpgrade('/ws?ticket=wst2.not-a-ticket', {
  subprotocol: 'syncwave.ws.v4',
});
assert(
  malformedWithBadProtocol.status === 400 &&
    malformedWithBadProtocol.json?.error?.code === 'unsupported_protocol',
  'protocol gate must run before ticket parsing',
);
const missingTicketWithV5 = await rawUpgrade('/ws');
assert(missingTicketWithV5.status === 401, 'valid v5 subprotocol + missing ticket must be 401');

// The same ticket survives every rejected gate attempt and completes a real
// v5 handshake, proving the gate did not consume it or write a lease.
const client = await openV5(gateTicket);
const ready = await waitFor(client, frame => frame.type === 'connection.ready');
assert(ready.version === 5, `connection.ready version ${ready.version}`);
assert(
  client.ws.protocol === WS_SUBPROTOCOL,
  `101 must echo ${WS_SUBPROTOCOL}, got ${client.ws.protocol}`,
);
const connectedLease = leaseSnapshot(account.id);
assert(
  connectedLease.user.includes(ready.connection_id),
  'user lease index must contain the new connection (observation sensitivity)',
);
assert(
  connectedLease.node.includes(ready.connection_id),
  'node lease index must contain the new connection (observation sensitivity)',
);
const leaseKey = `syncwave:realtime:lease:${ready.connection_id}`;
verifyPackedLease(leaseKey, account.id, ready.connection_id);
const initialTtl = Number(redis('TTL', leaseKey));
assert(
  initialTtl > 0 && initialTtl <= expectedLeaseSeconds,
  `unexpected lease TTL ${initialTtl} (expected 1..${expectedLeaseSeconds})`,
);

client.ws.send(JSON.stringify({ type: 'ping', version: 5, request_id: 'ws-v5-ping-1' }));
const pong = await waitFor(
  client,
  frame => frame.type === 'pong' && frame.request_id === 'ws-v5-ping-1',
);
assert(pong.version === 5, `pong version ${pong.version}`);
assert(
  client.frames.every(frame => frame.version === 5),
  'all received frames must be version 5',
);

client.ws.send(JSON.stringify({ type: 'presence.background', version: 5, request_id: 'ws-v5-background', background: true }));
const background = await waitFor(client, frame => frame.type === 'presence.background.updated'
  && frame.request_id === 'ws-v5-background');
assert(background.background === true, 'must acknowledge background state');
verifyPackedLease(leaseKey, account.id, ready.connection_id, true);

// Wait longer than the short lease TTL. The Gateway heartbeat must renew the
// lease; without renewal the key would expire and this read would fail.
await sleep(expectedLeaseSeconds * 1000 + 750);
assert(!client.closed(), 'heartbeat connection closed unexpectedly');
const heartbeatTtl = Number(redis('TTL', leaseKey));
assert(heartbeatTtl > 0, `lease TTL after heartbeat wait was ${heartbeatTtl}`);
verifyPackedLease(leaseKey, account.id, ready.connection_id, true);
client.ws.send(JSON.stringify({ type: 'ping', version: 5, request_id: 'ws-v5-ping-2' }));
const pongAfterHeartbeat = await waitFor(
  client,
  frame => frame.type === 'pong' && frame.request_id === 'ws-v5-ping-2',
);
assert(pongAfterHeartbeat.version === 5, 'pong after heartbeat must be version 5');

client.ws.close(1000, 'v5 gate probe complete');
await waitForCondition(
  () => {
    const snapshot = leaseSnapshot(account.id);
    return (
      !snapshot.user.includes(ready.connection_id) &&
      !snapshot.node.includes(ready.connection_id)
    );
  },
  10_000,
  'connection lease was not removed after close',
);

// The successful v5 handshake consumed the one-time ticket; replaying that
// ticket with the now-correct v5 protocol must fail with 401 and leave no lease.
const ticketReplay = await rawUpgrade(`/ws?ticket=${encodeURIComponent(gateTicket)}`, {
  subprotocol: WS_SUBPROTOCOL,
});
assert(
  ticketReplay.status === 401,
  `consumed ticket replay must be 401, got ${ticketReplay.status}`,
);
assert(
  sameSnapshot(leaseSnapshot(account.id), baselineLease),
  'consumed ticket replay must not create lease state',
);

// A v4 frame on an otherwise valid v5 connection must close 1008.
const frameTicket = await issueTicket(account);
const rejectClient = await openV5(frameTicket);
const rejectReady = await waitFor(rejectClient, frame => frame.type === 'connection.ready');
assert(rejectReady.version === 5, 'v4-frame probe connection must first join as v5');
rejectClient.ws.send(JSON.stringify({ type: 'ping', version: 4 }));
await waitForCondition(
  () => rejectClient.closed() !== null,
  10_000,
  'v4 frame on v5 connection did not close the socket',
);
assert(
  rejectClient.closed().code === 1008,
  `v4 frame must close 1008, got ${rejectClient.closed().code}`,
);
await waitForCondition(
  () => {
    const snapshot = leaseSnapshot(account.id);
    return (
      !snapshot.user.includes(rejectReady.connection_id) &&
      !snapshot.node.includes(rejectReady.connection_id)
    );
  },
  10_000,
  'lease was not removed after protocol-error close',
);

console.log(
  JSON.stringify(
    {
      gateway_url: gatewayUrl,
      gateway_node_id: gatewayNodeId,
      ws_protocol: 5,
      ws_subprotocol: WS_SUBPROTOCOL,
      ticket_prefix: 'wst2',
      gate_rejections: gateResults,
      malformed_ticket_with_bad_protocol_status: malformedWithBadProtocol.status,
      missing_ticket_with_v5_status: missingTicketWithV5.status,
      ticket_replay_after_use_status: ticketReplay.status,
      ticket_survived_gate: {
        connection_id: ready.connection_id,
        ready_version: ready.version,
        negotiated_subprotocol: client.ws.protocol,
      },
      heartbeat: {
        expected_lease_seconds: expectedLeaseSeconds,
        initial_lease_ttl_seconds: initialTtl,
        lease_ttl_after_wait_seconds: heartbeatTtl,
        pong_versions: [pong.version, pongAfterHeartbeat.version],
        background_retained: true,
      },
      lease_removed_after_close: true,
      v4_frame_rejection: {
        close_code: rejectClient.closed().code,
        lease_removed: true,
      },
    },
    null,
    2,
  ),
);
await sleep(300);
