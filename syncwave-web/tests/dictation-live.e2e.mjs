import assert from 'node:assert/strict';
import { once } from 'node:events';
import { readFile } from 'node:fs/promises';
import { randomUUID } from 'node:crypto';
import { test } from 'node:test';
import { setTimeout as delay } from 'node:timers/promises';
import WebSocket from 'ws';

const identity = process.env.SYNCWAVE_TEST_IDENTITY_URL;
const address = process.env.SYNCWAVE_TEST_DICTATION_URL;
const peerAddress = process.env.SYNCWAVE_TEST_DICTATION_PEER_URL ?? address;
const fixture = process.env.SYNCWAVE_TEST_DICTATION_WAV;
const subprotocol = 'syncwave.dictation.v1';

async function fixtureAudio() {
  const wav = await readFile(fixture);
  assert.equal(wav.toString('ascii', 0, 4), 'RIFF');
  let audio;
  for (let offset = 12; offset + 8 <= wav.length;) {
    const size = wav.readUInt32LE(offset + 4);
    const type = wav.toString('ascii', offset, offset + 4);
    if (type === 'fmt ') {
      assert.equal(wav.readUInt16LE(offset + 8), 1);
      assert.equal(wav.readUInt16LE(offset + 10), 1);
      assert.equal(wav.readUInt32LE(offset + 12), 16_000);
      assert.equal(wav.readUInt16LE(offset + 22), 16);
    }
    if (type === 'data') audio = wav.subarray(offset + 8, offset + 8 + size);
    offset += 8 + size + (size % 2);
  }
  assert.ok(audio?.length > 32_000);
  return audio;
}

async function signIn() {
  const credentials = { username: `dict_${randomUUID().slice(0, 8)}`, password: randomUUID() };
  const registration = await fetch(`${identity}/v1/auth/register`, {
    method: 'POST', headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify(credentials),
  });
  assert.equal(registration.status, 201);
  const login = await fetch(`${identity}/v1/auth/login`, {
    method: 'POST', headers: { 'Content-Type': 'application/json' }, body: JSON.stringify(credentials),
  });
  assert.equal(login.status, 200);
  const { access_token: token } = await login.json();
  assert.equal(typeof token, 'string');
  return token;
}

test('real Identity, Redis and Qwen bound and terminate a dictation stream', { timeout: 60_000 }, async () => {
  assert.ok(identity && address && fixture, 'A real test stack and a PCM16 WAV fixture are required');
  const audio = await fixtureAudio();
  const token = await signIn();
  await rejected({}, 401);
  await rejected({ Authorization: `Bearer ${token}`, Origin: 'https://example.invalid' }, 400);
  const main = connect(token);
  try {
    await main.wait(event => event.type === 'ready');
    assert.equal(main.ws.protocol, subprotocol);
    async function verifyLease() {
      const concurrent = connect(token, peerAddress);
      try {
        assert.equal((await concurrent.wait(event => event.type === 'error')).code, 'rate_limited');
      } finally { concurrent.ws.terminate(); }
    }
    await verifyLease();
    const readyAt = performance.now();
    let checkedRenewal = false;
    for (let offset = 0; offset < audio.length; offset += 640) {
      main.ws.send(audio.subarray(offset, offset + 640));
      if (!checkedRenewal && performance.now() - readyAt >= 6100) {
        await verifyLease();
        checkedRenewal = true;
      }
      await delay(20);
    }
    assert.equal(checkedRenewal, true, 'Fixture must outlast the initial Redis lease');
    assert.ok(main.events.some(event => event.type === 'partial' && event.text));
    main.ws.send(JSON.stringify({ type: 'stop' }));
    assert.ok((await main.wait(event => event.type === 'final')).text.trim());
    await main.closed;
    assert.equal(main.events.filter(event => event.type === 'final').length, 1);
  } finally { main.ws.terminate(); }

  const invalid = connect(token);
  try {
    await invalid.wait(event => event.type === 'ready');
    invalid.ws.send(Buffer.alloc(3));
    assert.equal((await invalid.wait(event => event.type === 'error')).code, 'invalid_audio');
    await invalid.closed;
  } finally { invalid.ws.terminate(); }

  const cancelled = connect(token);
  try {
    await cancelled.wait(event => event.type === 'ready');
    cancelled.ws.send(audio.subarray(0, 640));
    cancelled.ws.send(JSON.stringify({ type: 'cancel' }));
    await cancelled.closed;
    assert.equal(cancelled.events.some(event => event.type === 'final'), false);
  } finally { cancelled.ws.terminate(); }

  const revoked = connect(token);
  try {
    await revoked.wait(event => event.type === 'ready');
    revoked.ws.send(audio.subarray(0, 640));
    const logout = await fetch(`${identity}/v1/auth/logout`, {
      method: 'POST', headers: { Authorization: `Bearer ${token}` },
    });
    assert.equal(logout.status, 204);
    const start = performance.now();
    assert.equal((await revoked.wait(event => event.type === 'error')).code, 'unauthorized');
    assert.ok(performance.now() - start < 3000);
    assert.equal(revoked.events.some(event => event.type === 'final'), false);
    await rejected({ Authorization: `Bearer ${token}` }, 401);
  } finally { revoked.ws.terminate(); }
});

