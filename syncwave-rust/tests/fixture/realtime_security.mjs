// S4 real WebSocket security/lifecycle smoke: ticket replay, Origin, missing
// ticket, protocol close codes and real Identity session revocation.
import crypto from 'node:crypto';
import http from 'node:http';

const identityBase = process.env.SYNCWAVE_REALTIME_IDENTITY_ENDPOINT ?? 'http://127.0.0.1:17001';
const gatewayHost = process.env.SYNCWAVE_REALTIME_GATEWAY_HOST ?? '127.0.0.1';
const gatewayPort = Number(process.env.SYNCWAVE_REALTIME_GATEWAY_A_PORT ?? 17003);
const gatewayUrl = `ws://${gatewayHost}:${gatewayPort}`;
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

async function createUser(prefix) {
  const username = unique(prefix);
  const registered = await request(identityBase, 'POST', '/v1/auth/register', null, {
    username,
    password,
  });
  if (registered.status !== 201) throw new Error(`register failed: ${registered.status}`);
  const loggedIn = await request(identityBase, 'POST', '/v1/auth/login', null, {
    username,
    password,
    device: { name: 'S4 security', platform: 'test' },
  });
  if (loggedIn.status !== 200) throw new Error(`login failed: ${loggedIn.status}`);
  return {
    id: loggedIn.json.user.id,
    username,
    token: loggedIn.json.access_token,
  };
}

async function issueTicket(user) {
  const issued = await request(identityBase, 'POST', '/v1/auth/ws-ticket', user.token);
  if (issued.status !== 200) throw new Error(`ws-ticket failed: ${issued.status}`);
  return issued.json.ticket;
}

