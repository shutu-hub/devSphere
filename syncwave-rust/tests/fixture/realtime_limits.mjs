// S4 real bounded-queue/heartbeat/process-lifecycle probe against a temporary
// real Gateway configured with short lease/heartbeat and a 2 KiB outbound queue.
import crypto from 'node:crypto';
import http from 'node:http';
import { execFileSync } from 'node:child_process';
import { makeFriends } from './g2_friend.mjs';

const identityBase = process.env.SYNCWAVE_REALTIME_IDENTITY_ENDPOINT ?? 'http://127.0.0.1:17001';
const collaborationBase =
  process.env.SYNCWAVE_REALTIME_COLLABORATION_ENDPOINT ?? 'http://127.0.0.1:17002';
const gatewayHost = process.env.SYNCWAVE_REALTIME_GATEWAY_HOST ?? '127.0.0.1';
const gatewayPort = Number(process.env.SYNCWAVE_REALTIME_GATEWAY_A_PORT ?? 17005);
const gatewayUrl = `ws://${gatewayHost}:${gatewayPort}`;
const gatewayContainer = 'syncwave-s1-realtime-limits';
const WS_SUBPROTOCOL = 'syncwave.ws.v3';
const password = 'correct horse battery';
const unique = prefix => `${prefix}${crypto.randomBytes(8).toString('hex')}`;

function docker(...args) {
  return execFileSync('wsl', ['-d', 'Ubuntu-22.04', '--exec', 'docker', ...args], {
    encoding: 'utf8',
  });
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
    device: { name: 'S4 limits', platform: 'test' },
  });
  if (loggedIn.status !== 200) throw new Error(`login failed: ${loggedIn.status}`);
  return { id: loggedIn.json.user.id, token: loggedIn.json.access_token };
}

async function issueTicket(user) {
  const issued = await request(identityBase, 'POST', '/v1/auth/ws-ticket', user.token);
  if (issued.status !== 200) throw new Error(`ws-ticket failed: ${issued.status}`);
  return issued.json.ticket;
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

function waitClose(ws, timeoutMs) {
  return new Promise(resolve => {
    let done = false;
    const timer = setTimeout(() => {
      if (!done) {
        done = true;
        resolve({ timeout: true });
      }
    }, timeoutMs);
    ws.addEventListener(
      'close',
      event => {
        if (!done) {
          done = true;
          clearTimeout(timer);
          resolve({ timeout: false, code: event.code, reason: event.reason });
        }
      },
      { once: true },
    );
  });
}

async function waitFor(client, predicate, timeoutMs = 15_000) {
  const started = Date.now();
  while (Date.now() - started < timeoutMs) {
    const found = client.frames.find(predicate);
    if (found) return found;
    await new Promise(resolve => setTimeout(resolve, 25));
  }
  throw new Error('frame timeout');
}

async function sendAndPersist(client, requestId, content) {
  client.ws.send(
    JSON.stringify({
      type: 'message.send',
      version: 3,
      request_id: requestId,
      room_id: roomId,
      client_msg_id: `limits-${requestId}-${crypto.randomBytes(4).toString('hex')}`,
      content_type: 'text/plain',
      content,
    }),
  );
  return waitFor(
    client,
    frame => frame.type === 'message.persisted' && frame.request_id === requestId,
  );
}

const owner = await loginUser('lmo', true);
const member = await loginUser('lmm', true);
await makeFriends(collaborationBase, owner, member);
const created = await request(collaborationBase, 'POST', '/v1/rooms', owner.token, {
  type: 'group',
  name: `S4 limits ${Date.now()}`,
  member_ids: [member.id],
});
if (created.status !== 201) throw new Error(`create room failed: ${created.status}`);
const roomId = created.json.id;

const first = await openSocket(await issueTicket(owner));
const firstReady = await waitFor(first, frame => frame.type === 'connection.ready');
if (firstReady.version !== 3) throw new Error(`ready version ${firstReady.version}`);
await new Promise(resolve => setTimeout(resolve, 4_000));
await sendAndPersist(first, 'limits-short', 'short heartbeat message');
const firstCreated = await waitFor(
  first,
  frame =>
    frame.type === 'message.created' &&
    frame.data?.content === 'short heartbeat message',
);
const heartbeatRenewed = Boolean(firstCreated);

const longClose = waitClose(first.ws, 10_000);
await sendAndPersist(first, 'limits-long', 'x'.repeat(3_000)).catch(() => null);
const queueClose = await longClose;

const second = await openSocket(await issueTicket(owner));
const secondReady = await waitFor(second, frame => frame.type === 'connection.ready');
if (secondReady.version !== 3) throw new Error(`ready version ${secondReady.version}`);
const shutdownClose = waitClose(second.ws, 12_000);
const stopStarted = Date.now();
let stopError = null;
try {
  docker('stop', '--timeout', '8', gatewayContainer);
} catch (error) {
  stopError = String(error.message);
}
const stopMs = Date.now() - stopStarted;
const gracefulClose = await shutdownClose;
let exitCode = null;
try {
  exitCode = docker(
    'inspect',
    '--format',
    '{{.State.ExitCode}}',
    gatewayContainer,
  ).trim();
} catch {
  exitCode = 'inspect_failed';
}

console.log(
  JSON.stringify(
    {
      room_id: roomId,
      ws_protocol: 3,
      ws_subprotocol: WS_SUBPROTOCOL,
      heartbeat_lease_ms: 3000,
      heartbeat_interval_ms: 1000,
      waited_before_short_send_ms: 4000,
      heartbeat_renewed_routed: heartbeatRenewed,
      queue_bytes: 2048,
      queue_close: queueClose,
      graceful_shutdown: {
        close: gracefulClose,
        stop_ms: stopMs,
        exit_code: exitCode,
        stop_error: stopError,
      },
    },
    null,
    2,
  ),
);
await new Promise(resolve => setTimeout(resolve, 200));
