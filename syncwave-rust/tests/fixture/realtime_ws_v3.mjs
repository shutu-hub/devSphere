// im-files WS protocol v3 gate fixture.
// Real Identity tickets, real Gateway, real Redis lease/store observation.
// Proves: missing/wrong/v2/list/duplicate/case/whitespace subprotocol offers
// return HTTP 400 unsupported_protocol before ticket consumption or lease
// writes; the same ticket still upgrades with protocol v3; the 101 echoes
// syncwave.ws.v3; ready/pong frames are version 3; old v2 clients cannot open.
// The ticket prefix remains wst2.
import crypto from 'node:crypto';
import http from 'node:http';
import { execFileSync } from 'node:child_process';

const identityBase = process.env.SYNCWAVE_REALTIME_IDENTITY_ENDPOINT ?? 'http://127.0.0.1:17001';
const gatewayHost = process.env.SYNCWAVE_REALTIME_GATEWAY_HOST ?? '127.0.0.1';
const gatewayPort = Number(process.env.SYNCWAVE_REALTIME_GATEWAY_A_PORT ?? 17003);
const gatewayUrl = `ws://${gatewayHost}:${gatewayPort}`;
const WS_SUBPROTOCOL = 'syncwave.ws.v3';
// Node id of the gateway under test (live Gateway A uses local-gateway;
// isolated temporary protocol tests pass their own node id). The lease
// snapshot check requires no unrelated connections on this node.
const gatewayNodeId = process.env.SYNCWAVE_REALTIME_GATEWAY_A_NODE_ID ?? 'local-gateway';
const redisContainer =
  process.env.SYNCWAVE_REALTIME_REDIS_CONTAINER ?? 'syncwave-s1-20261215-redis-1';
const password = 'correct horse battery';
const unique = prefix => `${prefix}${crypto.randomBytes(8).toString('hex')}`;

function assert(condition, message) {
  if (!condition) throw new Error(message);
}

function redis(...args) {
  if (!process.env.REDIS_REALTIME_PASSWORD) {
    throw new Error('REDIS_REALTIME_PASSWORD is required for lease observation');
  }
  try {
    return execFileSync(
      'wsl',
      [
        '-d',
        'Ubuntu-22.04',
        '--exec',
        'docker',
        'exec',
        redisContainer,
        'redis-cli',
        '--no-auth-warning',
        '--user',
        'realtime',
        '--pass',
        process.env.REDIS_REALTIME_PASSWORD,
        ...args,
      ],
      { encoding: 'utf8' },
    ).trim();
  } catch {
    throw new Error('real Redis lease observation failed');
  }
}

