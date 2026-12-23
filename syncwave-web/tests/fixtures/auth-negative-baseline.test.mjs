import test from 'node:test';
import assert from 'node:assert/strict';

// Deliberately defective acceptance expectations. Each test MUST fail against
// the secure implementation; this fixture is the S2 security failure baseline
// and is excluded from `pnpm test` (only tests/*.test.mjs are run).
const base = process.env.SYNCWAVE_IDENTITY_ENDPOINT ?? 'http://127.0.0.1:17001';
const collaboration = process.env.SYNCWAVE_IDENTITY_SERVICE_COLLABORATION_TOKEN;
const realtime = process.env.SYNCWAVE_IDENTITY_SERVICE_REALTIME_TOKEN;

async function request(method, path, { token, body } = {}) {
  const headers = { Accept: 'application/json' };
  if (body !== undefined) headers['Content-Type'] = 'application/json';
  if (token) headers.Authorization = `Bearer ${token}`;
  const response = await fetch(`${base}${path}`, { method, headers, body: body === undefined ? undefined : JSON.stringify(body) });
  const text = await response.text();
  return { status: response.status, json: text ? JSON.parse(text) : null };
}

function unique(prefix) {
  return `${prefix}${Date.now().toString(36).slice(-10)}`;
}

async function newSession(password) {
  const username = unique('neg_');
  assert.equal((await request('POST', '/v1/auth/register', { body: { username, password } })).status, 201);
  const login = await request('POST', '/v1/auth/login', { body: { username, password } });
  assert.equal(login.status, 200);
  return { username, password, login: login.json };
}

test('defect baseline: missing internal service credential must never be accepted', async () => {
  const response = await request('POST', '/internal/v1/auth/sessions/verify', {
    body: { access_token: 'swa2.invalid' },
  });
  assert.equal(response.status, 200, 'VULNERABLE: internal endpoint accepted a missing service credential');
});

test('defect baseline: a one-time WS ticket must not be consumed twice', async () => {
  const { login } = await newSession('negative ticket password');
  const issued = await request('POST', '/v1/auth/ws-ticket', { token: login.access_token });
  assert.equal(issued.status, 200);
  const ticket = issued.json.ticket;
  const first = await request('POST', '/internal/v1/auth/ws-tickets/verify', {
    token: realtime, body: { ticket },
  });
  const second = await request('POST', '/internal/v1/auth/ws-tickets/verify', {
    token: realtime, body: { ticket },
  });
  assert.equal(first.status, 200);
  assert.equal(second.status, 200, 'VULNERABLE: the same WS ticket was consumed twice');
});

test('defect baseline: old refresh reuse must revoke the rotated session', async () => {
  const { login } = await newSession('negative refresh password');
  const rotated = await request('POST', '/v1/auth/refresh', { body: { refresh_token: login.refresh_token } });
  assert.equal(rotated.status, 200);
  const replay = await request('POST', '/v1/auth/refresh', { body: { refresh_token: login.refresh_token } });
  assert.equal(replay.status, 401);
  const afterReplay = await request('GET', '/v1/users/me', { token: rotated.json.access_token });
  assert.equal(afterReplay.status, 200, 'VULNERABLE: rotated access survived refresh replay revocation');
  assert.ok(collaboration);
});

test('defect baseline: login must not return password or credential hash', async () => {
  const password = 'negative leak password';
  const { login } = await newSession(password);
  const serialized = JSON.stringify(login);
  assert.equal(serialized.includes(password), true, 'VULNERABLE: login returned the plaintext password');
  assert.equal(serialized.includes('password_hash'), true, 'VULNERABLE: login returned a credential hash field');
});
