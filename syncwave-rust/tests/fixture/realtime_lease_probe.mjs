// Diagnostic probe for the temporary short-lease Gateway: proves heartbeat
// renewal by reading the real Redis user/node lease keys while connected.
import crypto from 'node:crypto';
import { execFileSync } from 'node:child_process';

const identityBase = process.env.SYNCWAVE_REALTIME_IDENTITY_ENDPOINT ?? 'http://127.0.0.1:17001';
const gatewayPort = Number(process.env.SYNCWAVE_REALTIME_GATEWAY_A_PORT ?? 17005);
const gatewayUrl = `ws://127.0.0.1:${gatewayPort}`;
const WS_SUBPROTOCOL = 'syncwave.ws.v3';
const password = 'correct horse battery';
const unique = prefix => `${prefix}${crypto.randomBytes(8).toString('hex')}`;

function redis(...args) {
  return execFileSync(
    'wsl',
    [
      '-d',
      'Ubuntu-22.04',
      '--exec',
      'docker',
      'exec',
      'syncwave-s1-20261215-redis-1',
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
  return { status: response.status, json: text ? JSON.parse(text) : null };
}

async function user() {
  const username = unique('lpr');
  const registered = await request(identityBase, 'POST', '/v1/auth/register', null, {
    username,
    password,
  });
  if (registered.status !== 201) throw new Error('register failed');
  const loggedIn = await request(identityBase, 'POST', '/v1/auth/login', null, {
    username,
    password,
    device: { name: 'lease probe', platform: 'test' },
  });
  if (loggedIn.status !== 200) throw new Error('login failed');
  return { id: loggedIn.json.user.id, token: loggedIn.json.access_token };
}

async function ticket(account) {
  const issued = await request(identityBase, 'POST', '/v1/auth/ws-ticket', account.token);
  if (issued.status !== 200) throw new Error('ticket failed');
  return issued.json.ticket;
}

const account = await user();
const ws = new WebSocket(`${gatewayUrl}/ws?ticket=${encodeURIComponent(await ticket(account))}`, [
  WS_SUBPROTOCOL,
]);
const frames = [];
let closed = null;
ws.addEventListener('message', event => frames.push(JSON.parse(event.data)));
ws.addEventListener('close', event => {
  closed = { code: event.code, reason: event.reason };
});
await new Promise((resolve, reject) => {
  ws.addEventListener('open', resolve, { once: true });
  ws.addEventListener('error', () => reject(new Error('ws error')), { once: true });
});
const started = Date.now();
while (Date.now() - started < 5_000 && !frames.some(frame => frame.type === 'connection.ready')) {
  await new Promise(resolve => setTimeout(resolve, 25));
}
const ready = frames.find(frame => frame.type === 'connection.ready');
if (!ready) throw new Error(`no ready frame ${JSON.stringify(closed)}`);
if (ready.version !== 3) throw new Error(`ready version ${ready.version}`);
if (ws.protocol !== WS_SUBPROTOCOL) throw new Error(`subprotocol ${ws.protocol}`);
await new Promise(resolve => setTimeout(resolve, 4_500));
const nodeKey = 'syncwave:realtime:node:limits-node:connections';
const userKey = `syncwave:realtime:user:${account.id}:connections`;
const leaseKey = `syncwave:realtime:lease:${ready.connection_id}`;
const result = {
  connection_id: ready.connection_id,
  ws_protocol: 3,
  ws_subprotocol: ws.protocol,
  node_members: redis('SMEMBERS', nodeKey).split('\n').filter(Boolean),
  user_members: redis('SMEMBERS', userKey).split('\n').filter(Boolean),
  lease_ttl_seconds: Number(redis('TTL', leaseKey)),
  lease_value: redis('GET', leaseKey),
  closed,
};
console.log(JSON.stringify(result, null, 2));
ws.close(1000, 'lease probe complete');
await new Promise(resolve => setTimeout(resolve, 300));
