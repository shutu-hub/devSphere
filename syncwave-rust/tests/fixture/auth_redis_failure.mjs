// Real dependency failure probe for the WS-ticket Redis business role.
// It stops the project Redis container, requires HTTP 503, restarts Redis, and
// requires recovery. Run against the real local Identity service.
import { execFileSync } from 'node:child_process';

const base = process.env.SYNCWAVE_IDENTITY_ENDPOINT ?? 'http://127.0.0.1:17001';
const distro = process.env.SYNCWAVE_WSL_DISTRO ?? 'Ubuntu-22.04';
const redisContainer = process.env.SYNCWAVE_REDIS_CONTAINER ?? 'syncwave-s1-20261215-redis-1';
const username = `rds_${Date.now().toString(36).slice(-9)}`;
const password = 'redis failure password';
const wsl = (...args) => execFileSync('wsl', ['-d', distro, '--exec', ...args], { encoding: 'utf8' });

async function request(method, path, { token, body } = {}) {
  const headers = { Accept: 'application/json' };
  if (body !== undefined) headers['Content-Type'] = 'application/json';
  if (token) headers.Authorization = `Bearer ${token}`;
  const response = await fetch(`${base}${path}`, { method, headers, body: body === undefined ? undefined : JSON.stringify(body) });
  const text = await response.text();
  return { status: response.status, json: text ? JSON.parse(text) : null };
}

const registered = await request('POST', '/v1/auth/register', { body: { username, password } });
if (registered.status !== 201) throw new Error('setup register failed');
const login = await request('POST', '/v1/auth/login', { body: { username, password } });
if (login.status !== 200) throw new Error('setup login failed');
// Keep a healthy ticket path before failure.
const healthy = await request('POST', '/v1/auth/ws-ticket', { token: login.json.access_token });
if (healthy.status !== 200) throw new Error('baseline ws-ticket failed');

let failure;
let recovered;
let stopped = false;
try {
  wsl('docker', 'stop', redisContainer);
  stopped = true;
  failure = await request('POST', '/v1/auth/ws-ticket', { token: login.json.access_token });
} finally {
  if (stopped) {
    wsl('docker', 'start', redisContainer);
    await new Promise(resolve => setTimeout(resolve, 1500));
    const loginAgain = await request('POST', '/v1/auth/login', { body: { username, password } });
    if (loginAgain.status === 200) {
      recovered = await request('POST', '/v1/auth/ws-ticket', { token: loginAgain.json.access_token });
    }
  }
}

const report = {
  timestamp: new Date().toISOString(),
  redisStoppedRequest: { status: failure?.status ?? null, code: failure?.json?.error?.code ?? null },
  recoveredRequest: { status: recovered?.status ?? null },
};
process.stdout.write(`${JSON.stringify(report, null, 2)}\n`);
if (failure?.status !== 503 || failure?.json?.error?.code !== 'dependency_unavailable' || recovered?.status !== 200) {
  process.exitCode = 1;
}
