import test from 'node:test';
import assert from 'node:assert/strict';
import http from 'node:http';
import { endpointsFromEnv, isServiceId, parseHealth, requestHealth } from '../electron/health-policy.mjs';

function body(service = 'identity', status = 'ok', checks = { postgres: { status: 'ok', required: true }, redis: { status: 'ok', required: false } }) {
  return JSON.stringify({ service, status, checks, request_id: 'fixture-not-forwarded', secret: 'password-never-forwarded' });
}
async function fixture(t, handler) {
  const server = http.createServer(handler);
  await new Promise(resolve => server.listen(0, '127.0.0.1', resolve));
  t.after(() => new Promise(resolve => { server.closeAllConnections(); server.close(resolve); }));
  return `http://127.0.0.1:${server.address().port}`;
}
test('service IDs and process endpoints reject renderer-style arbitrary targets', () => {
  for (const id of ['identity', 'collaboration', 'realtime']) assert.equal(isServiceId(id), true);
  for (const id of [null, {}, 'files', 'http://127.0.0.1:17001', '../identity', ['identity']]) assert.equal(isServiceId(id), false);
  for (const value of ['https://127.0.0.1:17001', 'http://localhost:17001', 'http://127.0.0.2:17001', 'http://127.0.0.1:80', 'http://u:p@127.0.0.1:17001', 'http://127.0.0.1:17001/path', 'http://127.0.0.1:17001/?token=x']) {
    assert.throws(() => endpointsFromEnv({ SYNCWAVE_IDENTITY_ENDPOINT: value }));
  }
  assert.equal(endpointsFromEnv({}).identity, 'http://127.0.0.1:17001');
});
test('response parser keeps only safe statuses and dependency fields', () => {
  const ok = parseHealth(200, body(), 'identity');
  assert.equal(ok.status, 'ok');
  assert.equal(JSON.stringify(ok).includes('password'), false);
  assert.equal('request_id' in ok, false);
  const degraded = parseHealth(200, body('identity', 'degraded', { postgres: { status: 'ok', required: true }, redis: { status: 'timeout', required: false, dsn: 'secret' } }), 'identity');
  assert.equal(degraded.status, 'degraded');
  assert.deepEqual(degraded.checks.redis, { status: 'timeout', required: false });
  assert.equal(parseHealth(503, body('identity', 'unavailable', { postgres: { status: 'unavailable', required: true }, redis: { status: 'ok', required: false } }), 'identity').status, 'unavailable');
  for (const [code, text] of [[200, '{'], [200, body('realtime')], [200, body('identity', 'ok', {})], [200, body('identity', 'ok', { postgres: { status: 'timeout', required: true } })], [503, body()], [302, body()]]) {
    assert.equal(parseHealth(code, text, 'identity').status, 'unavailable');
  }
  assert.equal(parseHealth(200, body('identity', 'ok', { postgres: { status: 'ok', required: false }, redis: { status: 'ok', required: false } }), 'identity').reason, 'invalid_response');
  assert.equal(parseHealth(200, body('identity', 'ok', { postgres: { status: 'ok', required: true }, nats: { status: 'ok', required: false } }), 'identity').reason, 'invalid_response');
});
test('one request reaches only /health/ready and ignores response secrets', async t => {
  let calls = 0;
  const endpoint = await fixture(t, (req, res) => {
    calls++;
    assert.equal(req.method, 'GET'); assert.equal(req.url, '/health/ready');
    assert.equal(req.headers.authorization, undefined);
    res.setHeader('X-Request-ID', 'header-secret'); res.end(body());
  });
  const result = await requestHealth(endpoint, 'identity');
  assert.equal(result.status, 'ok'); assert.equal(calls, 1);
  assert.equal(JSON.stringify(result).includes('secret'), false);
});
test('503, redirect and oversized responses never retry or follow redirects', async t => {
  for (const [code, text, reason] of [[503, body('identity', 'unavailable', { postgres: { status: 'timeout', required: true }, redis: { status: 'ok', required: false } }), 'not_ready'], [302, '', 'http_error'], [200, 'x'.repeat(17000), 'invalid_response']]) {
    let calls = 0;
    const endpoint = await fixture(t, (_req, res) => { calls++; res.statusCode = code; res.setHeader('Location', 'http://example.com'); res.end(text); });
    assert.equal((await requestHealth(endpoint, 'identity')).reason, reason);
    assert.equal(calls, 1);
  }
});
test('total deadline, explicit cancellation and network failure release operations', async t => {
  let calls = 0;
  const endpoint = await fixture(t, () => { calls++; });
  const start = performance.now();
  assert.equal((await requestHealth(endpoint, 'identity', undefined, 70)).reason, 'timeout');
  assert.ok(performance.now() - start < 1000); assert.equal(calls, 1);
  const controller = new AbortController();
  controller.abort();
  assert.equal((await requestHealth(endpoint, 'identity', controller.signal)).reason, 'cancelled');
  assert.equal(calls, 1);
  const dead = http.createServer();
  await new Promise(resolve => dead.listen(0, '127.0.0.1', resolve));
  const port = dead.address().port;
  await new Promise(resolve => dead.close(resolve));
  assert.equal((await requestHealth(`http://127.0.0.1:${port}`, 'identity')).reason, 'network_error');
});
test('cancelling a real in-flight HTTP request closes its socket without retry', async t => {
  let arrive;
  const arrived = new Promise(resolve => { arrive = resolve; });
  let calls = 0;
  let socket;
  const endpoint = await fixture(t, req => { calls++; socket = req.socket; arrive(); });
  const controller = new AbortController();
  const pending = requestHealth(endpoint, 'identity', controller.signal);
  await arrived;
  const closed = new Promise(resolve => socket.once('close', resolve));
  controller.abort();
  assert.equal((await pending).reason, 'cancelled');
  await closed;
  assert.equal(calls, 1);
});
