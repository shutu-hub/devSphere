// S4 real dependency failure smoke: Identity outage maps to HTTP 503 before
// upgrade; Collaboration outage returns a retryable WS error without dropping
// the connection, and the real path recovers after the dependency returns.
import crypto from 'node:crypto';
import http from 'node:http';
import { execFileSync } from 'node:child_process';
import { makeFriends } from './g2_friend.mjs';

const identityBase = process.env.SYNCWAVE_REALTIME_IDENTITY_ENDPOINT ?? 'http://127.0.0.1:17001';
const collaborationBase =
  process.env.SYNCWAVE_REALTIME_COLLABORATION_ENDPOINT ?? 'http://127.0.0.1:17002';
const gatewayHost = process.env.SYNCWAVE_REALTIME_GATEWAY_HOST ?? '127.0.0.1';
const gatewayPort = Number(process.env.SYNCWAVE_REALTIME_GATEWAY_A_PORT ?? 17003);
const gatewayUrl = `ws://${gatewayHost}:${gatewayPort}`;
const WS_SUBPROTOCOL = 'syncwave.ws.v3';
const password = 'correct horse battery';
const unique = prefix => `${prefix}${crypto.randomBytes(8).toString('hex')}`;

const IDENTITY_CONTAINER = 'syncwave-s1-identity-app';
const COLLABORATION_CONTAINER = 'syncwave-s1-collaboration-app';

function docker(...args) {
  return execFileSync('wsl', ['-d', 'Ubuntu-22.04', '--exec', 'docker', ...args], {
    encoding: 'utf8',
  });
}

async function waitHealth(base, timeoutMs = 30_000) {
  const started = Date.now();
  while (Date.now() - started < timeoutMs) {
    try {
      const response = await fetch(`${base}/health/ready`);
      if (response.status === 200) return;
    } catch {
      // still starting
    }
    await new Promise(resolve => setTimeout(resolve, 250));
  }
  throw new Error(`health timeout ${base}`);
}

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

async function loginUser(prefix, login) {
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
    device: { name: 'S4 dependencies', platform: 'test' },
  });
  if (loggedIn.status !== 200) throw new Error(`login failed: ${loggedIn.status}`);
  return { id: loggedIn.json.user.id, token: loggedIn.json.access_token };
}

async function issueTicket(user) {
  const issued = await request(identityBase, 'POST', '/v1/auth/ws-ticket', user.token);
  if (issued.status !== 200) throw new Error(`ws-ticket failed: ${issued.status}`);
  return issued.json.ticket;
}

function upgrade(path, ticket) {
  return new Promise((resolve, reject) => {
    const req = http.request(
      {
        host: gatewayHost,
        port: gatewayPort,
        path: `${path}?ticket=${encodeURIComponent(ticket)}`,
        method: 'GET',
        headers: {
          Connection: 'Upgrade',
          Upgrade: 'websocket',
          'Sec-WebSocket-Key': crypto.randomBytes(16).toString('base64'),
          'Sec-WebSocket-Version': '13',
          'Sec-WebSocket-Protocol': WS_SUBPROTOCOL,
        },
      },
      response => {
        resolve(response.statusCode);
        response.resume();
      },
    );
    req.on('upgrade', (response, socket) => {
      socket.destroy();
      resolve(response.statusCode);
    });
    req.on('error', reject);
    req.end();
  });
}

function openSocket(ticket) {
  return new Promise((resolve, reject) => {
    const ws = new WebSocket(`${gatewayUrl}/ws?ticket=${encodeURIComponent(ticket)}`, [
      WS_SUBPROTOCOL,
    ]);
    const frames = [];
    ws.addEventListener('message', event => {
      frames.push(JSON.parse(event.data));
    });
    ws.addEventListener('open', () => {
      if (ws.protocol !== WS_SUBPROTOCOL) {
        reject(new Error(`unexpected subprotocol ${ws.protocol}`));
        return;
      }
      resolve({ ws, frames });
    });
    ws.addEventListener('error', () => reject(new Error('WebSocket error')));
  });
}

