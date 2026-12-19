// im-files mixed Gateway/Router protocol version fixture (isolated temp Gateway).
// Uses a real v3 Gateway, real Identity/Collaboration/Redis/NATS. It publishes
// a real `delivery.node.<node_id>` Router delivery through NATS with the real
// `realtime` user:
//  - a v2 frame from a would-be old Router must be rejected fail-closed with
//    low-cardinality `gateway_node_delivery_rejected` / protocol_version_mismatch
//    logging and must never reach the connected v3 client;
//  - a v3 frame with the same target must be delivered byte-for-byte with
//    version 3 (proves the injection and targeting path is genuine).
// Requires the isolated temporary Gateway (start_temp_v3_gateway.sh) and its
// own node id; never run against a node shared with live clients.
import crypto from 'node:crypto';
import net from 'node:net';
import { execFileSync, spawnSync } from 'node:child_process';

const identityBase = process.env.SYNCWAVE_REALTIME_IDENTITY_ENDPOINT ?? 'http://127.0.0.1:17001';
const gatewayHost = process.env.SYNCWAVE_REALTIME_GATEWAY_HOST ?? '127.0.0.1';
const gatewayPort = Number(process.env.SYNCWAVE_REALTIME_GATEWAY_A_PORT ?? 17003);
const gatewayUrl = `ws://${gatewayHost}:${gatewayPort}`;
const gatewayNodeId = process.env.SYNCWAVE_REALTIME_GATEWAY_A_NODE_ID ?? 'local-gateway';
const gatewayContainer =
  process.env.SYNCWAVE_REALTIME_GATEWAY_A_CONTAINER ?? 'syncwave-s1-realtime-app';
const redisContainer =
  process.env.SYNCWAVE_REALTIME_REDIS_CONTAINER ?? 'syncwave-s1-20261215-redis-1';
const natsHost = process.env.SYNCWAVE_REALTIME_NATS_HOST ?? '127.0.0.1';
const natsPort = Number(process.env.SYNCWAVE_NATS_PORT ?? 24222);
const WS_SUBPROTOCOL = 'syncwave.ws.v3';
const password = 'correct horse battery';
const unique = prefix => `${prefix}${crypto.randomBytes(8).toString('hex')}`;

function assert(condition, message) {
  if (!condition) throw new Error(message);
}

function redis(...args) {
  if (!process.env.REDIS_REALTIME_PASSWORD) {
    throw new Error('REDIS_REALTIME_PASSWORD is required for lease lookup');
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
    throw new Error('real Redis lease lookup failed');
  }
}

function gatewayLogs() {
  const result = spawnSync(
    'wsl',
    ['-d', 'Ubuntu-22.04', '--exec', 'docker', 'logs', '--tail', '400', gatewayContainer],
    { encoding: 'utf8', stdio: ['ignore', 'pipe', 'pipe'] },
  );
  return `${result.stdout ?? ''}\n${result.stderr ?? ''}`;
}

function countDeliveryRejections(reason) {
  return gatewayLogs()
    .split('\n')
    .filter(
      line =>
        line.includes('gateway_node_delivery_rejected') &&
        line.includes(`"reason":"${reason}"`),
    ).length;
}

async function waitForCondition(check, timeoutMs, message) {
  const started = Date.now();
  while (Date.now() - started < timeoutMs) {
    if (check()) return;
    await new Promise(resolve => setTimeout(resolve, 100));
  }
  throw new Error(message);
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
    device: { name: 'Router version mix', platform: 'test' },
  });
  assert(loggedIn.status === 200, `login failed ${loggedIn.status}`);
  return { id: loggedIn.json.user.id, token: loggedIn.json.access_token };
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

function natsPublish(subject, payloadText) {
  return new Promise((resolve, reject) => {
    if (!process.env.NATS_REALTIME_PASSWORD) {
      reject(new Error('NATS_REALTIME_PASSWORD is required'));
      return;
    }
    const payload = Buffer.from(payloadText);
    const socket = net.connect({ host: natsHost, port: natsPort });
    let buffer = '';
    let published = false;
    let finished = false;
    const finish = error => {
      if (finished) return;
      finished = true;
      clearTimeout(timer);
      socket.destroy();
      if (error) reject(error);
      else resolve();
    };
    const timer = setTimeout(() => finish(new Error('NATS publish timeout')), 5_000);
    socket.setEncoding('utf8');
    socket.on('error', error => finish(error));
    socket.on('data', chunk => {
      buffer += chunk;
      let index;
      while ((index = buffer.indexOf('\r\n')) !== -1) {
        const line = buffer.slice(0, index);
        buffer = buffer.slice(index + 2);
        if (line.startsWith('INFO')) {
          socket.write(
            `CONNECT ${JSON.stringify({
              user: 'realtime',
              pass: process.env.NATS_REALTIME_PASSWORD,
              verbose: false,
              pedantic: false,
            })}\r\n`,
          );
          socket.write('PING\r\n');
        } else if (line === 'PING') {
          socket.write('PONG\r\n');
        } else if (line === 'PONG') {
          if (!published) {
            published = true;
            socket.write(`PUB ${subject} ${payload.length}\r\n`);
            socket.write(payload);
            socket.write('\r\n');
            socket.write('PING\r\n');
          } else {
            finish();
          }
        } else if (line.startsWith('-ERR')) {
          finish(new Error(`NATS error: ${line}`));
        }
      }
    });
  });
}

