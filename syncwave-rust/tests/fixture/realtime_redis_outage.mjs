// Real Redis outage during WebSocket upgrade: Identity ticket consumption
// cannot proceed, so Gateway must fail the upgrade with HTTP 503 (never 101).
import crypto from 'node:crypto';
import http from 'node:http';
import { execFileSync } from 'node:child_process';

const identityBase = process.env.SYNCWAVE_REALTIME_IDENTITY_ENDPOINT ?? 'http://127.0.0.1:17001';
const gatewayHost = process.env.SYNCWAVE_REALTIME_GATEWAY_HOST ?? '127.0.0.1';
const gatewayPort = Number(process.env.SYNCWAVE_REALTIME_GATEWAY_A_PORT ?? 17003);
const gatewayUrl = `ws://${gatewayHost}:${gatewayPort}`;
const redisContainer = 'syncwave-s1-20261215-redis-1';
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
  return { status: response.status, json: text ? JSON.parse(text) : null };
}

function upgrade(ticket) {
  return new Promise((resolve, reject) => {
    const req = http.request(
      {
        host: gatewayHost,
        port: gatewayPort,
        path: `/ws?ticket=${encodeURIComponent(ticket)}`,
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

const username = unique('rdo');
const registered = await request(identityBase, 'POST', '/v1/auth/register', null, {
  username,
  password,
});
if (registered.status !== 201) throw new Error('register failed');
const loggedIn = await request(identityBase, 'POST', '/v1/auth/login', null, {
  username,
  password,
  device: { name: 'redis outage', platform: 'test' },
});
if (loggedIn.status !== 200) throw new Error('login failed');
const issued = await request(identityBase, 'POST', '/v1/auth/ws-ticket', loggedIn.json.access_token);
if (issued.status !== 200) throw new Error('ticket failed');
let stopped = false;
let status = null;
try {
  docker('stop', redisContainer);
  stopped = true;
  status = await upgrade(issued.json.ticket);
} finally {
  if (stopped) docker('start', redisContainer);
  await new Promise(resolve => setTimeout(resolve, 1_500));
}
console.log(
  JSON.stringify(
    {
      upgrade_status_during_redis_outage: status,
      expected: 503,
      ws_protocol: 3,
      ws_subprotocol: WS_SUBPROTOCOL,
      gateway_url: gatewayUrl,
    },
    null,
    2,
  ),
);
