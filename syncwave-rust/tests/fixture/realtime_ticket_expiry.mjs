// Real one-time ticket expiry: issue a ticket, wait past Identity's 60s TTL,
// then prove Gateway rejects the HTTP WebSocket upgrade with 401.
import crypto from 'node:crypto';
import http from 'node:http';

const identityBase = process.env.SYNCWAVE_REALTIME_IDENTITY_ENDPOINT ?? 'http://127.0.0.1:17001';
const gatewayHost = process.env.SYNCWAVE_REALTIME_GATEWAY_HOST ?? '127.0.0.1';
const gatewayPort = Number(process.env.SYNCWAVE_REALTIME_GATEWAY_A_PORT ?? 17003);
const WS_SUBPROTOCOL = 'syncwave.ws.v3';
const password = 'correct horse battery';
const username = `texp${crypto.randomBytes(8).toString('hex')}`;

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
        resolve({ status: response.statusCode, headers: response.headers, body: null });
        response.resume();
      },
    );
    req.on('upgrade', (response, socket) => {
      socket.destroy();
      resolve({ status: response.statusCode, headers: response.headers, body: null });
    });
    req.on('error', reject);
    req.end();
  });
}

const registered = await request(identityBase, 'POST', '/v1/auth/register', null, {
  username,
  password,
});
if (registered.status !== 201) throw new Error('register failed');
const loggedIn = await request(identityBase, 'POST', '/v1/auth/login', null, {
  username,
  password,
  device: { name: 'ticket expiry', platform: 'test' },
});
if (loggedIn.status !== 200) throw new Error('login failed');
const issued = await request(identityBase, 'POST', '/v1/auth/ws-ticket', loggedIn.json.access_token);
if (issued.status !== 200) throw new Error('ws-ticket failed');
const issuedAt = Date.now();
const beforeExpiry = await upgrade(issued.json.ticket);
if (beforeExpiry.status !== 101) {
  throw new Error(`fresh ticket must upgrade, got ${beforeExpiry.status}`);
}
if (beforeExpiry.headers['sec-websocket-protocol'] !== WS_SUBPROTOCOL) {
  throw new Error(
    `101 must echo protocol v3 subprotocol, got ${beforeExpiry.headers['sec-websocket-protocol']}`,
  );
}
const freshIssued = await request(identityBase, 'POST', '/v1/auth/ws-ticket', loggedIn.json.access_token);
if (freshIssued.status !== 200) throw new Error('second ws-ticket failed');
await new Promise(resolve => setTimeout(resolve, 62_000));
const afterExpiry = await upgrade(freshIssued.json.ticket);
if (afterExpiry.status !== 401) {
  throw new Error(`expired ticket must be rejected, got ${afterExpiry.status}`);
}
console.log(
  JSON.stringify(
    {
      before_expiry_status: beforeExpiry.status,
      before_expiry_subprotocol: beforeExpiry.headers['sec-websocket-protocol'],
      ws_protocol: 3,
      after_expiry_status: afterExpiry.status,
      waited_ms: Date.now() - issuedAt,
      expected_after_expiry: 401,
    },
    null,
    2,
  ),
);