function nextEventId() {
  return (
    BigInt(Date.now()) * 1_000_000n + BigInt(crypto.randomInt(1, 1_000_000))
  ).toString();
}

function canonicalJson(value) {
  if (Array.isArray(value)) return value.map(canonicalJson);
  if (value && typeof value === 'object') {
    return Object.fromEntries(
      Object.keys(value)
        .sort()
        .map(key => [key, canonicalJson(value[key])]),
    );
  }
  return value;
}

const account = await createUser('vmx');
const issued = await request(identityBase, 'POST', '/v1/auth/ws-ticket', account.token);
assert(issued.status === 200, `ws-ticket failed ${issued.status}`);
const client = await openV3(issued.json.ticket);
const ready = await waitFor(client, frame => frame.type === 'connection.ready');
assert(ready.version === 3, `ready version ${ready.version}`);
assert(client.ws.protocol === WS_SUBPROTOCOL, `subprotocol ${client.ws.protocol}`);

const leaseRaw = redis('GET', `syncwave:realtime:lease:${ready.connection_id}`);
assert(leaseRaw, 'real lease missing for connected client');
const lease = JSON.parse(leaseRaw);
const target = {
  connection_id: lease.connection_id,
  user_id: lease.user_id,
  device_id: lease.device_id,
  session_id: lease.session_id,
};
assert(target.user_id === account.id, 'lease user id mismatch');

const deliverySubject = `delivery.node.${gatewayNodeId}`;
const data = {
  room_id: '9223372036854775807',
  message_id: '9007199254740993',
  room_seq: 1,
  room_acl_version: 1,
  content_type: 'text/plain',
  content: 'injected router protocol version probe',
};

const v2EventId = nextEventId();
const v2Delivery = JSON.stringify({
  node_id: gatewayNodeId,
  event_id: v2EventId,
  event_type: 'message.created',
  targets: [target],
  frame: {
    type: 'message.created',
    version: 2,
    event_id: v2EventId,
    data,
  },
});
const mismatchLogsBefore = countDeliveryRejections('protocol_version_mismatch');
await natsPublish(deliverySubject, v2Delivery);
await waitForCondition(
  () => countDeliveryRejections('protocol_version_mismatch') > mismatchLogsBefore,
  5_000,
  'Gateway did not log protocol_version_mismatch for the v2 node delivery',
);
await new Promise(resolve => setTimeout(resolve, 500));
assert(
  !client.frames.some(frame => frame.event_id === v2EventId),
  'v2 node delivery reached a v3 client',
);
const mismatchLogsAfter = countDeliveryRejections('protocol_version_mismatch');

const v3EventId = nextEventId();
const v3Delivery = JSON.stringify({
  node_id: gatewayNodeId,
  event_id: v3EventId,
  event_type: 'message.created',
  targets: [target],
  frame: {
    type: 'message.created',
    version: 3,
    event_id: v3EventId,
    data,
  },
});
await natsPublish(deliverySubject, v3Delivery);
const delivered = await waitFor(
  client,
  frame => frame.type === 'message.created' && frame.event_id === v3EventId,
);
assert(delivered.version === 3, `delivered frame version ${delivered.version}`);
assert(
  JSON.stringify(canonicalJson(delivered.data)) === JSON.stringify(canonicalJson(data)),
  'v3 node delivery data changed in transit',
);
assert(
  client.frames.every(frame => frame.version === 3),
  'client observed a non-v3 frame',
);

client.ws.close(1000, 'router version mix complete');
await new Promise(resolve => setTimeout(resolve, 200));

console.log(
  JSON.stringify(
    {
      gateway_node_id: gatewayNodeId,
      gateway_container: gatewayContainer,
      delivery_subject: deliverySubject,
      ws_protocol: 3,
      ws_subprotocol: WS_SUBPROTOCOL,
      mixed_router_v2: {
        event_id: v2EventId,
        rejected_logs_before: mismatchLogsBefore,
        rejected_logs_after: mismatchLogsAfter,
        delivered_to_client: false,
      },
      router_v3: {
        event_id: v3EventId,
        delivered_version: delivered.version,
        data_preserved: true,
      },
    },
    null,
    2,
  ),
);