function httpUpgrade(path, headers = {}, options = {}) {
  return new Promise((resolve, reject) => {
    const key = crypto.randomBytes(16).toString('base64');
    const requestHeaders = {
      Connection: 'Upgrade',
      Upgrade: 'websocket',
      'Sec-WebSocket-Key': key,
      'Sec-WebSocket-Version': '13',
      ...headers,
    };
    if (!('Sec-WebSocket-Protocol' in requestHeaders) && !options.omitSubprotocol) {
      requestHeaders['Sec-WebSocket-Protocol'] = WS_SUBPROTOCOL;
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
    req.on('error', error => reject(error));
    req.end();
  });
}

function openNodeWebSocket(ticket) {
  return new Promise((resolve, reject) => {
    const ws = new WebSocket(`${gatewayUrl}/ws?ticket=${encodeURIComponent(ticket)}`, [
      WS_SUBPROTOCOL,
    ]);
    const frames = [];
    let closed = null;
    let protocolError = null;
    ws.addEventListener('open', () => {
      if (ws.protocol !== WS_SUBPROTOCOL) {
        protocolError = `negotiated subprotocol ${ws.protocol}`;
      }
    });
    ws.addEventListener('message', event => {
      try {
        frames.push(JSON.parse(event.data));
      } catch {
        frames.push({ type: '__invalid_json__' });
      }
    });
    ws.addEventListener('close', event => {
      closed = { code: event.code, reason: event.reason };
    });
    ws.addEventListener('open', () =>
      resolve({
        ws,
        frames,
        closed: () => closed,
        protocolError: () => protocolError,
      }),
    );
    ws.addEventListener('error', () => reject(new Error('WebSocket error')));
  });
}

function waitSocketClose(socket, timeoutMs) {
  return new Promise(resolve => {
    let done = false;
    const finish = value => {
      if (!done) {
        done = true;
        clearTimeout(timer);
        resolve(value);
      }
    };
    const timer = setTimeout(() => finish({ timeout: true }), timeoutMs);
    if (typeof socket.addEventListener === 'function') {
      socket.addEventListener(
        'close',
        event => finish({ timeout: false, code: event.code, reason: event.reason }),
        { once: true },
      );
    } else {
      socket.once('close', (code, reason) =>
        finish({ timeout: false, code, reason: reason.toString() }),
      );
    }
  });
}

async function waitFrame(client, predicate, timeoutMs = 10_000) {
  const started = Date.now();
  while (Date.now() - started < timeoutMs) {
    if (client.protocolError()) throw new Error(client.protocolError());
    const found = client.frames.find(predicate);
    if (found) {
      if (found.version !== 3) throw new Error(`non-v3 frame ${found.type} version ${found.version}`);
      return found;
    }
    if (client.closed()) throw new Error(`closed ${client.closed().code}`);
    await new Promise(resolve => setTimeout(resolve, 25));
  }
  throw new Error('timeout waiting for frame');
}

const user = await createUser('rts');
const results = {};

// Protocol v3 subprotocol gate: every invalid offer is rejected with HTTP 400
// `unsupported_protocol` before ticket parsing/consumption. The same ticket is
// then used for a real v3 upgrade to prove it was not consumed by the gate.
const gateTicket = await issueTicket(user);
const gateRejections = {
  missing_subprotocol: await httpUpgrade(
    `/ws?ticket=${encodeURIComponent(gateTicket)}`,
    {},
    { omitSubprotocol: true },
  ),
  v2_subprotocol: await httpUpgrade(`/ws?ticket=${encodeURIComponent(gateTicket)}`, {
    'Sec-WebSocket-Protocol': 'syncwave.ws.v2',
  }),
  wrong_subprotocol: await httpUpgrade(`/ws?ticket=${encodeURIComponent(gateTicket)}`, {
    'Sec-WebSocket-Protocol': 'syncwave.ws.v4',
  }),
  wrong_case_subprotocol: await httpUpgrade(`/ws?ticket=${encodeURIComponent(gateTicket)}`, {
    'Sec-WebSocket-Protocol': 'SYNCWAVE.WS.V3',
  }),
  list_subprotocol: await httpUpgrade(`/ws?ticket=${encodeURIComponent(gateTicket)}`, {
    'Sec-WebSocket-Protocol': 'syncwave.ws.v3, syncwave.ws.v2',
  }),
  duplicate_subprotocol_headers: await httpUpgrade(
    `/ws?ticket=${encodeURIComponent(gateTicket)}`,
    { 'Sec-WebSocket-Protocol': ['syncwave.ws.v3', 'syncwave.ws.v3'] },
  ),
  whitespace_subprotocol: await httpUpgrade(`/ws?ticket=${encodeURIComponent(gateTicket)}`, {
    'Sec-WebSocket-Protocol': 'syncwave.ws. v3',
  }),
  malformed_ticket_without_subprotocol: await httpUpgrade('/ws?ticket=wst2.not-a-ticket', {}, {
    omitSubprotocol: true,
  }),
  malformed_ticket_with_v2_subprotocol: await httpUpgrade('/ws?ticket=wst2.not-a-ticket', {
    'Sec-WebSocket-Protocol': 'syncwave.ws.v2',
  }),
};
for (const [name, response] of Object.entries(gateRejections)) {
  if (response.status !== 400) {
    throw new Error(`gate rejection ${name} must be HTTP 400, got ${response.status}`);
  }
  if (response.json?.error?.code !== 'unsupported_protocol') {
    throw new Error(
      `gate rejection ${name} must be unsupported_protocol, got ${JSON.stringify(response.json)}`,
    );
  }
  if (typeof response.json?.error?.request_id !== 'string') {
    throw new Error(`gate rejection ${name} must carry request_id`);
  }
}
results.gate_rejections = Object.fromEntries(
  Object.entries(gateRejections).map(([name, response]) => [
    name,
    { status: response.status, code: response.json?.error?.code },
  ]),
);
const gateClient = await openNodeWebSocket(gateTicket);
const gateReady = await waitFrame(gateClient, frame => frame.type === 'connection.ready');
results.ticket_survived_gate_rejections = {
  connection_id: gateReady.connection_id,
  version: gateReady.version,
  subprotocol: gateClient.ws.protocol,
};
gateClient.ws.close(1000, 'gate probe complete');

// Valid v3 subprotocol with ticket errors keeps the existing 401 semantics.
results.missing_ticket = await httpUpgrade('/ws');
results.malformed_ticket = await httpUpgrade('/ws?ticket=wst2.not-a-ticket');
results.unknown_query = await httpUpgrade(
  '/ws?ticket=wst2.0000000000000000000000000000000000000000000000000000000000000000&extra=1',
);
if (results.missing_ticket.status !== 401 || results.malformed_ticket.status !== 401) {
  throw new Error('valid v3 subprotocol with missing/malformed ticket must be 401');
}
// Legacy version-1 tickets must never be accepted; only the wst2 prefix is valid.
results.legacy_ticket = await httpUpgrade(
  `/ws?ticket=wst1.${'0'.repeat(64)}`,
);
if (results.legacy_ticket.status !== 401) {
  throw new Error('legacy wst1 ticket must be 401 with a valid v3 subprotocol');
}
const originTicket = await issueTicket(user);
results.bad_origin = await httpUpgrade(`/ws?ticket=${encodeURIComponent(originTicket)}`, {
  Origin: 'http://evil.example',
});
if (results.bad_origin.status !== 403) {
  throw new Error(`bad origin must be 403, got ${results.bad_origin.status}`);
}
const afterOrigin = await openNodeWebSocket(originTicket);
const afterOriginReady = await waitFrame(afterOrigin, frame => frame.type === 'connection.ready');
if (afterOriginReady.version !== 3) throw new Error('origin-retained connection is not v3');
results.ticket_survived_origin_reject = true;
afterOrigin.ws.close(1000, 'origin probe complete');

const ticket = await issueTicket(user);
const clean = await openNodeWebSocket(ticket);
const ready = await waitFrame(clean, frame => frame.type === 'connection.ready');
results.ticket_replay = await httpUpgrade(`/ws?ticket=${encodeURIComponent(ticket)}`);
if (results.ticket_replay.status !== 401) {
  throw new Error(`replayed ticket must be 401, got ${results.ticket_replay.status}`);
}
if (clean.ws.protocol !== WS_SUBPROTOCOL) {
  throw new Error(`101 did not echo ${WS_SUBPROTOCOL}, got ${clean.ws.protocol}`);
}
results.valid_connection = {
  connection_id: ready.connection_id,
  user_id: ready.user_id,
  version: ready.version,
  subprotocol: clean.ws.protocol,
};
clean.ws.close(1000, 'normal');

// Old v2 frames and unknown frame types must close 1008, not be silently accepted.
const badVersion = await openNodeWebSocket(await issueTicket(user));
await waitFrame(badVersion, frame => frame.type === 'connection.ready');
badVersion.ws.send(
  JSON.stringify({
    type: 'message.send',
    version: 2,
    request_id: 'bad-version',
    room_id: '9223372036854775807',
    client_msg_id: 'bad-version-msg',
    content_type: 'image',
    content: '{"file_id":"9007199254740993"}',
  }),
);
results.bad_version_close = await waitSocketClose(badVersion.ws, 3_000);
if (results.bad_version_close?.code !== 1008) {
  throw new Error(`old v2 frame must close 1008, got ${JSON.stringify(results.bad_version_close)}`);
}
if (badVersion.closed() === null) badVersion.ws.close(1000, 'cleanup');

const badType = await openNodeWebSocket(await issueTicket(user));
await waitFrame(badType, frame => frame.type === 'connection.ready');
badType.ws.send(JSON.stringify({ type: 'sync.request', version: 3 }));
results.bad_type_close = await waitSocketClose(badType.ws, 3_000);
if (results.bad_type_close?.code !== 1008) {
  throw new Error(`unknown frame type must close 1008, got ${JSON.stringify(results.bad_type_close)}`);
}
if (badType.closed() === null) badType.ws.close(1000, 'cleanup');

const fileEvent = await openNodeWebSocket(await issueTicket(user));
await waitFrame(fileEvent, frame => frame.type === 'connection.ready');
fileEvent.ws.send(JSON.stringify({ type: 'file.reference.confirmed', version: 3 }));
results.file_event_frame_close = await waitSocketClose(fileEvent.ws, 3_000);
if (results.file_event_frame_close?.code !== 1008) {
  throw new Error('Files events must not become WS frame types');
}
if (fileEvent.closed() === null) fileEvent.ws.close(1000, 'cleanup');

// Real session revocation: logout through Identity and wait for 4401.
const revokeUser = await createUser('rtv');
const revokeTicket = await issueTicket(revokeUser);
const revokeSocket = await openNodeWebSocket(revokeTicket);
await waitFrame(revokeSocket, frame => frame.type === 'connection.ready');
const logoutStarted = Date.now();
const logout = await request(identityBase, 'POST', '/v1/auth/logout', revokeUser.token);
if (logout.status !== 204) throw new Error(`logout failed: ${logout.status}`);
const revokedClose = await waitSocketClose(revokeSocket.ws, 35_000);
results.session_revocation = {
  logout_status: logout.status,
  close: revokedClose,
  discovery_ms: Date.now() - logoutStarted,
};

console.log(
  JSON.stringify(
    {
      ws_protocol: 3,
      ws_subprotocol: WS_SUBPROTOCOL,
      results,
      http_statuses: {
        missing_ticket: results.missing_ticket.status,
        malformed_ticket: results.malformed_ticket.status,
        unknown_query: results.unknown_query.status,
        legacy_ticket: results.legacy_ticket.status,
        bad_origin: results.bad_origin.status,
        ticket_replay: results.ticket_replay.status,
        gate_missing_subprotocol: gateRejections.missing_subprotocol.status,
        gate_v2_subprotocol: gateRejections.v2_subprotocol.status,
      },
    },
    null,
    2,
  ),
);

await new Promise(resolve => setTimeout(resolve, 300));
