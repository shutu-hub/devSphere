// Deliberately failing S4 security/protocol baseline. Each assertion expects a
// vulnerable behavior; the real Gateway must make every assertion fail.
import test from 'node:test';
import assert from 'node:assert/strict';
import crypto from 'node:crypto';
import http from 'node:http';

const identityBase = process.env.SYNCWAVE_REALTIME_IDENTITY_ENDPOINT ?? 'http://127.0.0.1:17001';
const gatewayHost = process.env.SYNCWAVE_REALTIME_GATEWAY_HOST ?? '127.0.0.1';
const gatewayPort = Number(process.env.SYNCWAVE_REALTIME_GATEWAY_A_PORT ?? 17003);
const WS_SUBPROTOCOL = 'syncwave.ws.v3';
const password = 'correct horse battery';
const unique = prefix => `${prefix}${crypto.randomBytes(8).toString('hex')}`;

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
  const username = unique('rbn');
  const registered = await request(identityBase, 'POST', '/v1/auth/register', null, {
    username,
    password,
  });
  assert.equal(registered.status, 201, 'baseline setup register');
  const loggedIn = await request(identityBase, 'POST', '/v1/auth/login', null, {
    username,
    password,
    device: { name: 'S4 baseline', platform: 'test' },
  });
  assert.equal(loggedIn.status, 200, 'baseline setup login');
  return { id: loggedIn.json.user.id, token: loggedIn.json.access_token };
}

async function ticket(account) {
  const issued = await request(identityBase, 'POST', '/v1/auth/ws-ticket', account.token);
  assert.equal(issued.status, 200, 'baseline setup ticket');
  return issued.json.ticket;
}

function upgrade(rawTicket, { omitSubprotocol = false } = {}) {
  return new Promise((resolve, reject) => {
    const headers = {
      Connection: 'Upgrade',
      Upgrade: 'websocket',
      'Sec-WebSocket-Key': crypto.randomBytes(16).toString('base64'),
      'Sec-WebSocket-Version': '13',
    };
    if (!omitSubprotocol) headers['Sec-WebSocket-Protocol'] = WS_SUBPROTOCOL;
    const req = http.request(
      {
        host: gatewayHost,
        port: gatewayPort,
        path: `/ws?ticket=${encodeURIComponent(rawTicket)}`,
        method: 'GET',
        headers,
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

function openSocket(rawTicket) {
  return new Promise((resolve, reject) => {
    const ws = new WebSocket(
      `ws://${gatewayHost}:${gatewayPort}/ws?ticket=${encodeURIComponent(rawTicket)}`,
      [WS_SUBPROTOCOL],
    );
    let closed = null;
    const frames = [];
    let protocolError = null;
    ws.addEventListener('open', () => {
      if (ws.protocol !== WS_SUBPROTOCOL) {
        protocolError = `negotiated subprotocol ${ws.protocol}`;
      }
    });
    ws.addEventListener('message', event => frames.push(JSON.parse(event.data)));
    ws.addEventListener('close', event => {
      closed = { code: event.code, reason: event.reason };
    });
    ws.addEventListener('open', () =>
      resolve({ ws, frames, closed: () => closed, protocolError: () => protocolError }),
    );
    ws.addEventListener('error', () => reject(new Error('baseline WebSocket error')));
  });
}

test('defect baseline: a consumed WS ticket can be replayed', async () => {
  const account = await user();
  const rawTicket = await ticket(account);
  const first = await upgrade(rawTicket);
  assert.equal(first, 101, 'baseline first ticket consumption should upgrade');
  const replay = await upgrade(rawTicket);
  assert.equal(
    replay,
    101,
    'VULNERABLE: consumed WS ticket was accepted a second time',
  );
});

test('defect baseline: unsupported WS version is accepted without close', async () => {
  const account = await user();
  const client = await openSocket(await ticket(account));
  await new Promise(resolve => {
    const started = Date.now();
    const check = () => {
      if (client.frames.some(frame => frame.type === 'connection.ready') || Date.now() - started > 5_000) {
        resolve();
      } else {
        setTimeout(check, 25);
      }
    };
    check();
  });
  assert.equal(client.protocolError(), null, 'baseline v3 subprotocol negotiation');
  assert.ok(
    client.frames.some(frame => frame.type === 'connection.ready' && frame.version === 3),
    'baseline must receive protocol v3 connection.ready',
  );
  client.ws.send(
    JSON.stringify({
      type: 'message.send',
      version: 2,
      request_id: 'baseline-bad-version',
    }),
  );
  await new Promise(resolve => setTimeout(resolve, 1_000));
  assert.equal(
    client.closed(),
    null,
    'VULNERABLE: unsupported WS version caused no protocol close',
  );
  client.ws.close(1000, 'baseline cleanup');
});

test('defect baseline: a client without the v3 subprotocol can still upgrade', async () => {
  const account = await user();
  const rawTicket = await ticket(account);
  const legacyUpgrade = await upgrade(rawTicket, { omitSubprotocol: true });
  assert.equal(
    legacyUpgrade,
    101,
    'VULNERABLE: old v2 client (no subprotocol) was allowed to upgrade',
  );
});