test('real Qwen concurrency pilot at 1, 5 and 10 workers', {
  skip: process.env.SYNCWAVE_TEST_DICTATION_CONCURRENCY !== '1',
  timeout: 115_000,
}, async () => {
  const audio = await fixtureAudio();
  const tokens = [];
  for (let index = 0; index < 10; index++) tokens.push(await signIn());
  for (const workers of [1, 5, 10]) {
    const attempts = await Promise.allSettled(tokens.slice(0, workers).map(async token => {
      const connection = connect(token);
      try {
        await connection.wait(event => event.type === 'ready');
        for (let offset = 0; offset < audio.length; offset += 640) {
          connection.ws.send(audio.subarray(offset, offset + 640));
          await delay(20);
        }
        assert.ok(connection.events.some(event => event.type === 'partial' && event.text));
        const stop = performance.now();
        connection.ws.send(JSON.stringify({ type: 'stop' }));
        const final = await connection.wait(event => event.type === 'final');
        const stopToFinalMs = Math.round(performance.now() - stop);
        assert.ok(final.text.trim());
        await connection.closed;
        assert.equal(connection.events.filter(event => event.type === 'final').length, 1);
        return { stopToFinalMs, stopToClosedMs: Math.round(performance.now() - stop) };
      } finally { connection.ws.terminate(); }
    }));
    const completed = attempts.filter(result => result.status === 'fulfilled');
    console.log(JSON.stringify({
      workers, completed: completed.length, attempts: attempts.length,
      samples: completed.map(result => result.value),
    }));
    for (const attempt of attempts) if (attempt.status === 'rejected') throw attempt.reason;
  }
});

async function rejected(headers, status) {
  const socket = new WebSocket(address, subprotocol, { headers, handshakeTimeout: 5000 });
  const [, response] = await once(socket, 'unexpected-response');
  response.resume();
  assert.equal(response.statusCode, status);
  socket.on('error', () => {});
  socket.terminate();
}

function connect(token, url = address) {
  const ws = new WebSocket(url, subprotocol, {
    headers: { Authorization: `Bearer ${token}` }, handshakeTimeout: 5000,
  });
  const events = [];
  let failure;
  ws.on('message', message => events.push(JSON.parse(message.toString())));
  ws.on('error', () => { failure = 'WebSocket transport'; });
  ws.on('unexpected-response', (_request, response) => {
    failure = `upgrade status ${response.statusCode}`;
    response.resume();
    ws.terminate();
  });
  const closed = new Promise(resolve => ws.once('close', resolve));
  return {
    ws, events, closed,
    async wait(predicate) {
      const deadline = performance.now() + 5500;
      while (performance.now() < deadline) {
        assert.equal(failure, undefined);
        const found = events.find(predicate);
        if (found) return found;
        if (ws.readyState === WebSocket.CLOSED) break;
        await delay(20);
      }
      assert.fail(`Expected stream event. Received types ${events.map(event => event.code ?? event.type).join(', ')}.`);
    },
  };
}