async function waitFrame(client, predicate, timeoutMs = 15_000) {
  const started = Date.now();
  while (Date.now() - started < timeoutMs) {
    const found = client.frames.find(predicate);
    if (found) return found;
    await new Promise(resolve => setTimeout(resolve, 25));
  }
  throw new Error('frame timeout');
}

const owner = await loginUser('dpo', true);
const member = await loginUser('dpm', true);
await makeFriends(collaborationBase, owner, member);
const created = await request(collaborationBase, 'POST', '/v1/rooms', owner.token, {
  type: 'group',
  name: `S4 dependencies ${Date.now()}`,
  member_ids: [member.id],
});
if (created.status !== 201) throw new Error(`create room failed: ${created.status}`);
const roomId = created.json.id;

const result = { http_identity_outage: null, collaboration_outage: null, recovered: false };
result.ws_protocol = 3;
result.ws_subprotocol = WS_SUBPROTOCOL;
const outageTicket = await issueTicket(owner);
let identityStopped = false;
let collaborationStopped = false;
try {
  docker('stop', IDENTITY_CONTAINER);
  identityStopped = true;
  result.http_identity_outage = {
    status: await upgrade('/ws', outageTicket),
  };
  docker('start', IDENTITY_CONTAINER);
  identityStopped = false;
  await waitHealth(identityBase);

  const liveTicket = await issueTicket(owner);
  const client = await openSocket(liveTicket);
  const ready = await waitFrame(client, frame => frame.type === 'connection.ready');
  if (ready.version !== 3) throw new Error(`ready version ${ready.version}`);

  docker('stop', COLLABORATION_CONTAINER);
  collaborationStopped = true;
  const sendBefore = {
    type: 'message.send',
    version: 3,
    request_id: 'dep-send-down',
    room_id: roomId,
    client_msg_id: `down-${crypto.randomBytes(5).toString('hex')}`,
    content_type: 'text/plain',
    content: 'while collaboration is down',
  };
  client.ws.send(JSON.stringify(sendBefore));
  const errorFrame = await waitFrame(
    client,
    frame => frame.type === 'error' && frame.request_id === 'dep-send-down',
  );
  client.ws.send(JSON.stringify({ type: 'ping', version: 3, request_id: 'dep-ping' }));
  const pong = await waitFrame(
    client,
    frame => frame.type === 'pong' && frame.request_id === 'dep-ping',
  );
  result.collaboration_outage = { error: errorFrame, pong, connection_stayed_open: true };

  docker('start', COLLABORATION_CONTAINER);
  collaborationStopped = false;
  await waitHealth(collaborationBase);
  const sendAfter = {
    type: 'message.send',
    version: 3,
    request_id: 'dep-send-up',
    room_id: roomId,
    client_msg_id: `up-${crypto.randomBytes(5).toString('hex')}`,
    content_type: 'text/plain',
    content: 'after collaboration recovery',
  };
  client.ws.send(JSON.stringify(sendAfter));
  const persisted = await waitFrame(
    client,
    frame => frame.type === 'message.persisted' && frame.request_id === 'dep-send-up',
  );
  const createdFrame = await waitFrame(
    client,
    frame =>
      frame.type === 'message.created' && frame.data?.message_id === persisted.message_id,
  );
  result.recovered = true;
  result.recovery = { persisted, message_created_event_id: createdFrame.event_id };
  if (!client.frames.every(frame => frame.version === 3)) {
    throw new Error('dependency client received a non-v3 frame');
  }
  client.ws.close(1000, 'dependency probe complete');
} finally {
  if (identityStopped) docker('start', IDENTITY_CONTAINER);
  if (collaborationStopped) docker('start', COLLABORATION_CONTAINER);
  await waitHealth(identityBase).catch(() => {});
  await waitHealth(collaborationBase).catch(() => {});
}

console.log(JSON.stringify(result, null, 2));
await new Promise(resolve => setTimeout(resolve, 300));
