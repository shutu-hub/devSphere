import test from 'node:test';
import assert from 'node:assert/strict';
import http from 'node:http';
import crypto from 'node:crypto';
import { _electron as electron } from 'playwright';

const WS_GUID = '258EAFA5-E914-47DA-95CA-C5AB0DC85B11';
const PROTOCOL = 'syncwave.ws.v5';
const user = {
  id: '9223372036854775807', username: 'fixture_user', display_name: 'Fixture User',
  bio: '', avatar_url: null, created_at: '2026-12-16T00:00:00Z', updated_at: '2026-12-16T00:00:00Z',
};
const tokens = {
  access_token: 'fixture-access', refresh_token: 'fixture-refresh', token_type: 'Bearer',
  expires_in: 900, access_expires_at: '2026-12-16T00:15:00Z', refresh_expires_at: '2027-01-15T00:00:00Z',
};

function frame(opcode, text) {
  const payload = Buffer.from(text, 'utf8');
  let header;
  if (payload.length <= 125) header = Buffer.from([0x80 | opcode, payload.length]);
  else {
    header = Buffer.alloc(4);
    header[0] = 0x80 | opcode;
    header[1] = 126;
    header.writeUInt16BE(payload.length, 2);
  }
  return Buffer.concat([header, payload]);
}