function leaseSnapshot(userId) {
  const user = redis('SMEMBERS', `syncwave:realtime:user:${userId}:connections`)
    .split('\n')
    .filter(Boolean)
    .sort();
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
    device: { name: 'WS v3 gate', platform: 'test' },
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

function openV3(ticket) {
  return new Promise((resolve, reject) => {
    const ws = new WebSocket(`${gatewayUrl}/ws?ticket=${encodeURIComponent(ticket)}`, [
      WS_SUBPROTOCOL,
    ]);
    const frames = [];
    let closed = null;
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
    ws.addEventListener('error', () => reject(new Error('v3 WebSocket handshake error')));
    ws.addEventListener('open', () => resolve({ ws, frames, closed: () => closed }));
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
      } else if (client.closed()) {
        clearInterval(timer);
        reject(new Error(`v3 socket closed ${client.closed().code}`));
      } else if (Date.now() - started > timeoutMs) {
        clearInterval(timer);
        reject(new Error('v3 frame timeout'));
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

function expectLegacySocketRejected(ticket) {
  return new Promise((resolve, reject) => {
    const ws = new WebSocket(`${gatewayUrl}/ws?ticket=${encodeURIComponent(ticket)}`);
    const timer = setTimeout(() => reject(new Error('legacy v2 WebSocket did not fail in time')), 5_000);
    ws.addEventListener('open', () => {
      clearTimeout(timer);
      ws.close(1000, 'legacy probe');
      reject(new Error('legacy v2 client without subprotocol was allowed to open'));
    });
    ws.addEventListener('error', () => {
      clearTimeout(timer);
      resolve();
    });
  });
}

const account = await createUser('w3g');
const ticket = await issueTicket(account);
const baselineLease = leaseSnapshot(account.id);
assert(baselineLease.user.length === 0, 'new user must have no existing connection leases');

const gateCases = {
  missing_subprotocol: { subprotocol: null },
  v2_subprotocol: { subprotocol: 'syncwave.ws.v2' },
  wrong_subprotocol: { subprotocol: 'syncwave.ws.v4' },
  wrong_case_subprotocol: { subprotocol: 'SYNCWAVE.WS.V3' },
  list_subprotocol: { subprotocol: 'syncwave.ws.v3, syncwave.ws.v2' },
  duplicate_subprotocol_headers: {
    headers: { 'Sec-WebSocket-Protocol': ['syncwave.ws.v3', 'syncwave.ws.v3'] },
  },
  whitespace_subprotocol: { subprotocol: 'syncwave.ws. v3' },
  parameterized_subprotocol: { subprotocol: 'syncwave.ws.v3; foo' },
};
const gateResults = {};
let currentLease = baselineLease;
for (const [name, options] of Object.entries(gateCases)) {
  const response = await rawUpgrade(`/ws?ticket=${encodeURIComponent(ticket)}`, options);
  assert(response.status === 400, `${name} must be HTTP 400, got ${response.status}`);
  assert(
    response.json?.error?.code === 'unsupported_protocol',
    `${name} must be unsupported_protocol, got ${JSON.stringify(response.json)}`,
  );
  assert(typeof response.json?.error?.request_id === 'string', `${name} must carry request_id`);
  const nextLease = leaseSnapshot(account.id);
  assert(
    sameSnapshot(currentLease, nextLease),
    `${name} wrote or removed Redis lease state`,
  );
  currentLease = nextLease;
  gateResults[name] = { status: response.status, code: response.json.error.code };
}

// A bad ticket with a bad subprotocol is still rejected by the gate (400),
// while a valid v3 subprotocol with a missing ticket preserves 401 semantics.
const malformedWithBadProtocol = await rawUpgrade('/ws?ticket=wst2.not-a-ticket', {
  subprotocol: 'syncwave.ws.v2',
});
assert(
  malformedWithBadProtocol.status === 400 &&
    malformedWithBadProtocol.json?.error?.code === 'unsupported_protocol',
  'protocol gate must run before ticket parsing',
);
const missingTicketWithV3 = await rawUpgrade('/ws');
assert(missingTicketWithV3.status === 401, 'valid v3 subprotocol + missing ticket must be 401');

// An old v2 client (no subprotocol) never opens; the ticket is still unused.
await expectLegacySocketRejected(ticket);
assert(
  sameSnapshot(currentLease, leaseSnapshot(account.id)),
  'old v2 WebSocket attempt must not write lease state',
);

// The same ticket that was rejected by the gate now completes a real v3
// handshake: proves the gate did not consume the one-time ticket or call
// Identity ticket verification.
const client = await openV3(ticket);
const ready = await waitFor(client, frame => frame.type === 'connection.ready');
assert(ready.version === 3, `connection.ready version ${ready.version}`);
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
client.ws.send(JSON.stringify({ type: 'ping', version: 3, request_id: 'ws-v3-ping' }));
const pong = await waitFor(
  client,
  frame => frame.type === 'pong' && frame.request_id === 'ws-v3-ping',
);
assert(pong.version === 3, `pong version ${pong.version}`);
assert(
  client.frames.every(frame => frame.version === 3),
  'all received frames must be version 3',
);
client.ws.close(1000, 'v3 gate probe complete');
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

// Raw 101 response echo check on a fresh ticket.
const echoAccount = await createUser('w3e');
const echoTicket = await issueTicket(echoAccount);
const echo = await rawUpgrade(`/ws?ticket=${encodeURIComponent(echoTicket)}`);
assert(echo.status === 101, `raw v3 upgrade must be 101, got ${echo.status}`);
assert(
  echo.headers['sec-websocket-protocol'] === WS_SUBPROTOCOL,
  `raw 101 must echo ${WS_SUBPROTOCOL}, got ${echo.headers['sec-websocket-protocol']}`,
);

console.log(
  JSON.stringify(
    {
      gateway_url: gatewayUrl,
      gateway_node_id: gatewayNodeId,
      ws_protocol: 3,
      ws_subprotocol: WS_SUBPROTOCOL,
      ticket_prefix: 'wst2',
      gate_rejections: gateResults,
      malformed_ticket_with_bad_protocol_status: malformedWithBadProtocol.status,
      missing_ticket_with_v3_status: missingTicketWithV3.status,
      legacy_v2_socket: 'rejected_before_open',
      ticket_survived_gate: {
        connection_id: ready.connection_id,
        ready_version: ready.version,
        negotiated_subprotocol: client.ws.protocol,
      },
      lease_observation: {
        user_index_before: baselineLease.user,
        node_index_before: baselineLease.node,
        user_index_during_connection: connectedLease.user,
        node_index_during_connection: connectedLease.node,
        lease_removed_after_close: true,
      },
      raw_101_subprotocol_echo: echo.headers['sec-websocket-protocol'],
      ping_pong_version: pong.version,
    },
    null,
    2,
  ),
);
await new Promise(resolve => setTimeout(resolve, 300));