test('real packaged Electron Main negotiates WS v5, validates ready/frames, and treats unsupported protocol as terminal', { timeout: 180000 }, async t => {
  const observedProtocols = [];
  let behavior = { echoProtocol: true, readyVersion: 5, invalidAfterReady: false, reject400: false };
  let lastSocket = null;
  const sockets = new Set();
  const identity = http.createServer((request, response) => {
    const respond = (status, body) => {
      const text = JSON.stringify(body);
      response.writeHead(status, { 'content-type': 'application/json', 'content-length': Buffer.byteLength(text) });
      response.end(text);
    };
    if (request.url === '/v1/auth/login' && request.method === 'POST') {
      request.resume();
      respond(200, { ...tokens, user });
      return;
    }
    if (request.url === '/v1/users/me' && request.method === 'GET') {
      if (request.headers.authorization !== 'Bearer fixture-access') {
        respond(401, { error: { code: 'unauthorized', message: 'Authentication required', request_id: 'fixture' } });
      } else respond(200, user);
      return;
    }
    if (request.url === '/v1/auth/ws-ticket' && request.method === 'POST') {
      if (request.headers.authorization !== 'Bearer fixture-access') {
        respond(401, { error: { code: 'unauthorized', message: 'Authentication required', request_id: 'fixture' } });
      } else respond(200, { ticket: 'wst2.fixtureticket' });
      return;
    }
    respond(404, { error: { code: 'not_found', message: 'not found' } });
  });
  await new Promise(resolve => identity.listen(0, '127.0.0.1', resolve));
  const identityUrl = `http://127.0.0.1:${identity.address().port}`;

  const realtime = http.createServer((request, response) => {
    response.writeHead(404, { 'content-type': 'application/json' });
    response.end(JSON.stringify({ error: { code: 'not_found', message: 'not found' } }));
  });
  realtime.on('upgrade', (request, socket) => {
    lastSocket = socket;
    sockets.add(socket);
    const protocolHeader = request.headers['sec-websocket-protocol'];
    observedProtocols.push(protocolHeader);
    const key = request.headers['sec-websocket-key'];
    if (behavior.reject400) {
      const body = JSON.stringify({
        error: { code: 'unsupported_protocol', message: 'WebSocket subprotocol not supported', request_id: 'fixture' },
      });
      socket.write([
        'HTTP/1.1 400 Bad Request',
        'Content-Type: application/json',
        `Content-Length: ${Buffer.byteLength(body)}`,
        'Connection: close',
      ].join('\r\n') + '\r\n\r\n' + body);
      socket.end();
      return;
    }
    const accept = crypto.createHash('sha1').update(`${key}${WS_GUID}`).digest('base64');
    const lines = [
      'HTTP/1.1 101 Switching Protocols',
      'Upgrade: websocket',
      'Connection: Upgrade',
      `Sec-WebSocket-Accept: ${accept}`,
    ];
    if (behavior.echoProtocol) lines.push(`Sec-WebSocket-Protocol: ${PROTOCOL}`);
    socket.write(`${lines.join('\r\n')}\r\n\r\n`);
    socket.on('error', () => {});
    socket.on('close', () => { sockets.delete(socket); if (lastSocket === socket) lastSocket = null; });
    socket.on('data', () => {
      if (!socket.destroyed) {
        socket.write(Buffer.from([0x88, 0x00]));
        socket.end();
      }
    });
    const ready = JSON.stringify({
      type: 'connection.ready',
      version: behavior.readyVersion,
      connection_id: user.id,
      user_id: user.id,
      server_time: '2026-12-16T00:00:00Z',
    });
    setTimeout(() => {
      if (socket.destroyed) return;
      socket.write(frame(0x1, ready));
      if (behavior.invalidAfterReady) {
        setTimeout(() => {
          if (!socket.destroyed) socket.write(frame(0x1, JSON.stringify({ type: 'pong', version: 6 })));
        }, 50);
      }
    }, 20);
  });
  await new Promise(resolve => realtime.listen(0, '127.0.0.1', resolve));
  const realtimeUrl = `http://127.0.0.1:${realtime.address().port}`;

  t.after(async () => {
    if (lastSocket) lastSocket.destroy();
    for (const socket of sockets) socket.destroy();
    await new Promise(resolve => { identity.closeAllConnections?.(); identity.close(resolve); });
    await new Promise(resolve => { realtime.closeAllConnections?.(); realtime.close(resolve); });
  });

  const executablePath = process.env.SYNCWAVE_TEST_EXECUTABLE ?? process.env.SYNCWAVE_ELECTRON_BINARY;
  const env = { ...process.env, SYNCWAVE_IDENTITY_ENDPOINT: identityUrl, SYNCWAVE_REALTIME_ENDPOINT: realtimeUrl };
  delete env.ELECTRON_RUN_AS_NODE;
  delete env.SYNCWAVE_DEV_URL;
  const app = await electron.launch({
    ...(executablePath ? { executablePath } : { args: ['.'] }),
    cwd: process.cwd(),
    env,
    timeout: 30000,
  });
  t.after(async () => { await app.close().catch(() => {}); });
  const page = await app.firstWindow();
  await page.getByRole('heading', { name: '登录' }).waitFor();
  const login = await page.evaluate(() => window.syncwave.auth.login({ username: 'fixture_user', password: 'fixture password' }));
  assert.equal(login.ok, true);
  await page.evaluate(() => {
    window.__realtimeEvents = [];
    window.syncwave.chat.realtime.onState(event => window.__realtimeEvents.push(event));
  });

  const open = await page.evaluate(() => window.syncwave.chat.realtime.connect());
  assert.equal(open.state, 'open');
  assert.equal(observedProtocols.at(-1), PROTOCOL);
  await page.evaluate(() => window.syncwave.chat.realtime.disconnect());
  behavior = { echoProtocol: true, readyVersion: 5, invalidAfterReady: true, reject400: false };
  await page.evaluate(() => { window.__realtimeEvents = []; });
  const invalidFrameResult = await page.evaluate(() => window.syncwave.chat.realtime.connect());
  assert.equal(invalidFrameResult.state, 'open');
  await page.waitForFunction(
    () => window.__realtimeEvents.some(event => event.closeCode === 1008 || event.error?.code === 'protocol_mismatch'),
    null,
    { timeout: 5000 },
  );

  behavior = { echoProtocol: true, readyVersion: 6, invalidAfterReady: false, reject400: false };
  const wrongReady = await page.evaluate(() => window.syncwave.chat.realtime.connect());
  assert.equal(wrongReady.state, 'error');
  assert.equal(wrongReady.error?.code, 'protocol_mismatch');
  assert.equal(wrongReady.closeCode, 1008);

  behavior = { echoProtocol: false, readyVersion: 5, invalidAfterReady: false, reject400: false };
  const noEcho = await page.evaluate(() => window.syncwave.chat.realtime.connect());
  assert.equal(noEcho.state, 'error');
  assert.equal(noEcho.error?.code, 'protocol_mismatch');
  assert.equal(noEcho.closeCode, 1008);

  behavior = { echoProtocol: true, readyVersion: 5, invalidAfterReady: false, reject400: true };
  const rejected = await page.evaluate(() => window.syncwave.chat.realtime.connect());
  assert.equal(rejected.state, 'error');
  assert.equal(rejected.error?.code, 'protocol_mismatch');
  assert.equal(rejected.closeCode, 1008);
});
